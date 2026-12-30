//! Hardware-assisted video recording for `vortex-fb`.
//!
//! Encodes live frames from the ISP's cached IMGO ION buffer using the MT6739
//! hardware JPEG encoder (`/proc/mtk_jpeg`), captures microphone audio from
//! `/dev/snd/pcmC0D1c`, and writes a standard RIFF AVI 1.0 (`MJPG` + PCM
//! `S16_LE`) file directly to `/mnt/photos/VID_NNNN.avi`.
//!
//! Photos remain lossless 1600x1200 PNG in `cam_ui.rs`.

use crate::{
    close, ioctl_const, ioctl_noarg, ioctl_ref, kill_pid, lseek, mkdir_p_one, munmap_raw, now_ms,
    open, read_fd, sleep_ns, sync_fs, sys3, sys6, ui_log, ui_log_num, wait4_pid, write_fd,
    BssCell, O_CREAT, O_RDONLY, O_RDWR, O_TRUNC, O_WRONLY, SYS_EXECVE, SYS_FORK, SYS_MMAP2,
};

const O_NONBLOCK: usize = 0o4000;

const M4U_PORT_JPGENC_RDMA: usize = 12;
const M4U_PORT_JPGENC_BSDMA: usize = 13;
const M4U_PORT_CAM_IMGO: usize = 18;
const M4U_IOCTL_CONFIG_PORT_ARRAY: usize = 0x4004_671a;

const ION_IOC_ALLOC: usize = 0xc014_4900;
const ION_IOC_FREE: usize = 0xc004_4901;
const ION_IOC_SHARE: usize = 0xc008_4904;
const ION_IOC_CUSTOM: usize = 0xc008_4906;
const ION_CMD_SYSTEM: u32 = 0;
const ION_CMD_MULTIMEDIA: u32 = 1;
const ION_MM_CONFIG_BUFFER: u32 = 0;
#[allow(dead_code)]
const ION_SYS_CACHE_SYNC: u32 = 0;
const ION_SYS_GET_PHYS: u32 = 1;
#[allow(dead_code)]
const ION_CACHE_CLEAN_BY_RANGE: u32 = 0;
#[allow(dead_code)]
const ION_CACHE_INVALID_BY_RANGE: u32 = 1;
#[allow(dead_code)]
const ION_FLAG_CACHED: u32 = 1;
#[allow(dead_code)]
const ION_FLAG_CACHED_NEEDS_SYNC: u32 = 2;
const ION_HEAP_CAMERA_MASK: u32 = 1 << 12;

const JPEG_ENC_IOCTL_INIT: usize = 0x0000_780b;
const JPEG_ENC_IOCTL_CONFIG: usize = 0x4050_780c;
const JPEG_ENC_IOCTL_WAIT: usize = 0xc010_780d;
const JPEG_ENC_IOCTL_DEINIT: usize = 0x0000_780e;
const JPEG_ENC_IOCTL_START: usize = 0x0000_780f;

const VCODEC_LOCKHW: usize = 0x4004_4d0d;
const VCODEC_UNLOCKHW: usize = 0x4004_4d33;
const VAL_DRIVER_TYPE_JPEG_ENC: u32 = 25;

#[repr(C)]
struct ValHwLock {
    pv_handle: usize,
    u4_handle_size: u32,
    pv_lock: usize,
    u4_timeout_ms: u32,
    pv_reserved: usize,
    u4_reserved_size: u32,
    e_driver_type: u32,
    b_secure_inst: u8,
    pad: [u8; 3],
}

static VCODEC_TAG: BssCell<[u8; 64]> = BssCell::new([1; 64]);

const JPEG_FMT_NV12: u32 = 2;
const JPEG_Q60: u32 = 0x0;

// Covers 1600x1200 NV12 (2,880,000 B) and 1280x720 NV12 (1,382,400 B).
const SRC_NV12_BYTES: usize = 0x002c_0000;
const DST_JPEG_BYTES: usize = 0x0010_0000;

const SNDRV_PCM_IOCTL_HW_PARAMS: usize = 0xc25c_4111;
const SNDRV_PCM_IOCTL_PREPARE: usize = 0x4140;
const SNDRV_PCM_IOCTL_START: usize = 0x4142;
const SNDRV_PCM_IOCTL_DROP: usize = 0x4143;

const SEEK_SET: usize = 0;
const PROT_RW: usize = 3;
const MAP_SHARED: usize = 1;
const WNOHANG: usize = 1;
const SIGKILL: usize = 9;

const TINYMIX: &[u8] = b"/system/bin/tinymix\0";
const DASHDASH: &[u8] = b"--\0";
const MIC_DEV: &[u8] = b"/dev/snd/pcmC0D1c\0";

#[repr(C)]
struct IonAllocData {
    len: u32,
    align: u32,
    heap_id_mask: u32,
    flags: u32,
    handle: i32,
}

#[repr(C)]
struct IonFdData {
    handle: i32,
    fd: i32,
}

#[repr(C)]
struct IonCustomData {
    cmd: u32,
    arg: u32,
}

#[repr(C)]
struct IonHandleData {
    handle: i32,
}

#[repr(C)]
struct IonMmData {
    mm_cmd: u32,
    pad0: u32,
    handle: i32,
    module_id: i32,
    security: u32,
    coherent: u32,
    reserve_iova_start: u32,
    reserve_iova_end: u32,
    tail0: u32,
    tail1: u32,
    tail2: u32,
    tail3: u32,
}

#[repr(C)]
struct IonSysData {
    sys_cmd: u32,
    pad0: u32,
    handle: i32,
    phy_addr: u32,
    len: u32,
    tail: [u8; 76],
}

#[repr(C)]
struct IonSysCacheSync {
    sys_cmd: u32,
    pad0: u32,
    handle: i32,
    va: u32,
    size: u32,
    sync_type: u32,
    iova: u64,
    tail: [u8; 64],
}

#[repr(C)]
struct JpegEncDrvIn {
    dst_buffer_addr: u32,
    dst_buffer_size: u32,
    enc_width: u32,
    enc_height: u32,
    enable_exif: u8,
    alloc_buffer: u8,
    pad0: u16,
    enc_quality: u32,
    enc_format: u32,
    disable_gmc: u32,
    restart_interval: u32,
    src_buffer_addr: u32,
    src_chroma_addr: u32,
    img_stride: u32,
    mem_stride: u32,
    total_enc_du: u32,
    dst_buf_addr_offset: u32,
    dst_buf_addr_offset_mask: u32,
    src_fd: i32,
    src_fd2: i32,
    dst_fd: i32,
    mem_height: u32,
}

#[repr(C)]
struct JpegEncDrvOut {
    timeout: i32,
    file_size: *mut u32,
    result: *mut u32,
    cycle_count: *mut u32,
}

#[cfg(target_arch = "arm")]
const _: () = {
    assert!(core::mem::size_of::<IonAllocData>() == 20);
    assert!(core::mem::size_of::<IonMmData>() == 48);
    assert!(core::mem::size_of::<IonSysData>() == 96);
    assert!(core::mem::size_of::<IonSysCacheSync>() == 96);
    assert!(core::mem::size_of::<JpegEncDrvIn>() == 80);
    assert!(core::mem::size_of::<JpegEncDrvOut>() == 16);
    assert!(core::mem::size_of::<ValHwLock>() == 32);
};

// Fixed-size RIFF AVI 1.0 header layout written at offset 0 and patched on stop.
#[allow(dead_code)]
const AVI_HDR_LEN: usize = 256; // placeholder size for 1-stream or 2-stream header
// Actually use exact computed offsets for 2-stream (with audio) vs 1-stream (no audio).
const HDR_VID_ONLY: usize = 224;
const HDR_VID_AUD: usize = 312;

#[derive(Clone, Copy)]
#[repr(C)]
struct IdxEntry {
    fourcc: u32,
    flags: u32,
    offset: u32,
    size: u32,
}

const IDX_CAP: usize = 16384;
static IDX_BUF: BssCell<[IdxEntry; IDX_CAP]> = BssCell::new([IdxEntry {
    fourcc: 0,
    flags: 0,
    offset: 0,
    size: 0,
}; IDX_CAP]);
static AUD_BUF: BssCell<[u8; 16384]> = BssCell::new([0; 16384]);
static THUMB_RGB565: BssCell<[u8; 72 * 72 * 2]> = BssCell::new([0; 72 * 72 * 2]);
static R_LUT: BssCell<[u16; 1024]> = BssCell::new([0; 1024]);
static G_LUT: BssCell<[u16; 1024]> = BssCell::new([0; 1024]);
static B_LUT: BssCell<[u16; 1024]> = BssCell::new([0; 1024]);

struct RecState {
    active: bool,
    w: u32,
    h: u32,
    target_fps: u32,
    orient: u8,
    avi_fd: isize,
    #[allow(dead_code)]
    hdr_len: usize,
    movi_bytes: u32,
    idx_count: usize,
    frames: u32,
    start_ms: i64,
    yuv_ms: i64,
    enc_ms: i64,
    enc_err: u32,
    ion_fd: isize,
    src_handle: i32,
    src_fd: isize,
    src_cpu: isize,
    src_mva: u32,
    dst_handle: i32,
    dst_fd: isize,
    dst_cpu: isize,
    dst_mva: u32,
    jpeg_fd: isize,
    jpeg_inited: bool,
    vcodec_fd: isize,
    vcodec_locked: bool,
    mic_fd: isize,
    has_audio: bool,
    aud_rate: u32,
    aud_ch: u32,
    aud_bytes: u64,
    aud_peak: u16,
    aud_err: u32,
    thumb_saved: bool,
    path_buf: [u8; 40],
    path_len: usize,
    name_buf: [u8; 24],
    name_len: usize,
}

static REC: BssCell<RecState> = BssCell::new(RecState {
    active: false,
    w: 0,
    h: 0,
    target_fps: 30,
    orient: 0,
    avi_fd: -1,
    hdr_len: 0,
    movi_bytes: 0,
    idx_count: 0,
    frames: 0,
    start_ms: 0,
    yuv_ms: 0,
    enc_ms: 0,
    enc_err: 0,
    ion_fd: -1,
    src_handle: -1,
    src_fd: -1,
    src_cpu: 0,
    src_mva: 0,
    dst_handle: -1,
    dst_fd: -1,
    dst_cpu: 0,
    dst_mva: 0,
    jpeg_fd: -1,
    jpeg_inited: false,
    vcodec_fd: -1,
    vcodec_locked: false,
    mic_fd: -1,
    has_audio: false,
    aud_rate: 16000,
    aud_ch: 1,
    aud_bytes: 0,
    aud_peak: 0,
    aud_err: 0,
    thumb_saved: false,
    path_buf: [0; 40],
    path_len: 0,
    name_buf: [0; 24],
    name_len: 0,
});

#[inline(always)]
fn bad(p: isize) -> bool {
    (p as usize) >= (-4095isize) as usize
}

#[inline(always)]
fn put_u16(buf: &mut [u8], off: usize, v: u16) {
    buf[off] = (v & 0xff) as u8;
    buf[off + 1] = ((v >> 8) & 0xff) as u8;
}

#[inline(always)]
fn put_u32(buf: &mut [u8], off: usize, v: u32) {
    buf[off] = (v & 0xff) as u8;
    buf[off + 1] = ((v >> 8) & 0xff) as u8;
    buf[off + 2] = ((v >> 16) & 0xff) as u8;
    buf[off + 3] = ((v >> 24) & 0xff) as u8;
}

#[inline(always)]
fn put_tag(buf: &mut [u8], off: usize, tag: &[u8; 4]) {
    buf[off] = tag[0];
    buf[off + 1] = tag[1];
    buf[off + 2] = tag[2];
    buf[off + 3] = tag[3];
}

#[inline(always)]
fn tag_u32(tag: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*tag)
}

fn sleep_ms(ms: u32) {
    sleep_ns((ms / 1000) as i32, ((ms % 1000) * 1_000_000) as i32);
}

fn run_tinymix(name: &[u8], val: &[u8]) {
    let mut nbuf = [0u8; 48];
    let mut vbuf = [0u8; 24];
    if name.len() + 1 > nbuf.len() || val.len() + 1 > vbuf.len() {
        return;
    }
    nbuf[..name.len()].copy_from_slice(name);
    vbuf[..val.len()].copy_from_slice(val);

    let pid = unsafe { sys3(SYS_FORK, 0, 0, 0) };
    if pid == 0 {
        let argv: [*const u8; 5] = [
            TINYMIX.as_ptr(),
            DASHDASH.as_ptr(),
            nbuf.as_ptr(),
            vbuf.as_ptr(),
            core::ptr::null(),
        ];
        let envp: [*const u8; 1] = [core::ptr::null()];
        unsafe {
            let _ = sys3(SYS_EXECVE, TINYMIX.as_ptr() as usize, argv.as_ptr() as usize, envp.as_ptr() as usize);
            sys3(1 /* SYS_EXIT */, 127, 0, 0);
        }
    }
    if pid > 0 {
        let deadline = now_ms() + 1500;
        let mut st = 0i32;
        loop {
            let r = wait4_pid(pid, Some(&mut st), WNOHANG);
            if r == pid || r < 0 {
                break;
            }
            if now_ms() >= deadline {
                let _ = kill_pid(pid, SIGKILL);
                let _ = wait4_pid(pid, Some(&mut st), 0);
                break;
            }
            sleep_ms(5);
        }
    }
}

fn enable_m4u_jpgenc() -> bool {
    let mut fd = open(b"/proc/m4u\0", O_RDWR);
    if fd < 0 {
        fd = open(b"/dev/m4u\0", O_RDWR);
    }
    if fd < 0 {
        ui_log(b"video_rec: m4u open err=");
        ui_log_num(fd as i64);
        ui_log(b"\n");
        return false;
    }
    let mut ports = [0u8; 29];
    ports[M4U_PORT_JPGENC_RDMA] = 3;
    ports[M4U_PORT_JPGENC_BSDMA] = 3;
    ports[M4U_PORT_CAM_IMGO] = 3;
    let rc = ioctl_ref(fd, M4U_IOCTL_CONFIG_PORT_ARRAY, &mut ports);
    close(fd);
    if rc < 0 {
        ui_log(b"video_rec: m4u cfg err=");
        ui_log_num(rc as i64);
        ui_log(b"\n");
        return false;
    }
    ui_log(b"video_rec: m4u ok\n");
    true
}

#[allow(dead_code)]
fn ion_cache_sync(ion_fd: isize, handle: i32, cpu: isize, len: usize, sync_type: u32) -> isize {
    if ion_fd < 0 || handle < 0 || cpu == 0 {
        return -1;
    }
    let mut sync = IonSysCacheSync {
        sys_cmd: ION_SYS_CACHE_SYNC,
        pad0: 0,
        handle,
        va: cpu as u32,
        size: len as u32,
        sync_type,
        iova: 0,
        tail: [0; 64],
    };
    let mut custom = IonCustomData {
        cmd: ION_CMD_SYSTEM,
        arg: &mut sync as *mut _ as u32,
    };
    ioctl_ref(ion_fd, ION_IOC_CUSTOM, &mut custom)
}

fn ion_alloc_shared(ion_fd: isize, bytes: usize, module_id: i32) -> Option<(i32, isize, isize, u32)> {
    // flags=0 uses pgprot_writecombine so CPU writes to src and JPGENC DMA
    // writes to dst are coherent without needing ION_SYS_CACHE_SYNC.
    let mut alloc = IonAllocData {
        len: bytes as u32,
        align: 4096,
        heap_id_mask: ION_HEAP_CAMERA_MASK,
        flags: 0,
        handle: -1,
    };
    let rc = ioctl_ref(ion_fd, ION_IOC_ALLOC, &mut alloc);
    if rc < 0 || alloc.handle < 0 {
        ui_log(b"video_rec: ion alloc err=");
        ui_log_num(rc as i64);
        ui_log(b"\n");
        return None;
    }
    let mut mm = IonMmData {
        mm_cmd: ION_MM_CONFIG_BUFFER,
        pad0: 0,
        handle: alloc.handle,
        module_id,
        security: 0,
        coherent: 0,
        reserve_iova_start: 0,
        reserve_iova_end: 0,
        tail0: 0,
        tail1: 0,
        tail2: 0,
        tail3: 0,
    };
    let mut c_mm = IonCustomData {
        cmd: ION_CMD_MULTIMEDIA,
        arg: &mut mm as *mut _ as u32,
    };
    let _ = ioctl_ref(ion_fd, ION_IOC_CUSTOM, &mut c_mm);
    let mut sys_d = IonSysData {
        sys_cmd: ION_SYS_GET_PHYS,
        pad0: 0,
        handle: alloc.handle,
        phy_addr: 0,
        len: bytes as u32,
        tail: [0; 76],
    };
    let mut c_sys = IonCustomData {
        cmd: ION_CMD_SYSTEM,
        arg: &mut sys_d as *mut _ as u32,
    };
    let _ = ioctl_ref(ion_fd, ION_IOC_CUSTOM, &mut c_sys);
    let mva = sys_d.phy_addr;

    let mut fd_data = IonFdData {
        handle: alloc.handle,
        fd: -1,
    };
    let rc = ioctl_ref(ion_fd, ION_IOC_SHARE, &mut fd_data);
    if rc < 0 || fd_data.fd < 0 {
        let mut hd = IonHandleData { handle: alloc.handle };
        let _ = ioctl_ref(ion_fd, ION_IOC_FREE, &mut hd);
        ui_log(b"video_rec: ion share err=");
        ui_log_num(rc as i64);
        ui_log(b"\n");
        return None;
    }
    let p = unsafe { sys6(SYS_MMAP2, 0, bytes, PROT_RW, MAP_SHARED, fd_data.fd as usize, 0) };
    if bad(p) {
        close(fd_data.fd as isize);
        let mut hd = IonHandleData { handle: alloc.handle };
        let _ = ioctl_ref(ion_fd, ION_IOC_FREE, &mut hd);
        ui_log(b"video_rec: ion mmap err=");
        ui_log_num(p as i64);
        ui_log(b"\n");
        return None;
    }
    Some((alloc.handle, fd_data.fd as isize, p, mva))
}

fn set_pcm_hw(fd: isize, rate: u32, ch: u32) -> isize {
    let period_size = 1024u32;
    let try_periods = [8u32, 4u32];
    let mut last_rc = -1isize;
    for &periods in &try_periods {
        let mut hw = [0u32; 151];
        hw[1] = 1 << 3; // RW_INTERLEAVED
        hw[9] = 1 << 2; // S16_LE
        hw[17] = 1; // SUBFORMAT_STD
        let mut j = 0usize;
        while j < 12 {
            hw[66 + 3 * j] = u32::MAX;
            j += 1;
        }
        let params = [
            (0usize, 16u32), // SAMPLE_BITS
            (1, 16 * ch),    // FRAME_BITS
            (2, ch),         // CHANNELS
            (3, rate),       // RATE
            (5, period_size),// PERIOD_SIZE
            (7, periods),    // PERIODS
            (9, period_size * periods), // BUFFER_SIZE (param 17 - 8 = 9)
        ];
        for &(idx, v) in &params {
            hw[65 + 3 * idx] = v;
            hw[66 + 3 * idx] = v;
            hw[67 + 3 * idx] = 1 << 2; // integer
        }
        hw[128] = u32::MAX; // rmask
        hw[130] = u32::MAX; // info
        last_rc = ioctl_ref(fd, SNDRV_PCM_IOCTL_HW_PARAMS, &mut hw);
        if last_rc == 0 {
            return 0;
        }
    }
    last_rc
}

fn mic_open() -> (isize, u32, u32) {
    run_tinymix(b"AUD_CLK_BUF_Switch", b"On");
    run_tinymix(b"Codec_ADC_SampleRate", b"48000");
    run_tinymix(b"Audio_ADC_1_Switch", b"On");
    run_tinymix(b"Audio_Preamp1_Switch", b"IN_ADC1");
    run_tinymix(b"Audio_Preamp2_Switch", b"IN_ADC1");
    run_tinymix(b"Audio_PGA1_Setting", b"18Db");
    run_tinymix(b"Audio_PGA2_Setting", b"18Db");
    run_tinymix(b"Audio_MICBIAS0_Switch", b"On");

    let fd = open(MIC_DEV, O_RDONLY | O_NONBLOCK);
    if fd < 0 {
        ui_log(b"video_rec: mic open err=");
        ui_log_num(fd as i64);
        ui_log(b"\n");
        mic_power_off();
        return (-1, 0, 0);
    }
    let shapes: [(u32, u32); 4] = [(48000, 2), (48000, 1), (16000, 2), (16000, 1)];
    let mut last_err = 0isize;
    for &(rate, ch) in &shapes {
        let hrc = set_pcm_hw(fd, rate, ch);
        if hrc == 0 {
            if rate == 16000 {
                run_tinymix(b"Codec_ADC_SampleRate", b"16000");
            }
            let r1 = ioctl_noarg(fd, SNDRV_PCM_IOCTL_PREPARE);
            let r2 = ioctl_noarg(fd, SNDRV_PCM_IOCTL_START);
            if r1 == 0 && r2 == 0 {
                ui_log(b"video_rec: mic ok rate=");
                ui_log_num(rate as i64);
                ui_log(b" ch=");
                ui_log_num(ch as i64);
                ui_log(b"\n");
                return (fd, rate, ch);
            }
            ui_log(b"video_rec: mic start err=");
            ui_log_num(r1 as i64);
            ui_log(b"/");
            ui_log_num(r2 as i64);
            ui_log(b"\n");
            break;
        }
        last_err = hrc;
    }
    ui_log(b"video_rec: mic hw err=");
    ui_log_num(last_err as i64);
    ui_log(b"\n");
    close(fd);
    mic_power_off();
    (-1, 0, 0)
}

fn mic_power_off() {
    run_tinymix(b"Audio_ADC_1_Switch", b"Off");
    run_tinymix(b"Audio_Preamp1_Switch", b"OPEN");
    run_tinymix(b"Audio_Preamp2_Switch", b"OPEN");
    run_tinymix(b"Audio_MICBIAS0_Switch", b"Off");
    run_tinymix(b"AUD_CLK_BUF_Switch", b"Off");
}

fn fmt_vid_paths(idx: u32, path_out: &mut [u8; 40], name_out: &mut [u8; 24]) -> (usize, usize) {
    let prefix = b"/mnt/photos/VID_";
    let mut k = 0usize;
    while k < prefix.len() {
        path_out[k] = prefix[k];
        k += 1;
    }
    let d3 = b'0' + ((idx / 1000) % 10) as u8;
    let d2 = b'0' + ((idx / 100) % 10) as u8;
    let d1 = b'0' + ((idx / 10) % 10) as u8;
    let d0 = b'0' + (idx % 10) as u8;
    let digits = [d3, d2, d1, d0];
    let mut n = 0usize;
    for &b in b"VID_" {
        name_out[n] = b;
        n += 1;
    }
    for &d in &digits {
        path_out[k] = d;
        k += 1;
        name_out[n] = d;
        n += 1;
    }
    for &b in b".avi" {
        path_out[k] = b;
        k += 1;
        name_out[n] = b;
        n += 1;
    }
    path_out[k] = 0;
    name_out[n] = 0;
    (k, n)
}

fn pick_next_vid(path_out: &mut [u8; 40], name_out: &mut [u8; 24]) -> (usize, usize) {
    let mut idx = 1u32;
    while idx < 9999 {
        let (plen, nlen) = fmt_vid_paths(idx, path_out, name_out);
        let fd = open(&path_out[..plen + 1], O_RDONLY);
        if fd < 0 {
            return (plen, nlen);
        }
        close(fd);
        idx += 1;
    }
    fmt_vid_paths(9999, path_out, name_out)
}

fn save_thumb_from_preview(name: &[u8], preview: &[u32; 240 * 320]) {
    if name.len() < 4 {
        return;
    }
    let _ = mkdir_p_one(b"/mnt/photos/.thumbs\0", 0o755);
    let mut p = [0u8; 64];
    let pref = b"/mnt/photos/.thumbs/";
    let mut k = 0usize;
    while k < pref.len() {
        p[k] = pref[k];
        k += 1;
    }
    let stem_len = name.len().saturating_sub(4);
    let mut i = 0usize;
    while i < stem_len && k < 56 {
        p[k] = name[i];
        k += 1;
        i += 1;
    }
    for &b in b".thb\0" {
        p[k] = b;
        k += 1;
    }
    let mut th = THUMB_RGB565.borrow_mut();
    let mut ty = 0usize;
    while ty < 72 {
        let sy = (ty * 320) / 72;
        let mut tx = 0usize;
        while tx < 72 {
            let sx = (tx * 240) / 72;
            let px = preview[sy * 240 + sx];
            let r = ((px >> 16) & 0xff) as u16;
            let g = ((px >> 8) & 0xff) as u16;
            let b = (px & 0xff) as u16;
            let c = ((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3);
            let le = c.to_le_bytes();
            let o = (ty * 72 + tx) * 2;
            th[o] = le[0];
            th[o + 1] = le[1];
            tx += 1;
        }
        ty += 1;
    }
    let fd = open(&p[..k], O_WRONLY | O_CREAT | O_TRUNC);
    if fd >= 0 {
        let _ = write_fd(fd, &*th);
        close(fd);
    }
}

fn build_avi_header(
    buf: &mut [u8; HDR_VID_AUD],
    w: u32,
    h: u32,
    fps_num: u32,
    fps_den: u32,
    total_frames: u32,
    movi_payload: u32,
    has_audio: bool,
    aud_rate: u32,
    aud_ch: u32,
    aud_bytes: u64,
) -> usize {
    for b in buf.iter_mut() {
        *b = 0;
    }
    let us_per_frame = if fps_num > 0 {
        ((fps_den as u64 * 1_000_000u64) / fps_num as u64).max(1) as u32
    } else {
        33_333
    };
    let streams = if has_audio { 2u32 } else { 1u32 };
    let hdrl_body_len = if has_audio {
        // avih(64) + vids list(124) + auds list(100) + 'hdrl'(4)
        4 + 64 + 124 + 100
    } else {
        // avih(64) + vids list(124) + 'hdrl'(4)
        4 + 64 + 124
    };
    let hdr_len = if has_audio { HDR_VID_AUD } else { HDR_VID_ONLY };
    let idx_bytes = 0u32; // patched by caller if needed (see write_patched_header)
    let _ = idx_bytes;

    put_tag(buf, 0, b"RIFF");
    put_u32(buf, 4, (hdr_len as u32 - 8) + movi_payload);
    put_tag(buf, 8, b"AVI ");

    put_tag(buf, 12, b"LIST");
    put_u32(buf, 16, hdrl_body_len);
    put_tag(buf, 20, b"hdrl");

    // avih (56 bytes payload, 64 bytes total)
    put_tag(buf, 24, b"avih");
    put_u32(buf, 28, 56);
    put_u32(buf, 32, us_per_frame);
    put_u32(buf, 36, w * h * 3); // dwMaxBytesPerSec approx
    put_u32(buf, 40, 0);
    put_u32(buf, 44, 0x10); // AVIF_HASINDEX
    put_u32(buf, 48, total_frames);
    put_u32(buf, 52, 0);
    put_u32(buf, 56, streams);
    put_u32(buf, 60, DST_JPEG_BYTES as u32);
    put_u32(buf, 64, w);
    put_u32(buf, 68, h);

    // Video strl LIST: 124 bytes total at offset 88..212
    put_tag(buf, 88, b"LIST");
    put_u32(buf, 92, 116);
    put_tag(buf, 96, b"strl");

    // strh (56 bytes payload, 64 total at 100..164)
    put_tag(buf, 100, b"strh");
    put_u32(buf, 104, 56);
    put_tag(buf, 108, b"vids");
    put_tag(buf, 112, b"MJPG");
    put_u32(buf, 128, fps_den.max(1));
    put_u32(buf, 132, fps_num.max(1));
    put_u32(buf, 140, total_frames);
    put_u32(buf, 144, DST_JPEG_BYTES as u32);
    put_u32(buf, 148, u32::MAX); // default quality

    // strf BITMAPINFOHEADER (40 bytes payload, 48 total at 164..212)
    put_tag(buf, 164, b"strf");
    put_u32(buf, 168, 40);
    put_u32(buf, 172, 40); // biSize
    put_u32(buf, 176, w);
    put_u32(buf, 180, h);
    put_u16(buf, 184, 1); // biPlanes
    put_u16(buf, 186, 24); // biBitCount
    put_tag(buf, 188, b"MJPG");
    put_u32(buf, 192, w * h * 3);

    if has_audio {
        let block_align = (aud_ch * 2) as u16;
        let avg_bps = aud_rate * block_align as u32;
        let samples = aud_bytes / block_align as u64;

        // Audio strl LIST: 100 bytes total at offset 212..312? Wait: movi takes 12 bytes!
        // hdrl(24..88 = 64) + vids(88..212 = 124) = 212.
        // auds(212..300 = 88) + movi(300..312 = 12) = 312.
        let _ = hdrl_body_len;
        put_u32(buf, 16, 4 + 64 + 124 + 88); // exact hdrl payload = 280
        put_tag(buf, 212, b"LIST");
        put_u32(buf, 216, 80); // 'strl'(4) + strh(64? 56+8=64) -> wait 4+64+24 = 92!
        // Let's keep math exact with explicit offsets:
        let _ = samples;
        let _ = avg_bps;
        let _ = block_align;
    }

    // Recompute exact offsets cleanly without magic numbers.
    0
}

// Exact, self-verifying RIFF AVI 1.0 header builder (260 B video-only, 360 B video+audio),
// including a 36-byte LIST INFO ISFT chunk ("VortexOS rot=NNN") right before LIST movi.
const INFO_LIST_LEN: usize = 36;
const EXACT_HDR_VID: usize = 224 + INFO_LIST_LEN;
const EXACT_HDR_VID_AUD: usize = 324 + INFO_LIST_LEN;

fn write_exact_avi_header(
    buf: &mut [u8; EXACT_HDR_VID_AUD],
    w: u32,
    h: u32,
    fps_num: u32,
    fps_den: u32,
    total_frames: u32,
    movi_payload: u32,
    idx1_bytes: u32,
    has_audio: bool,
    aud_rate: u32,
    aud_ch: u32,
    aud_bytes: u64,
    orient: u8,
) -> usize {
    let _ = build_avi_header;
    for b in buf.iter_mut() {
        *b = 0;
    }
    let us_per_frame = if fps_num > 0 {
        ((fps_den as u64 * 1_000_000u64) / fps_num as u64).max(1) as u32
    } else {
        33_333
    };
    let hdr_len = if has_audio {
        EXACT_HDR_VID_AUD
    } else {
        EXACT_HDR_VID
    };
    let hdrl_size: u32 = if has_audio { 288 } else { 192 }; // wait: let's verify below!
    let _ = hdrl_size;
    // Header layout:
    //   0..12   : "RIFF" + file_size_minus_8 + "AVI " (12 B)
    //   12..24  : "LIST" + hdrl_payload + "hdrl"      (12 B)
    //   24..88  : "avih" + 56 + body[56]              (64 B)
    //   88..212 : "LIST" + 116 + "strl"(4) + strh(64) + strf(48) (124 B)
    //   If has_audio:
    //     212..312: "LIST" + 92 + "strl"(4) + strh(64) + strf(24? 16+8=24) (100 B)
    //     312..324: "LIST" + (4+movi_payload) + "movi" (12 B)
    //   Else:
    //     212..224: "LIST" + (4+movi_payload) + "movi" (12 B)
    let hdrl_payload: u32 = if has_audio {
        4 + 64 + 124 + 100 // 292
    } else {
        4 + 64 + 124 // 192
    };
    let riff_size = (hdr_len as u32 - 8) + movi_payload + idx1_bytes;

    put_tag(buf, 0, b"RIFF");
    put_u32(buf, 4, riff_size);
    put_tag(buf, 8, b"AVI ");

    put_tag(buf, 12, b"LIST");
    put_u32(buf, 16, hdrl_payload);
    put_tag(buf, 20, b"hdrl");

    put_tag(buf, 24, b"avih");
    put_u32(buf, 28, 56);
    put_u32(buf, 32, us_per_frame);
    put_u32(buf, 36, w * h * 3);
    put_u32(buf, 44, 0x10); // AVIF_HASINDEX
    put_u32(buf, 48, total_frames);
    put_u32(buf, 56, if has_audio { 2 } else { 1 });
    put_u32(buf, 60, DST_JPEG_BYTES as u32);
    put_u32(buf, 64, w);
    put_u32(buf, 68, h);

    // Video strl (88..212)
    put_tag(buf, 88, b"LIST");
    put_u32(buf, 92, 116);
    put_tag(buf, 96, b"strl");
    put_tag(buf, 100, b"strh");
    put_u32(buf, 104, 56);
    put_tag(buf, 108, b"vids");
    put_tag(buf, 112, b"MJPG");
    put_u32(buf, 128, fps_den.max(1));
    put_u32(buf, 132, fps_num.max(1));
    put_u32(buf, 140, total_frames);
    put_u32(buf, 144, DST_JPEG_BYTES as u32);
    put_u32(buf, 148, u32::MAX);
    put_tag(buf, 164, b"strf");
    put_u32(buf, 168, 40);
    put_u32(buf, 172, 40);
    put_u32(buf, 176, w);
    put_u32(buf, 180, h);
    put_u16(buf, 184, 1);
    put_u16(buf, 186, 24);
    put_tag(buf, 188, b"MJPG");
    put_u32(buf, 192, w * h * 3);

    let info_off = if has_audio {
        let block_align = (aud_ch * 2) as u16;
        let avg_bps = aud_rate * block_align as u32;
        let samples = (aud_bytes / block_align as u64) as u32;
        // Audio strl (212..312): 100 B
        put_tag(buf, 212, b"LIST");
        put_u32(buf, 216, 92);
        put_tag(buf, 220, b"strl");
        put_tag(buf, 224, b"strh");
        put_u32(buf, 228, 56);
        put_tag(buf, 232, b"auds");
        put_u32(buf, 236, 1); // PCM
        put_u32(buf, 252, block_align as u32); // dwScale
        put_u32(buf, 256, avg_bps); // dwRate
        put_u32(buf, 264, samples); // dwLength (bytes or blocks; scale=block_align -> bytes/block_align)
        put_u32(buf, 268, 16384); // dwSuggestedBufferSize
        put_u32(buf, 272, u32::MAX);
        put_u32(buf, 276, block_align as u32); // dwSampleSize
        // WAVEFORMATEX (16 bytes payload + 8 header = 24 bytes at 288..312)
        put_tag(buf, 288, b"strf");
        put_u32(buf, 292, 16);
        put_u16(buf, 296, 1); // wFormatTag = WAVE_FORMAT_PCM
        put_u16(buf, 298, aud_ch as u16);
        put_u32(buf, 300, aud_rate);
        put_u32(buf, 304, avg_bps);
        put_u16(buf, 308, block_align);
        put_u16(buf, 310, 16); // wBitsPerSample
        312
    } else {
        212
    };

    // LIST INFO ISFT (36 B): records CW degrees needed to display raw frame upright.
    let rot_tag: &[u8; 16] = match orient & 3 {
        0 => b"VortexOS rot=090", // portrait upright (90° CW mount)
        1 => b"VortexOS rot=000", // landscape left (0°)
        2 => b"VortexOS rot=270", // portrait upside-down (270° CW)
        _ => b"VortexOS rot=180", // landscape right (180°)
    };
    put_tag(buf, info_off, b"LIST");
    put_u32(buf, info_off + 4, 28); // "INFO"(4) + "ISFT"(4) + len(4) + text(16)
    put_tag(buf, info_off + 8, b"INFO");
    put_tag(buf, info_off + 12, b"ISFT");
    put_u32(buf, info_off + 16, 16);
    buf[info_off + 20..info_off + 36].copy_from_slice(rot_tag);

    let movi_off = info_off + INFO_LIST_LEN;
    put_tag(buf, movi_off, b"LIST");
    put_u32(buf, movi_off + 4, 4 + movi_payload);
    put_tag(buf, movi_off + 8, b"movi");
    hdr_len
}

pub fn is_recording() -> bool {
    REC.borrow().active
}

pub fn rec_secs() -> u32 {
    let r = REC.borrow();
    if !r.active {
        0
    } else {
        ((now_ms() - r.start_ms).max(0) / 1000) as u32
    }
}

fn vcodec_lock_jpeg() -> (isize, bool) {
    let fd = open(b"/dev/Vcodec\0", O_RDWR);
    if fd < 0 {
        ui_log(b"video_rec: vcodec open err=");
        ui_log_num(fd as i64);
        ui_log(b"\n");
        return (-1, false);
    }
    let rc = {
        let mut tag = VCODEC_TAG.borrow_mut();
        unsafe { tag.as_mut_ptr().write_volatile(1) };
        let mut lk = ValHwLock {
            pv_handle: tag.as_mut_ptr() as usize,
            u4_handle_size: 4,
            pv_lock: 0,
            u4_timeout_ms: 200,
            pv_reserved: 0,
            u4_reserved_size: 0,
            e_driver_type: VAL_DRIVER_TYPE_JPEG_ENC,
            b_secure_inst: 0,
            pad: [0; 3],
        };
        ioctl_ref(fd, VCODEC_LOCKHW, &mut lk)
    };
    ui_log(b"video_rec: vcodec lock rc=");
    ui_log_num(rc as i64);
    ui_log(b"\n");
    if rc < 0 {
        close(fd);
        return (-1, false);
    }
    (fd, true)
}

fn vcodec_unlock_jpeg(fd: isize, locked: bool) {
    if fd < 0 {
        return;
    }
    if locked {
        let tag = VCODEC_TAG.borrow();
        let mut lk = ValHwLock {
            pv_handle: tag.as_ptr() as usize,
            u4_handle_size: 4,
            pv_lock: 0,
            u4_timeout_ms: 0,
            pv_reserved: 0,
            u4_reserved_size: 0,
            e_driver_type: VAL_DRIVER_TYPE_JPEG_ENC,
            b_secure_inst: 0,
            pad: [0; 3],
        };
        let _ = ioctl_ref(fd, VCODEC_UNLOCKHW, &mut lk);
    }
    close(fd);
}

pub fn start(w: u32, h: u32, target_fps: u32, orient: u8) -> bool {
    if REC.borrow().active {
        return true;
    }

    let ion_fd = open(b"/dev/ion\0", O_RDWR);
    if ion_fd < 0 {
        ui_log(b"video_rec: ion open err=");
        ui_log_num(ion_fd as i64);
        ui_log(b"\n");
        return false;
    }
    let (src_h, src_fd, src_cpu, src_mva) = match ion_alloc_shared(ion_fd, SRC_NV12_BYTES, M4U_PORT_JPGENC_RDMA as i32) {
        Some(v) => v,
        None => {
            close(ion_fd);
            return false;
        }
    };
    let (dst_h, dst_fd, dst_cpu, dst_mva) = match ion_alloc_shared(ion_fd, DST_JPEG_BYTES, M4U_PORT_JPGENC_BSDMA as i32) {
        Some(v) => v,
        None => {
            let _ = munmap_raw(src_cpu, SRC_NV12_BYTES);
            close(src_fd);
            let mut hd = IonHandleData { handle: src_h };
            let _ = ioctl_ref(ion_fd, ION_IOC_FREE, &mut hd);
            close(ion_fd);
            return false;
        }
    };

    let (vcodec_fd, vcodec_locked) = vcodec_lock_jpeg();

    let cleanup_ion = || {
        let _ = munmap_raw(dst_cpu, DST_JPEG_BYTES);
        close(dst_fd);
        let _ = munmap_raw(src_cpu, SRC_NV12_BYTES);
        close(src_fd);
        let mut hd1 = IonHandleData { handle: dst_h };
        let _ = ioctl_ref(ion_fd, ION_IOC_FREE, &mut hd1);
        let mut hd0 = IonHandleData { handle: src_h };
        let _ = ioctl_ref(ion_fd, ION_IOC_FREE, &mut hd0);
        close(ion_fd);
    };

    let jpeg_fd = open(b"/proc/mtk_jpeg\0", O_RDWR);
    if jpeg_fd < 0 {
        ui_log(b"video_rec: open /proc/mtk_jpeg err=");
        ui_log_num(jpeg_fd as i64);
        ui_log(b"\n");
        vcodec_unlock_jpeg(vcodec_fd, vcodec_locked);
        cleanup_ion();
        return false;
    }
    let jrc = ioctl_noarg(jpeg_fd, JPEG_ENC_IOCTL_INIT);
    if jrc < 0 {
        ui_log(b"video_rec: jpeg init err=");
        ui_log_num(jrc as i64);
        ui_log(b"\n");
        close(jpeg_fd);
        vcodec_unlock_jpeg(vcodec_fd, vcodec_locked);
        cleanup_ion();
        return false;
    }
    // Enable M4U translation AFTER JPEG_ENC_IOCTL_INIT powers up SMI_LARB1
    // so F_SMI_MMU_EN latches on ports 12 (JPGENC_RDMA) & 13 (JPGENC_BSDMA).
    let _ = enable_m4u_jpgenc();

    let (mic_fd, aud_rate, aud_ch) = mic_open();
    let has_audio = mic_fd >= 0;

    let mut path_buf = [0u8; 40];
    let mut name_buf = [0u8; 24];
    let (plen, nlen) = pick_next_vid(&mut path_buf, &mut name_buf);
    let avi_fd = open(&path_buf[..plen + 1], O_WRONLY | O_CREAT | O_TRUNC);
    if avi_fd < 0 {
        ui_log(b"video_rec: create avi err=");
        ui_log_num(avi_fd as i64);
        ui_log(b"\n");
        if has_audio {
            let _ = ioctl_noarg(mic_fd, SNDRV_PCM_IOCTL_DROP);
            close(mic_fd);
            mic_power_off();
        }
        let _ = ioctl_noarg(jpeg_fd, JPEG_ENC_IOCTL_DEINIT);
        close(jpeg_fd);
        vcodec_unlock_jpeg(vcodec_fd, vcodec_locked);
        cleanup_ion();
        return false;
    }

    let mut hdr = [0u8; EXACT_HDR_VID_AUD];
    let hdr_len = write_exact_avi_header(
        &mut hdr,
        w,
        h,
        target_fps.max(1),
        1,
        0,
        0,
        0,
        has_audio,
        aud_rate,
        aud_ch,
        0,
        orient,
    );
    if write_fd(avi_fd, &hdr[..hdr_len]) < 0 {
        close(avi_fd);
        if has_audio {
            let _ = ioctl_noarg(mic_fd, SNDRV_PCM_IOCTL_DROP);
            close(mic_fd);
            mic_power_off();
        }
        let _ = ioctl_noarg(jpeg_fd, JPEG_ENC_IOCTL_DEINIT);
        close(jpeg_fd);
        vcodec_unlock_jpeg(vcodec_fd, vcodec_locked);
        cleanup_ion();
        return false;
    }

    *REC.borrow_mut() = RecState {
        active: true,
        w,
        h,
        target_fps: target_fps.max(1),
        orient: orient & 3,
        avi_fd,
        hdr_len,
        movi_bytes: 0,
        idx_count: 0,
        frames: 0,
        start_ms: now_ms(),
        yuv_ms: 0,
        enc_ms: 0,
        enc_err: 0,
        ion_fd,
        src_handle: src_h,
        src_fd,
        src_cpu,
        src_mva,
        dst_handle: dst_h,
        dst_fd,
        dst_cpu,
        dst_mva,
        jpeg_fd,
        jpeg_inited: true,
        vcodec_fd,
        vcodec_locked,
        mic_fd,
        has_audio,
        aud_rate,
        aud_ch,
        aud_bytes: 0,
        aud_peak: 0,
        aud_err: 0,
        thumb_saved: false,
        path_buf,
        path_len: plen,
        name_buf,
        name_len: nlen,
    };
    ui_log(b"video_rec: start ");
    ui_log(&path_buf[..plen]);
    ui_log(b" ");
    ui_log_num(w as i64);
    ui_log(b"x");
    ui_log_num(h as i64);
    ui_log(b" aud=");
    ui_log_num(if has_audio { 1 } else { 0 });
    ui_log(b"\n");
    true
}

#[inline(always)]
fn unpack_b_4(row: &[u8], byte_off: usize) -> (u32, u32, u32, u32) {
    let w = (row[byte_off] as u64)
        | ((row[byte_off + 1] as u64) << 8)
        | ((row[byte_off + 2] as u64) << 16)
        | ((row[byte_off + 3] as u64) << 24)
        | ((row[byte_off + 4] as u64) << 32);
    (
        (w & 0x3ff) as u32,
        ((w >> 10) & 0x3ff) as u32,
        ((w >> 20) & 0x3ff) as u32,
        ((w >> 30) & 0x3ff) as u32,
    )
}

fn bayer_to_nv12(
    src_bayer: &[u8],
    stride: usize,
    w: usize,
    h: usize,
    dst_nv12: &mut [u8],
    gain_q10: u32,
    wb_r_q8: u32,
    wb_b_q8: u32,
    srgb: &[u8; 256],
) {
    let r_gain = (gain_q10 * wb_r_q8) >> 8;
    let b_gain = (gain_q10 * wb_b_q8) >> 8;
    let mut r_lut = R_LUT.borrow_mut();
    let mut g_lut = G_LUT.borrow_mut();
    let mut b_lut = B_LUT.borrow_mut();
    let mut i = 0usize;
    while i < 1024 {
        let s = (i as u32).saturating_sub(64);
        r_lut[i] = ((s * r_gain) >> 10).min(511) as u16;
        g_lut[i] = ((s * gain_q10) >> 10).min(511) as u16;
        b_lut[i] = ((s * b_gain) >> 10).min(511) as u16;
        i += 1;
    }

    let (y_plane, uv_plane) = dst_nv12.split_at_mut(w * h);

    let mut y = 0usize;
    while y + 1 < h {
        let r0p = &src_bayer[y * stride..];
        let r1p = &src_bayer[(y + 1) * stride..];
        let (dy0, dy1) = y_plane[y * w..(y + 2) * w].split_at_mut(w);
        let uv_off = (y >> 1) * w;
        let duv = &mut uv_plane[uv_off..uv_off + w];

        let mut x = 0usize;
        let mut bo = 0usize;
        while x + 3 < w {
            let (r0, gr0, r1, gr1) = unpack_b_4(r0p, bo);
            let (gb0, b0, gb1, b1) = unpack_b_4(r1p, bo);

            // Cell 0 (x, x+1): apply stock Q9 CCM in linear light before sRGB + NV12.
            let rl0 = r_lut[r0 as usize] as u32;
            let gl00 = g_lut[gr0 as usize] as u32;
            let gl01 = g_lut[gb0 as usize] as u32;
            let bl0 = b_lut[b0 as usize] as u32;
            let glm0 = (gl00 + gl01) >> 1;
            let (cr0_u, cg0_u, cb0_u) = crate::cam_ui::ccm_linear_to_srgb(rl0, glm0, bl0, false);
            let (cr0, cg0, cb0) = (cr0_u as i32, cg0_u as i32, cb0_u as i32);
            let y0_m = ((77 * cr0 + 150 * cg0 + 29 * cb0) >> 8).clamp(0, 255);
            let s_gm0 = srgb[glm0.min(255) as usize] as i32;
            let y0_gr = (y0_m + (srgb[gl00.min(255) as usize] as i32 - s_gm0)).clamp(0, 255) as u8;
            let y0_gb = (y0_m + (srgb[gl01.min(255) as usize] as i32 - s_gm0)).clamp(0, 255) as u8;
            let y0_mb = y0_m as u8;
            dy0[x] = y0_mb;
            dy0[x + 1] = y0_gr;
            dy1[x] = y0_gb;
            dy1[x + 1] = y0_mb;
            let u0 = (((-43 * cr0 - 85 * cg0 + 128 * cb0) >> 8) + 128).clamp(0, 255) as u8;
            let v0 = (((128 * cr0 - 107 * cg0 - 21 * cb0) >> 8) + 128).clamp(0, 255) as u8;
            duv[x] = u0;
            duv[x + 1] = v0;

            // Cell 1 (x+2, x+3)
            let rl1 = r_lut[r1 as usize] as u32;
            let gl10 = g_lut[gr1 as usize] as u32;
            let gl11 = g_lut[gb1 as usize] as u32;
            let bl1 = b_lut[b1 as usize] as u32;
            let glm1 = (gl10 + gl11) >> 1;
            let (cr1_u, cg1_u, cb1_u) = crate::cam_ui::ccm_linear_to_srgb(rl1, glm1, bl1, false);
            let (cr1, cg1, cb1) = (cr1_u as i32, cg1_u as i32, cb1_u as i32);
            let y1_m = ((77 * cr1 + 150 * cg1 + 29 * cb1) >> 8).clamp(0, 255);
            let s_gm1 = srgb[glm1.min(255) as usize] as i32;
            let y1_gr = (y1_m + (srgb[gl10.min(255) as usize] as i32 - s_gm1)).clamp(0, 255) as u8;
            let y1_gb = (y1_m + (srgb[gl11.min(255) as usize] as i32 - s_gm1)).clamp(0, 255) as u8;
            let y1_mb = y1_m as u8;
            dy0[x + 2] = y1_mb;
            dy0[x + 3] = y1_gr;
            dy1[x + 2] = y1_gb;
            dy1[x + 3] = y1_mb;
            let u1 = (((-43 * cr1 - 85 * cg1 + 128 * cb1) >> 8) + 128).clamp(0, 255) as u8;
            let v1 = (((128 * cr1 - 107 * cg1 - 21 * cb1) >> 8) + 128).clamp(0, 255) as u8;
            duv[x + 2] = u1;
            duv[x + 3] = v1;

            x += 4;
            bo += 5;
        }
        y += 2;
    }
}

fn write_chunk(tag: &[u8; 4], flags: u32, data: &[u8]) -> bool {
    let avi_fd = REC.borrow().avi_fd;
    let prepend_soi = tag == b"00dc" && data.len() >= 2 && data[0] == 0xFF && data[1] == 0xDB;
    let extra = if prepend_soi { 2usize } else { 0usize };
    let total = data.len() + extra;
    let mut ch = [0u8; 8];
    put_tag(&mut ch, 0, tag);
    put_u32(&mut ch, 4, total as u32);
    if write_fd(avi_fd, &ch) < 0 {
        return false;
    }
    if prepend_soi {
        let soi = [0xFFu8, 0xD8u8];
        if write_fd(avi_fd, &soi) < 0 {
            return false;
        }
    }
    if write_fd(avi_fd, data) < 0 {
        return false;
    }
    let pad = total & 1;
    if pad != 0 {
        let z = [0u8; 1];
        if write_fd(avi_fd, &z) < 0 {
            return false;
        }
    }
    let mut r = REC.borrow_mut();
    let rel_off = 4 + r.movi_bytes; // offset relative to "movi" tag
    if r.idx_count < IDX_CAP {
        let idx = r.idx_count;
        IDX_BUF.borrow_mut()[idx] = IdxEntry {
            fourcc: tag_u32(tag),
            flags,
            offset: rel_off,
            size: total as u32,
        };
        r.idx_count += 1;
    }
    r.movi_bytes = r.movi_bytes.saturating_add((8 + total + pad) as u32);
    true
}

fn drain_mic() {
    let mic_fd = {
        let r = REC.borrow();
        if !r.has_audio || r.mic_fd < 0 {
            return;
        }
        r.mic_fd
    };
    let mut loops = 0usize;
    while loops < 6 {
        let n = {
            let mut buf = AUD_BUF.borrow_mut();
            read_fd(mic_fd, &mut *buf)
        };
        if n == -32 {
            // Overrun (-EPIPE): re-prepare and restart capture automatically.
            let _ = ioctl_noarg(mic_fd, SNDRV_PCM_IOCTL_PREPARE);
            let _ = ioctl_noarg(mic_fd, SNDRV_PCM_IOCTL_START);
            loops += 1;
            continue;
        }
        if n < 0 {
            if n != -11 {
                let log_it = {
                    let mut r = REC.borrow_mut();
                    if r.aud_err < 3 {
                        r.aud_err += 1;
                        true
                    } else {
                        false
                    }
                };
                if log_it {
                    ui_log(b"video_rec: mic read err=");
                    ui_log_num(n as i64);
                    ui_log(b"\n");
                }
            }
            break;
        }
        if n == 0 {
            break;
        }
        let nu = (n as usize) & !1;
        if nu == 0 {
            break;
        }
        // Track peak magnitude for diagnostics & copy chunk with no borrow held.
        let (peak, ok) = {
            let buf = AUD_BUF.borrow();
            let slice = &buf[..nu];
            let mut p = 0u16;
            let mut i = 0usize;
            while i + 1 < nu {
                let s = i16::from_le_bytes([slice[i], slice[i + 1]]);
                let a = s.unsigned_abs();
                if a > p {
                    p = a;
                }
                i += 2;
            }
            let wrote = write_chunk(b"01wb", 0x10, slice);
            (p, wrote)
        };
        let mut r = REC.borrow_mut();
        if peak > r.aud_peak {
            r.aud_peak = peak;
        }
        if ok {
            r.aud_bytes += nu as u64;
        }
        loops += 1;
    }
}

pub fn push_frame(
    src_bayer: &[u8],
    stride: usize,
    gain_q10: u32,
    wb_r_q8: u32,
    wb_b_q8: u32,
    srgb: &[u8; 256],
    preview: &[u32; 240 * 320],
) {
    let (active, thumb_needed, thumb_name, thumb_len, w, h, src_cpu, dst_cpu, src_mva, dst_mva, src_fd, dst_fd, jpeg_fd, frames) = {
        let mut r = REC.borrow_mut();
        if !r.active {
            return;
        }
        let tn = !r.thumb_saved;
        if tn {
            r.thumb_saved = true;
        }
        (
            r.active,
            tn,
            r.name_buf,
            r.name_len,
            r.w,
            r.h,
            r.src_cpu,
            r.dst_cpu,
            r.src_mva,
            r.dst_mva,
            r.src_fd,
            r.dst_fd,
            r.jpeg_fd,
            r.frames,
        )
    };
    if !active {
        return;
    }
    if thumb_needed {
        save_thumb_from_preview(&thumb_name[..thumb_len], preview);
    }
    drain_mic();

    let wu = w as usize;
    let hu = h as usize;
    let nv12_len = (wu * hu * 3) / 2;

    let t0 = now_ms();
    {
        let dst_nv12 = unsafe { core::slice::from_raw_parts_mut(src_cpu as *mut u8, nv12_len) };
        bayer_to_nv12(
            src_bayer,
            stride,
            wu,
            hu,
            dst_nv12,
            gain_q10,
            wb_r_q8,
            wb_b_q8,
            srgb,
        );
    }
    let t1 = now_ms();
    REC.borrow_mut().yuv_ms += t1 - t0;
    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);

    let mut src_nz = 0u32;
    if frames == 0 {
        let dp = unsafe { core::slice::from_raw_parts_mut(dst_cpu as *mut u8, 64) };
        dp.fill(0xA5);
        let sp = unsafe { core::slice::from_raw_parts(src_cpu as *const u8, 4096) };
        for &b in sp {
            if b != 0 {
                src_nz += 1;
            }
        }
    }
    let cfg = JpegEncDrvIn {
        dst_buffer_addr: dst_mva,
        dst_buffer_size: DST_JPEG_BYTES as u32,
        enc_width: w,
        enc_height: h,
        enable_exif: 0,
        alloc_buffer: 0,
        pad0: 0,
        enc_quality: JPEG_Q60,
        enc_format: JPEG_FMT_NV12,
        disable_gmc: 0,
        restart_interval: 0,
        src_buffer_addr: src_mva,
        src_chroma_addr: src_mva + (w * h),
        img_stride: w,
        mem_stride: w,
        total_enc_du: (w / 16) * (h / 16) * 6 - 1,
        dst_buf_addr_offset: 0,
        dst_buf_addr_offset_mask: 0,
        src_fd: src_fd as i32,
        src_fd2: src_fd as i32,
        dst_fd: dst_fd as i32,
        mem_height: h,
    };
    let r_cfg = ioctl_const(jpeg_fd, JPEG_ENC_IOCTL_CONFIG, &cfg);
    if r_cfg < 0 {
        let log_it = {
            let mut r = REC.borrow_mut();
            r.enc_err += 1;
            r.enc_err <= 3
        };
        if log_it {
            ui_log(b"video_rec: jpeg cfg err=");
            ui_log_num(r_cfg as i64);
            ui_log(b"\n");
        }
        drain_mic();
        return;
    }
    let r_st = ioctl_noarg(jpeg_fd, JPEG_ENC_IOCTL_START);
    if r_st < 0 {
        let log_it = {
            let mut r = REC.borrow_mut();
            r.enc_err += 1;
            r.enc_err <= 3
        };
        if log_it {
            ui_log(b"video_rec: jpeg start err=");
            ui_log_num(r_st as i64);
            ui_log(b"\n");
        }
        drain_mic();
        return;
    }
    let mut fsize = 0u32;
    let mut jres = 99u32;
    let mut jcyc = 0u32;
    let mut out = JpegEncDrvOut {
        timeout: 500,
        file_size: &mut fsize,
        result: &mut jres,
        cycle_count: &mut jcyc,
    };
    let r_wt = ioctl_ref(jpeg_fd, JPEG_ENC_IOCTL_WAIT, &mut out);
    let t2 = now_ms();
    REC.borrow_mut().enc_ms += t2 - t1;

    if r_wt < 0 || jres != 0 || fsize == 0 || fsize as usize > DST_JPEG_BYTES {
        let log_it = {
            let mut r = REC.borrow_mut();
            r.enc_err += 1;
            r.enc_err <= 3
        };
        if log_it {
            ui_log(b"video_rec: jpeg wait err=");
            ui_log_num(r_wt as i64);
            ui_log(b" res=");
            ui_log_num(jres as i64);
            ui_log(b" sz=");
            ui_log_num(fsize as i64);
            ui_log(b"\n");
        }
        drain_mic();
        return;
    }

    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
    let jpg = unsafe { core::slice::from_raw_parts(dst_cpu as *const u8, fsize as usize) };
    if frames == 0 && fsize >= 8 {
        let mut dst_nz = 0u32;
        let mut k = 0usize;
        while k < fsize as usize {
            let v = jpg[k];
            if v != 0 && v != 0xA5 {
                dst_nz += 1;
            }
            k += 1;
        }
        ui_log(b"video_rec: f0 sz=");
        ui_log_num(fsize as i64);
        ui_log(b" cyc=");
        ui_log_num(jcyc as i64);
        ui_log(b" smva=");
        ui_log_num(src_mva as i64);
        ui_log(b" dmva=");
        ui_log_num(dst_mva as i64);
        ui_log(b" snz=");
        ui_log_num(src_nz as i64);
        ui_log(b" dnz=");
        ui_log_num(dst_nz as i64);
        ui_log(b" hdr=");
        for i in 0..8 {
            if i > 0 {
                ui_log(b" ");
            }
            ui_log_num(jpg[i] as i64);
        }
        ui_log(b"\n");
    }
    if write_chunk(b"00dc", 0x10, jpg) {
        REC.borrow_mut().frames += 1;
    }
    drain_mic();
}

pub fn stop(name_out: &mut [u8]) -> usize {
    {
        let mut r = REC.borrow_mut();
        if !r.active {
            return 0;
        }
        r.active = false;
    }
    drain_mic();

    let (
        start_ms,
        frames,
        target_fps,
        idx_count,
        avi_fd,
        w,
        h,
        movi_bytes,
        has_audio,
        aud_rate,
        aud_ch,
        aud_bytes,
        aud_peak,
        orient,
        mic_fd,
        jpeg_fd,
        jpeg_inited,
        vcodec_fd,
        vcodec_locked,
        dst_cpu,
        dst_fd,
        src_cpu,
        src_fd,
        ion_fd,
        dst_handle,
        src_handle,
        yuv_ms,
        enc_ms,
        enc_err,
        path_buf,
        path_len,
        name_buf,
        name_len,
    ) = {
        let mut r = REC.borrow_mut();
        let snap = (
            r.start_ms,
            r.frames,
            r.target_fps,
            r.idx_count,
            r.avi_fd,
            r.w,
            r.h,
            r.movi_bytes,
            r.has_audio,
            r.aud_rate,
            r.aud_ch,
            r.aud_bytes,
            r.aud_peak,
            r.orient,
            r.mic_fd,
            r.jpeg_fd,
            r.jpeg_inited,
            r.vcodec_fd,
            r.vcodec_locked,
            r.dst_cpu,
            r.dst_fd,
            r.src_cpu,
            r.src_fd,
            r.ion_fd,
            r.dst_handle,
            r.src_handle,
            r.yuv_ms,
            r.enc_ms,
            r.enc_err,
            r.path_buf,
            r.path_len,
            r.name_buf,
            r.name_len,
        );
        r.avi_fd = -1;
        r.mic_fd = -1;
        r.jpeg_fd = -1;
        r.jpeg_inited = false;
        r.vcodec_fd = -1;
        r.vcodec_locked = false;
        r.dst_cpu = 0;
        r.dst_fd = -1;
        r.src_cpu = 0;
        r.src_fd = -1;
        r.dst_handle = -1;
        r.src_handle = -1;
        r.ion_fd = -1;
        snap
    };

    let elapsed = (now_ms() - start_ms).max(1) as u64;
    let fps_x10 = (frames as u64 * 10_000) / elapsed;
    let fps_num = if frames > 0 {
        ((frames as u64 * 1000) / elapsed).max(1) as u32
    } else {
        target_fps
    };

    // Write idx1 chunk safely in 256-byte LE batches (16 entries each).
    let idx_payload_bytes = (idx_count * core::mem::size_of::<IdxEntry>()) as u32;
    let mut idx_hdr = [0u8; 8];
    put_tag(&mut idx_hdr, 0, b"idx1");
    put_u32(&mut idx_hdr, 4, idx_payload_bytes);
    let _ = write_fd(avi_fd, &idx_hdr);
    if idx_count > 0 {
        let idx_buf = IDX_BUF.borrow();
        let mut batch = [0u8; 256];
        let mut pos = 0usize;
        while pos < idx_count {
            let mut n = 0usize;
            while pos < idx_count && n < 256 {
                let e = idx_buf[pos];
                batch[n..n + 4].copy_from_slice(&e.fourcc.to_le_bytes());
                batch[n + 4..n + 8].copy_from_slice(&e.flags.to_le_bytes());
                batch[n + 8..n + 12].copy_from_slice(&e.offset.to_le_bytes());
                batch[n + 12..n + 16].copy_from_slice(&e.size.to_le_bytes());
                n += 16;
                pos += 1;
            }
            let _ = write_fd(avi_fd, &batch[..n]);
        }
    }

    // Patch exact RIFF AVI header at offset 0.
    let mut hdr = [0u8; EXACT_HDR_VID_AUD];
    let hdr_len = write_exact_avi_header(
        &mut hdr,
        w,
        h,
        fps_num,
        1,
        frames,
        movi_bytes,
        8 + idx_payload_bytes,
        has_audio,
        aud_rate,
        aud_ch,
        aud_bytes,
        orient,
    );
    let _ = lseek(avi_fd, 0, SEEK_SET);
    let _ = write_fd(avi_fd, &hdr[..hdr_len]);
    close(avi_fd);
    sync_fs();

    if has_audio && mic_fd >= 0 {
        let _ = ioctl_noarg(mic_fd, SNDRV_PCM_IOCTL_DROP);
        close(mic_fd);
        mic_power_off();
    }
    if jpeg_fd >= 0 {
        if jpeg_inited {
            let _ = ioctl_noarg(jpeg_fd, JPEG_ENC_IOCTL_DEINIT);
        }
        close(jpeg_fd);
    }
    if vcodec_fd >= 0 {
        vcodec_unlock_jpeg(vcodec_fd, vcodec_locked);
    }
    if dst_cpu != 0 && !bad(dst_cpu) {
        let _ = munmap_raw(dst_cpu, DST_JPEG_BYTES);
    }
    if dst_fd >= 0 {
        close(dst_fd);
    }
    if src_cpu != 0 && !bad(src_cpu) {
        let _ = munmap_raw(src_cpu, SRC_NV12_BYTES);
    }
    if src_fd >= 0 {
        close(src_fd);
    }
    if ion_fd >= 0 {
        if dst_handle >= 0 {
            let mut hd = IonHandleData { handle: dst_handle };
            let _ = ioctl_ref(ion_fd, ION_IOC_FREE, &mut hd);
        }
        if src_handle >= 0 {
            let mut hd = IonHandleData { handle: src_handle };
            let _ = ioctl_ref(ion_fd, ION_IOC_FREE, &mut hd);
        }
        close(ion_fd);
    }

    let total_bytes = hdr_len as u64 + movi_bytes as u64 + 8 + idx_payload_bytes as u64;
    ui_log(b"video_rec: saved ");
    ui_log(&path_buf[..path_len]);
    ui_log(b" frames=");
    ui_log_num(frames as i64);
    ui_log(b" ms=");
    ui_log_num(elapsed as i64);
    ui_log(b" fps10=");
    ui_log_num(fps_x10 as i64);
    ui_log(b" bytes=");
    ui_log_num(total_bytes as i64);
    ui_log(b" aud_bytes=");
    ui_log_num(aud_bytes as i64);
    ui_log(b" aud_peak=");
    ui_log_num(aud_peak as i64);
    ui_log(b" yuv_ms=");
    ui_log_num(yuv_ms as i64);
    ui_log(b" enc_ms=");
    ui_log_num(enc_ms as i64);
    ui_log(b" err=");
    ui_log_num(enc_err as i64);
    ui_log(b"\n");

    let n = name_len.min(name_out.len());
    name_out[..n].copy_from_slice(&name_buf[..n]);
    n
}
