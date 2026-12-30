//! Camera UI hardware controller for `vortex-fb`.
//!
//! Owns the camera devices while `ScreenId::Camera` is open, using static
//! buffers only (one ION capture buffer + one 240x320 RGB preview buffer) and
//! the direct-MMIO ISP/SENINF/TG path verified on `v464`..`v467`.
//!
//! Quality mode streams `1600x1200` (`MSDK_SCENARIO_ID_VIDEO_PREVIEW = 2`);
//! Smooth mode streams `1280x720` (`MSDK_SCENARIO_ID_HIGH_SPEED_VIDEO = 3`).
//! Photos always capture the full `1600x1200` readout
//! (`MSDK_SCENARIO_ID_CAMERA_CAPTURE_JPEG = 1`) as `/mnt/photos/IMG_NNNN.png`.

#![allow(dead_code)]

use crate::{
    close, ioctl_noarg, ioctl_ref, mkdir_p_one, munmap_raw, now_ms, open, read_fd, sleep_ns,
    sync_fs, sys6, ui_log, ui_log_num, write_fd, BssCell, O_CREAT, O_RDONLY, O_RDWR, O_TRUNC,
    O_WRONLY, SYS_MMAP2,
};

const CAM_FEATURE: usize = 0xc010_690f;
const CAM_CONTROL: usize = 0xc010_6914;
const CAM_SET_MCLK: usize = 0xc00c_693c;
const CAM_SET_DRIVER: u32 = 0xc23;
const CAM_OPEN: u32 = 0xc21;
const CAM_CLOSE: u32 = 0xc22;
const CAM_SET_ESHUTTER: u32 = 0xbbc;
const CAM_SET_GAIN: u32 = 0xbbe;
const CAM_SET_REGISTER: u32 = 0xbc3;
const CAM_GET_REGISTER: u32 = 0xbc4;
const CAM_SUSPEND: u32 = 0xc1f;
const CAM_SCENARIO_CAPTURE: u32 = 1;
const CAM_SCENARIO_VIDEO: u32 = 2;
const CAM_SCENARIO_HS_VIDEO: u32 = 3;

const CAM_FULL_W: usize = 1600;
const CAM_FULL_H: usize = 1200;
const CAM_FULL_STRIDE: usize = 2000;
const CAM_SMOOTH_W: u32 = 1280;
const CAM_SMOOTH_H: u32 = 720;
const CAM_ALLOC_BYTES: usize = 0x0024_a000; // 1600*1200*10/8 rounded to 4 KiB
const CAM_ION_TOTAL: usize = CAM_ALLOC_BYTES * 2; // double-buffered ION ping-pong
const FILTERED_ROW: usize = 1 + CAM_FULL_W * 3;

const IMGSYS_LEN: usize = 0x10000; // ISP_REG_RANGE (includes inner regs at 0xf300)
const SENINF_LEN: usize = 0x4000;
const ANALOG_LEN: usize = 0x20000;
const GPIO_LEN: usize = 0x1000;

const ION_IOC_ALLOC: usize = 0xc014_4900;
const ION_IOC_FREE: usize = 0xc004_4901;
const ION_IOC_MAP: usize = 0xc008_4902;
const ION_IOC_SHARE: usize = 0xc008_4904;
const ION_IOC_CUSTOM: usize = 0xc008_4906;
const ION_CMD_SYSTEM: u32 = 0;
const ION_CMD_MULTIMEDIA: u32 = 1;
const ION_MM_CONFIG_BUFFER: u32 = 0;
const ION_SYS_CACHE_SYNC: u32 = 0;
const ION_SYS_GET_PHYS: u32 = 1;
const ION_CACHE_INVALID_BY_RANGE: u32 = 1;
const ION_FLAG_CACHED: u32 = 1;
const ION_FLAG_CACHED_NEEDS_SYNC: u32 = 2;
const ION_HEAP_CAMERA_MASK: u32 = 1 << 12;
const M4U_PORT_CAM_IMGO: usize = 18;
const M4U_IOCTL_CONFIG_PORT_ARRAY: usize = 0x4004_671a;

const ISP_RESET_CAM_P1: usize = 0x0000_6b00;
const ISP_RESET_BUF: usize = 0x0000_6b04;
const ISP_WAIT_IRQ: usize = 0x4054_6b09;
const ISP_BUFFER_CTRL: usize = 0xc014_6b0e;
const ISP_BUF_IMGO: u32 = 4;
const ISP_RT_BUF_CTRL_DMA_EN: u32 = 5;
const ISP_RT_DMA_IMGO: usize = 4;
const ISP_RT_DMA_MAX: usize = 22;

const CAM_MODE_NV: &[u8] = b"/mnt/vendor/nvdata/vortex/cam-mode\0";
const CAM_MODE_TMP: &[u8] = b"/data/local/tmp/vx-cam-mode\0";

#[repr(C)]
struct CamMclk {
    on: u8,
    freq: u32,
    tg: u8,
}

#[repr(C)]
struct CamControl {
    invoke: u32,
    scenario: u32,
    window: *mut u8,
    config: *mut u8,
}

#[repr(C)]
struct CamReg {
    addr: u32,
    data: u32,
}

#[repr(C)]
struct CamFeature {
    invoke: u32,
    feature: u32,
    para: *mut u8,
    para_len: *mut u32,
}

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
#[derive(Clone, Copy)]
struct IspRtBufInfo {
    mem_id: u32,
    size: u32,
    base_v_addr_lo: u32,
    base_v_addr_hi: u32,
    base_p_addr: u32,
    time_stamp_s: u32,
    time_stamp_us: u32,
    b_filled: u32,
    b_process_raw: u32,
    image: [u32; 13],
    rrz_info: [u32; 6],
    dmao_crop: [u32; 4],
    b_dequeued: u32,
    buf_idx: i32,
}

#[repr(C)]
struct IspBufferCtrl {
    ctrl: u32,
    buf_id: u32,
    data_ptr: *mut IspRtBufInfo,
    ex_data_ptr: *mut IspRtBufInfo,
    p_extend: *mut u8,
}

#[repr(C)]
struct IspWaitIrq {
    clear: u32,
    typ: u32,
    status: u32,
    user_number: i32,
    timeout: u32,
    user_name: u32,
    irq_tstamp: u32,
    b_dump_reg: u32,
    ui_type: u32,
    ui_status: u32,
    ui_user_key: i32,
    time_info: [u32; 7],
    eis_sec: u32,
    eis_usec: u32,
    spec_user: u32,
}

#[cfg(target_arch = "arm")]
const _: () = {
    assert!(core::mem::size_of::<IonAllocData>() == 20);
    assert!(core::mem::size_of::<IonMmData>() == 48);
    assert!(core::mem::size_of::<IonSysData>() == 96);
    assert!(core::mem::size_of::<IonSysCacheSync>() == 96);
    assert!(core::mem::size_of::<IspRtBufInfo>() == 136);
    assert!(core::mem::size_of::<IspBufferCtrl>() == 20);
    assert!(core::mem::size_of::<IspWaitIrq>() == 84);
};

struct CamState {
    active: bool,
    smooth: bool,
    w: u32,
    h: u32,
    stride: u32,
    isp_fd: isize,
    kd_fd: isize,
    mclk_on: bool,
    img: MmioRegion,
    seninf: MmioRegion,
    analog: MmioRegion,
    gpiom: MmioRegion,
    ion_fd: isize,
    ion_handle: i32,
    ion_buf_fd: isize,
    ion_cpu: isize,
    ion_mva: u32,
    frames: u32,
    gain_q10: u32,
    wb_r_q8: u32,
    wb_b_q8: u32,
    hw_gain: u32,
    hw_shutter: u32,
    test_pattern: bool,
    write_idx: usize,
    fps_t0: i64,
    fps_frames: u32,
    t_wait_ms: i64,
    t_proc_ms: i64,
    t_draw_ms: i64,
    t_flip_ms: i64,
    ui_mode: crate::ui::CamMode,
}

// Photographic S-curve sRGB LUT: deeper clean shadows (suppresses dark
// read-noise haze), richer midtone contrast, strictly non-decreasing.
const SRGB_LUT: [u8; 256] = [
      0,   3,   7,  12,  23,  27,  30,  33,  36,  39,  42,  45,  47,  50,  52,  55,
     57,  59,  62,  64,  66,  68,  70,  73,  75,  77,  79,  81,  83,  85,  87,  88,
     90,  92,  94,  96,  98,  99, 101, 103, 105, 106, 108, 110, 111, 113, 114, 116,
    118, 119, 121, 122, 124, 125, 127, 128, 130, 131, 132, 134, 135, 137, 138, 139,
    141, 142, 143, 144, 146, 147, 148, 149, 151, 152, 153, 154, 155, 157, 158, 159,
    160, 161, 162, 163, 164, 165, 166, 167, 168, 169, 170, 171, 172, 173, 174, 175,
    176, 177, 178, 179, 180, 181, 182, 183, 183, 184, 185, 186, 187, 188, 188, 189,
    190, 191, 192, 192, 193, 194, 195, 195, 196, 197, 198, 198, 199, 200, 200, 201,
    202, 202, 203, 204, 204, 205, 206, 206, 207, 208, 208, 209, 209, 210, 211, 211,
    212, 212, 213, 214, 214, 215, 215, 216, 216, 217, 217, 218, 218, 219, 219, 220,
    220, 221, 221, 222, 222, 223, 223, 224, 224, 225, 225, 226, 226, 227, 227, 227,
    228, 228, 229, 229, 230, 230, 230, 231, 231, 232, 232, 232, 233, 233, 234, 234,
    234, 235, 235, 236, 236, 236, 237, 237, 237, 238, 238, 239, 239, 239, 240, 240,
    240, 241, 241, 241, 242, 242, 242, 243, 243, 243, 244, 244, 244, 245, 245, 245,
    246, 246, 246, 247, 247, 247, 248, 248, 248, 248, 249, 249, 249, 250, 250, 250,
    251, 251, 251, 251, 252, 252, 252, 253, 253, 253, 254, 254, 254, 254, 255, 255,
];

static PREVIEW: BssCell<[u32; 240 * 320]> = BssCell::new([0; 240 * 320]);
static SX_LUT: BssCell<[u16; 320]> = BssCell::new([0; 320]);
static PNG_ROWS: BssCell<[[u16; CAM_FULL_W]; 3]> = BssCell::new([[0; CAM_FULL_W]; 3]);
static PNG_ROW: BssCell<[u8; FILTERED_ROW]> = BssCell::new([0; FILTERED_ROW]);
static PNG_PREV_RGB: BssCell<[u8; CAM_FULL_W * 3]> = BssCell::new([0; CAM_FULL_W * 3]);
static PNG_RAW_RING: BssCell<[[u8; CAM_FULL_W * 3]; 3]> = BssCell::new([[0; CAM_FULL_W * 3]; 3]);
static LZ_BUF: BssCell<[u8; 65536]> = BssCell::new([0; 65536]);
static LZ_HEAD: BssCell<[u32; 4096]> = BssCell::new([u32::MAX; 4096]);
static LZ_HEAD2: BssCell<[u32; 4096]> = BssCell::new([u32::MAX; 4096]);
static IDAT_BUF: BssCell<[u8; 16384]> = BssCell::new([0; 16384]);
static PNG_DENOISE_RGB: BssCell<[u8; CAM_FULL_W * 3]> = BssCell::new([0; CAM_FULL_W * 3]);
const LZ_TOK_CAP: usize = 32768;
static LZ_TOK_LIT: BssCell<[u16; LZ_TOK_CAP]> = BssCell::new([0; LZ_TOK_CAP]);
static LZ_TOK_DIST: BssCell<[u16; LZ_TOK_CAP]> = BssCell::new([0; LZ_TOK_CAP]);

static STATE: BssCell<CamState> = BssCell::new(CamState {
    active: false,
    smooth: false,
    w: CAM_FULL_W as u32,
    h: CAM_FULL_H as u32,
    stride: CAM_FULL_STRIDE as u32,
    isp_fd: -1,
    kd_fd: -1,
    mclk_on: false,
    img: MmioRegion::EMPTY,
    seninf: MmioRegion::EMPTY,
    analog: MmioRegion::EMPTY,
    gpiom: MmioRegion::EMPTY,
    ion_fd: -1,
    ion_handle: -1,
    ion_buf_fd: -1,
    ion_cpu: 0,
    ion_mva: 0,
    frames: 0,
    gain_q10: 273,
    wb_r_q8: 320,
    wb_b_q8: 320,
    hw_gain: 128,
    hw_shutter: 1224,
    test_pattern: false,
    write_idx: 0,
    fps_t0: 0,
    fps_frames: 0,
    t_wait_ms: 0,
    t_proc_ms: 0,
    t_draw_ms: 0,
    t_flip_ms: 0,
    ui_mode: crate::ui::CamMode::Photo,
});

fn cam_bad(p: isize) -> bool {
    (p as usize) >= (-4095isize) as usize
}

#[derive(Clone, Copy)]
struct MmioRegion {
    base: isize,
    len: usize,
}

impl MmioRegion {
    const EMPTY: Self = Self { base: 0, len: 0 };

    #[inline(always)]
    fn is_valid(&self) -> bool {
        self.base != 0 && !cam_bad(self.base) && self.len >= 4
    }

    fn map(fd: isize, pgoff: usize, len: usize) -> Self {
        let p = unsafe { sys6(SYS_MMAP2, 0, len, 3, 1, fd as usize, pgoff) };
        if cam_bad(p) {
            Self::EMPTY
        } else {
            Self { base: p, len }
        }
    }

    fn unmap(&mut self) {
        if self.is_valid() {
            let _ = munmap_raw(self.base, self.len);
        }
        *self = Self::EMPTY;
    }

    #[inline(always)]
    fn rd(&self, off: usize) -> u32 {
        assert!(self.is_valid() && off + 4 <= self.len && (off & 3) == 0);
        unsafe { core::ptr::read_volatile((self.base as *const u8).add(off) as *const u32) }
    }

    #[inline(always)]
    fn wr(&self, off: usize, v: u32) {
        assert!(self.is_valid() && off + 4 <= self.len && (off & 3) == 0);
        unsafe { core::ptr::write_volatile((self.base as *mut u8).add(off) as *mut u32, v) }
    }

    #[inline(always)]
    fn or(&self, off: usize, mask: u32) {
        let v = self.rd(off);
        self.wr(off, v | mask);
    }

    #[inline(always)]
    fn and(&self, off: usize, mask: u32) {
        let v = self.rd(off);
        self.wr(off, v & mask);
    }
}

fn cam_sleep_us(us: u32) {
    sleep_ns(0, (us * 1000) as i32);
}

fn mkdir_p(path: &[u8]) {
    let _ = mkdir_p_one(path, 0o755);
}

fn write_small(path: &[u8], data: &[u8]) -> bool {
    let fd = open(path, O_WRONLY | O_CREAT | O_TRUNC);
    if fd < 0 {
        return false;
    }
    let ok = write_fd(fd, data) == data.len() as isize;
    close(fd);
    ok
}

pub fn read_saved_mode() -> crate::ui::CamMode {
    {
        let mut buf = [0u8; 16];
        let mut fd = open(CAM_MODE_NV, O_RDONLY);
        if fd < 0 {
            fd = open(CAM_MODE_TMP, O_RDONLY);
        }
        if fd < 0 {
            return crate::ui::CamMode::Photo;
        }
        let n = read_fd(fd, &mut buf);
        close(fd);
        if n >= 6 && &buf[..6] == b"smooth" {
            crate::ui::CamMode::Smooth
        } else if n >= 5 && &buf[..5] == b"video" {
            crate::ui::CamMode::Video
        } else {
            crate::ui::CamMode::Photo
        }
    }
}

pub fn save_mode(m: crate::ui::CamMode) {
    mkdir_p(b"/mnt/vendor/nvdata/vortex\0");
    mkdir_p(b"/data/local\0");
    mkdir_p(b"/data/local/tmp\0");
    let val: &[u8] = match m {
        crate::ui::CamMode::Photo => b"photo\n",
        crate::ui::CamMode::Video => b"video\n",
        crate::ui::CamMode::Smooth => b"smooth\n",
    };
    let _ = write_small(CAM_MODE_NV, val);
    let _ = write_small(CAM_MODE_TMP, val);
}

pub fn mode() -> crate::ui::CamMode {
    STATE.borrow().ui_mode
}

pub fn set_mode(m: crate::ui::CamMode) -> bool {
    STATE.borrow_mut().ui_mode = m;
    save_mode(m);
    let want_smooth = m == crate::ui::CamMode::Smooth;
    let (active, smooth) = {
        let s = STATE.borrow();
        (s.active, s.smooth)
    };
    if !active || smooth != want_smooth {
        let ok = open_stream(want_smooth);
        STATE.borrow_mut().ui_mode = m;
        ok
    } else {
        true
    }
}

pub fn read_smooth_mode() -> bool {
    read_saved_mode() == crate::ui::CamMode::Smooth
}

pub fn save_smooth_mode(smooth: bool) {
    save_mode(if smooth {
        crate::ui::CamMode::Smooth
    } else {
        crate::ui::CamMode::Photo
    });
}

pub fn is_smooth() -> bool {
    STATE.borrow().smooth
}

pub fn is_active() -> bool {
    STATE.borrow().active
}

pub fn frame_count() -> u32 {
    STATE.borrow().frames
}

pub fn with_preview<R>(f: impl FnOnce(&[u32; 240 * 320]) -> R) -> R {
    let p = PREVIEW.borrow();
    f(&p)
}

fn ion_invalidate(va: usize, size: u32) -> isize {
    let (ion_fd, ion_handle) = {
        let s = STATE.borrow();
        (s.ion_fd, s.ion_handle)
    };
    if ion_fd < 0 || ion_handle < 0 {
        return -1;
    }
    let mut cs = IonSysCacheSync {
        sys_cmd: ION_SYS_CACHE_SYNC,
        pad0: 0,
        handle: ion_handle,
        va: va as u32,
        size,
        sync_type: ION_CACHE_INVALID_BY_RANGE,
        iova: 0,
        tail: [0; 64],
    };
    let mut custom = IonCustomData {
        cmd: ION_CMD_SYSTEM,
        arg: &mut cs as *mut _ as u32,
    };
    ioctl_ref(ion_fd, ION_IOC_CUSTOM, &mut custom)
}

fn cam_feature_word(fd: isize, feature: u32, word: &mut u32) -> isize {
    let mut len = 4u32;
    let mut req = CamFeature {
        invoke: 0,
        feature,
        para: word as *mut u32 as *mut u8,
        para_len: &mut len,
    };
    ioctl_ref(fd, CAM_FEATURE, &mut req)
}

fn cam_feature_u64(fd: isize, feature: u32, mut val: u64) -> isize {
    let mut len = 8u32;
    let mut req = CamFeature {
        invoke: 0,
        feature,
        para: &mut val as *mut u64 as *mut u8,
        para_len: &mut len,
    };
    ioctl_ref(fd, CAM_FEATURE, &mut req)
}

fn cam_set_gain(fd: isize, gain: u32) {
    let g = gain.clamp(64, 512);
    let _ = cam_feature_u64(fd, CAM_SET_GAIN, g as u64);
}

fn cam_set_shutter(fd: isize, shutter: u32) {
    let s = shutter.clamp(16, 4800);
    let _ = cam_feature_u64(fd, CAM_SET_ESHUTTER, s as u64);
}

fn cam_set_reg(fd: isize, addr: u32, data: u32) {
    let mut reg = CamReg { addr, data };
    let mut len = 8u32;
    let mut req = CamFeature {
        invoke: 0,
        feature: CAM_SET_REGISTER,
        para: &mut reg as *mut CamReg as *mut u8,
        para_len: &mut len,
    };
    let _ = ioctl_ref(fd, CAM_FEATURE, &mut req);
}

fn cam_get_reg(fd: isize, addr: u32) -> u32 {
    let mut reg = CamReg { addr, data: 0 };
    let mut len = 8u32;
    let mut req = CamFeature {
        invoke: 0,
        feature: CAM_GET_REGISTER,
        para: &mut reg as *mut CamReg as *mut u8,
        para_len: &mut len,
    };
    let _ = ioctl_ref(fd, CAM_FEATURE, &mut req);
    reg.data
}

pub fn is_pattern() -> bool {
    STATE.borrow().test_pattern
}

pub fn toggle_pattern() -> bool {
    let (active, kd_fd, next) = {
        let mut s = STATE.borrow_mut();
        if !s.active || s.kd_fd < 0 {
            return false;
        }
        s.test_pattern = !s.test_pattern;
        (s.active, s.kd_fd, s.test_pattern)
    };
    if !active || kd_fd < 0 {
        return false;
    }
    cam_set_reg(kd_fd, 0x3c00, if next { 0x04 } else { 0x43 });
    let rb = cam_get_reg(kd_fd, 0x3c00);
    ui_log(b"cam_ui: pat=");
    ui_log_num(if next { 1 } else { 0 });
    ui_log(b" r3c00=");
    ui_log_num(rb as i64);
    ui_log(b"\n");
    next
}

fn cam_mclk(fd: isize, on: u8) -> isize {
    let mut req = CamMclk {
        on,
        freq: 24,
        tg: 0,
    };
    ioctl_ref(fd, CAM_SET_MCLK, &mut req)
}

fn cam_m4u_enable_imgo() {
    let mut fd = open(b"/proc/m4u\0", O_RDWR);
    if fd < 0 {
        fd = open(b"/dev/m4u\0", O_RDWR);
    }
    if fd < 0 {
        return;
    }
    let mut ports = [0u8; 29];
    ports[M4U_PORT_CAM_IMGO] = 3;
    let _ = ioctl_ref(fd, M4U_IOCTL_CONFIG_PORT_ARRAY, &mut ports);
    close(fd);
}

fn cam_program_frontend(seninf: MmioRegion, analog: MmioRegion, img: MmioRegion, w: u32, h: u32) {
    img.wr( 0x0008, 0x0000_03e1);
    let seninf_or = [0x120usize, 0x520, 0x920, 0xd20];
    for &off in &seninf_or {
        seninf.or( off, 0x8000_0000);
    }
    let seninf_en = [0x100usize, 0x500, 0x900];
    for &off in &seninf_en {
        seninf.or( off, 1);
    }
    seninf.wr( 0x0, 0x0000_0c00);
    seninf.wr( 0x8, 0x0000_3210);
    seninf.wr( 0x120, 0xa6df_8180);
    seninf.wr( 0x124, 0x8000_007f);

    analog.and( 0x4c, 0xfefb_efbe);
    analog.and( 0x50, 0xfefb_efbe);
    let mipi_or8 = [0x00usize, 0x04, 0x08, 0x0c, 0x10];
    for &off in &mipi_or8 {
        analog.or( off, 8);
    }
    let old = analog.rd( 0x24);
    analog.wr( 0x24, old | 1);
    analog.wr( 0x24, old | 0x11);
    cam_sleep_us(30);
    analog.and( 0x24, !0x10);
    analog.or( 0x20, 3);
    cam_sleep_us(1);
    for &off in &mipi_or8 {
        analog.or( off, 1);
    }
    analog.wr( 0x28, 0x0000_0024);
    analog.wr( 0x30, 0x1080_3393);

    seninf.wr( 0x200, 0x8000_0005);
    seninf.wr( 0x204, 0x0000_0000);
    seninf.wr( 0x208, 0x0030_0004);
    seninf.wr( 0x324, 0xe400_0000);
    seninf.wr( 0x360, 0x0000_2d80);
    seninf.wr( 0x364, 0x000a_0000);
    seninf.wr( 0x368, 0x0000_0007);
    seninf.wr( 0x36c, 0x0000_0070);
    seninf.wr( 0x374, 0x0000_000e);
    seninf.wr( 0x378, 0x0004_0820);
    seninf.wr( 0x37c, 0x2011_0815);
    seninf.wr( 0x384, 0x0101_0101);
    seninf.wr( 0x388, 0x0000_00e4);
    seninf.wr( 0x390, 0x0101_0000);
    seninf.wr( 0x3cc, 0x0101_0101);

    for &b in &[0x10u32, 1, 2, 4, 8] {
        seninf.or( 0x3d8, b);
    }
    seninf.or( 0x338, 1);
    seninf.wr( 0x33c, 0x1541);
    seninf.or( 0x338, 4);
    cam_sleep_us(500);
    seninf.and( 0x338, !1);
    seninf.and( 0x3d8, !0x1f);
    seninf.wr( 0x3ac, 0x0000_0000);
    let mut v = seninf.rd( 0x100);
    seninf.wr( 0x100, (v & !0xf000) | 0x8000);
    seninf.wr( 0x3a8, 0x1500);
    seninf.wr( 0x3a0, 0x0589_6171);
    seninf.wr( 0x3b0, 0x8000_7fff);
    seninf.wr( 0x3d8, 0x10);
    seninf.wr( 0x3dc, 0x0000_0000);
    seninf.wr( 0x3e4, 0x0000_0000);

    // Pulse MUX0 reset bits [1:0] after CSI2 setup (setSeninfMuxCtrl).
    let m0 = seninf.rd( 0x120);
    seninf.wr( 0x120, m0 | 3);
    seninf.wr( 0x120, m0 & !3);

    // TG setup.
    v = img.rd( 0x4410);
    img.wr( 0x4410, (v | 2) & !0x300);
    v = img.rd( 0x4028) | 0x0100_0000;
    v = (v & !0x0007_0000) | 0x0001_0000;
    img.wr( 0x4028, v);
    img.and( 0x4420, !0x10);
    img.and( 0x4420, !3);
    img.wr( 0x4418, w << 16);
    img.wr( 0x441c, h << 16);
    let wh = (h << 16) | w;
    img.wr( 0x4424, 0x0000_1430);
    img.wr( 0x4434, 0x0000_0010);
    img.wr( 0x4438, 0x0fff_ffff);
    img.wr( 0x44f0, wh);
    img.wr( 0x44f4, 0x0000_0010);
    img.wr( 0x44f8, wh);
    img.wr( 0x44fc, 0x0000_0010);
    img.or( 0x4410, 1);
    img.or( 0x4410, 4);
    v = img.rd( 0x4414);
    img.wr( 0x4414, (v & !3) | 0x1000);
}

fn open_stream_scenario(scenario: u32, w: u32, h: u32, smooth_flag: bool) -> bool {
    close_stream();

    let stride = (((w * 10 + 7) / 8) + 3) & !3;
    let frame_bytes = stride * h;

    let isp_fd = open(b"/dev/camera-isp\0", O_RDWR);
    if isp_fd < 0 {
        ui_log(b"cam_ui: open camera-isp failed\n");
        return false;
    }
    STATE.borrow_mut().isp_fd = isp_fd;
    let _ = ioctl_noarg(isp_fd, ISP_RESET_CAM_P1);
    let _ = ioctl_noarg(isp_fd, ISP_RESET_BUF);

    let img = MmioRegion::map(isp_fd, 0x15000, IMGSYS_LEN);
    let seninf = MmioRegion::map(isp_fd, 0x15008, SENINF_LEN);
    let analog = MmioRegion::map(isp_fd, 0x11c10, ANALOG_LEN);
    let gpiom = MmioRegion::map(isp_fd, 0x10005, GPIO_LEN);
    {
        let mut s = STATE.borrow_mut();
        s.img = img;
        s.seninf = seninf;
        s.analog = analog;
        s.gpiom = gpiom;
    }
    if !img.is_valid() || !seninf.is_valid() || !analog.is_valid() || !gpiom.is_valid() {
        ui_log(b"cam_ui: mmap failed\n");
        close_stream();
        return false;
    }

    cam_m4u_enable_imgo();

    let ion_fd = open(b"/dev/ion\0", O_RDWR);
    if ion_fd < 0 {
        ui_log(b"cam_ui: open ion failed\n");
        close_stream();
        return false;
    }
    STATE.borrow_mut().ion_fd = ion_fd;
    let mut alloc = IonAllocData {
        len: CAM_ION_TOTAL as u32,
        align: 4096,
        heap_id_mask: ION_HEAP_CAMERA_MASK,
        flags: ION_FLAG_CACHED | ION_FLAG_CACHED_NEEDS_SYNC,
        handle: -1,
    };
    if ioctl_ref(ion_fd, ION_IOC_ALLOC, &mut alloc) < 0 {
        ui_log(b"cam_ui: ion alloc failed\n");
        close_stream();
        return false;
    }
    STATE.borrow_mut().ion_handle = alloc.handle;

    let mut fddata = IonFdData {
        handle: alloc.handle,
        fd: -1,
    };
    let mut rc = ioctl_ref(ion_fd, ION_IOC_MAP, &mut fddata);
    if rc < 0 {
        fddata.handle = alloc.handle;
        fddata.fd = -1;
        rc = ioctl_ref(ion_fd, ION_IOC_SHARE, &mut fddata);
    }
    if rc < 0 {
        ui_log(b"cam_ui: ion map failed\n");
        close_stream();
        return false;
    }
    STATE.borrow_mut().ion_buf_fd = fddata.fd as isize;

    let cpu = unsafe { sys6(SYS_MMAP2, 0, CAM_ION_TOTAL, 3, 1, fddata.fd as usize, 0) };
    if cam_bad(cpu) {
        ui_log(b"cam_ui: ion mmap failed\n");
        close_stream();
        return false;
    }
    STATE.borrow_mut().ion_cpu = cpu;

    let mut mm = IonMmData {
        mm_cmd: ION_MM_CONFIG_BUFFER,
        pad0: 0,
        handle: alloc.handle,
        module_id: M4U_PORT_CAM_IMGO as i32,
        security: 0,
        coherent: 0,
        reserve_iova_start: 0,
        reserve_iova_end: 0,
        tail0: 0,
        tail1: 0,
        tail2: 0,
        tail3: 0,
    };
    let mut custom = IonCustomData {
        cmd: ION_CMD_MULTIMEDIA,
        arg: &mut mm as *mut _ as u32,
    };
    if ioctl_ref(ion_fd, ION_IOC_CUSTOM, &mut custom) < 0 {
        ui_log(b"cam_ui: ion config failed\n");
        close_stream();
        return false;
    }

    let mut sysd = IonSysData {
        sys_cmd: ION_SYS_GET_PHYS,
        pad0: 0,
        handle: alloc.handle,
        phy_addr: 0,
        len: CAM_ION_TOTAL as u32,
        tail: [0; 76],
    };
    let mut custom2 = IonCustomData {
        cmd: ION_CMD_SYSTEM,
        arg: &mut sysd as *mut _ as u32,
    };
    if ioctl_ref(ion_fd, ION_IOC_CUSTOM, &mut custom2) < 0 {
        ui_log(b"cam_ui: ion phys failed\n");
        close_stream();
        return false;
    }
    let ion_mva = sysd.phy_addr;
    STATE.borrow_mut().ion_mva = ion_mva;

    let kd_fd = open(b"/dev/kd_camera_hw\0", O_RDWR);
    if kd_fd < 0 {
        ui_log(b"cam_ui: open kd_camera_hw failed\n");
        close_stream();
        return false;
    }
    STATE.borrow_mut().kd_fd = kd_fd;
    if cam_mclk(kd_fd, 1) < 0 {
        ui_log(b"cam_ui: mclk on failed\n");
        close_stream();
        return false;
    }
    STATE.borrow_mut().mclk_on = true;

    let m0 = gpiom.rd(0x3f0);
    if ((m0 >> 24) & 0xf) != 1 {
        gpiom.wr(0x3f0, (m0 & !0x0f00_0000) | 0x0100_0000);
    }

    let mut drv = 0u32;
    if cam_feature_word(kd_fd, CAM_SET_DRIVER, &mut drv) < 0 || drv >= 0x8000_0000 {
        ui_log(b"cam_ui: set_driver failed\n");
        close_stream();
        return false;
    }
    if cam_feature_word(kd_fd, CAM_OPEN, &mut drv) < 0 {
        ui_log(b"cam_ui: open_sensor failed\n");
        close_stream();
        return false;
    }

    let img_p = img;
    let seninf_p = seninf;
    let analog_p = analog;
    {
        cam_program_frontend(seninf_p, analog_p, img_p, w, h);

        // IMGO DMA (Candidate B dense 10-bit packing).
        img_p.wr( 0x7300, ion_mva);
        img_p.wr( 0x7304, 0);
        img_p.wr( 0x7308, stride - 1);
        img_p.wr( 0x730c, h - 1);
        img_p.wr( 0x7310, 0x0001_0000 | stride);
        img_p.wr( 0x7314, 0x8180_8000);
        img_p.wr( 0x7318, 0x0055_5500);

        // Verified v465/v467 IMGO-only ISP_TOP configuration (P1_D/P2 zeroed).
        img_p.wr( 0x4010, 0x0000_0000);
        img_p.wr( 0x4014, 0x0000_0000);
        img_p.wr( 0x4018, 0x0000_0000);
        img_p.wr( 0x401c, 0x0000_0000);
        img_p.wr( 0x4058, 0x0001_0000);
        img_p.wr( 0x4028, 0x0101_1013);
        img_p.wr( 0x402c, 0x0000_0000);
        img_p.wr( 0x4034, 0x0000_0040);
        img_p.wr( 0x4020, 0x1428_0400);
        img_p.wr( 0x4004, 0x0200_1001);
        img_p.wr( 0x4008, 0x0000_0001);
        img_p.wr( 0x4104, 0x0000_0040);
        img_p.wr( 0x4108, 0x0000_0040);
        img_p.wr( 0x410c, 0x0000_0001);
        img_p.wr( 0x4024, 0x0000_0006);
        img_p.wr( 0x4030, 0x0000_0000);
        img_p.wr( 0x403c, 0x0000_084c);
        img_p.wr( 0x4040, 0x0000_4020);
        img_p.wr( 0x4048, 0x0001_1481);
        img_p.wr( 0x4170, 0x0000_000f);
    }

    let mut rt = IspRtBufInfo {
        mem_id: alloc.handle as u32,
        size: frame_bytes,
        base_v_addr_lo: cpu as u32,
        base_v_addr_hi: 0,
        base_p_addr: ion_mva,
        time_stamp_s: 0,
        time_stamp_us: 0,
        b_filled: 0,
        b_process_raw: 0,
        image: [0; 13],
        rrz_info: [0; 6],
        dmao_crop: [0; 4],
        b_dequeued: 0,
        buf_idx: 0,
    };
    let mut bc = IspBufferCtrl {
        ctrl: 0,
        buf_id: ISP_BUF_IMGO,
        data_ptr: &mut rt as *mut _,
        ex_data_ptr: core::ptr::null_mut(),
        p_extend: core::ptr::null_mut(),
    };
    if ioctl_ref(isp_fd, ISP_BUFFER_CTRL, &mut bc) < 0 {
        ui_log(b"cam_ui: enqueue failed\n");
        close_stream();
        return false;
    }

    let mut active = [0u8; ISP_RT_DMA_MAX];
    active[ISP_RT_DMA_IMGO] = 1;
    let mut bd = IspBufferCtrl {
        ctrl: ISP_RT_BUF_CTRL_DMA_EN,
        buf_id: ISP_BUF_IMGO,
        data_ptr: core::ptr::null_mut(),
        ex_data_ptr: core::ptr::null_mut(),
        p_extend: active.as_mut_ptr(),
    };
    if ioctl_ref(isp_fd, ISP_BUFFER_CTRL, &mut bd) < 0 {
        ui_log(b"cam_ui: dma_en failed\n");
        close_stream();
        return false;
    }

    img_p.or(0x4414, 1);
    let mut ctrl = CamControl {
        invoke: 0,
        scenario,
        window: core::ptr::null_mut(),
        config: core::ptr::null_mut(),
    };
    if ioctl_ref(kd_fd, CAM_CONTROL, &mut ctrl) < 0 {
        ui_log(b"cam_ui: control failed\n");
        close_stream();
        return false;
    }

    let hw_gain = 128u32;
    let hw_shutter = if smooth_flag { 736u32 } else { 1224u32 };
    {
        let mut s = STATE.borrow_mut();
        s.active = true;
        s.smooth = smooth_flag;
        s.w = w;
        s.h = h;
        s.stride = stride;
        s.frames = 0;
        s.gain_q10 = 273;
        s.wb_r_q8 = 320;
        s.wb_b_q8 = 320;
        s.hw_gain = hw_gain;
        s.hw_shutter = hw_shutter;
        s.test_pattern = false;
        s.write_idx = 0;
        s.fps_t0 = now_ms();
        s.fps_frames = 0;
        s.t_wait_ms = 0;
        s.t_proc_ms = 0;
        s.t_draw_ms = 0;
        s.t_flip_ms = 0;
    }
    {
        let mut lut = SX_LUT.borrow_mut();
        let mut dy = 0usize;
        while dy < 320 {
            let sx = (((dy * w as usize) / 320) & !3).min(w as usize - 4);
            lut[dy] = ((sx >> 2) * 5) as u16;
            dy += 1;
        }
    }
    cam_set_gain(kd_fd, hw_gain);
    let inv_rc = ion_invalidate(cpu as usize, CAM_ION_TOTAL as u32);
    let r3c00 = cam_get_reg(kd_fd, 0x3c00);
    let r32a9 = cam_get_reg(kd_fd, 0x32a9);
    ui_log(b"cam_ui: open smooth=");
    ui_log_num(if smooth_flag { 1 } else { 0 });
    ui_log(b" ok sh=");
    ui_log_num(hw_shutter as i64);
    ui_log(b" g=");
    ui_log_num(hw_gain as i64);
    ui_log(b" inv=");
    ui_log_num(inv_rc as i64);
    ui_log(b" r3c00=");
    ui_log_num(r3c00 as i64);
    ui_log(b" r32a9=");
    ui_log_num(r32a9 as i64);
    ui_log(b"\n");
    true
}

pub fn open_stream(smooth: bool) -> bool {
    if smooth {
        open_stream_scenario(CAM_SCENARIO_HS_VIDEO, CAM_SMOOTH_W, CAM_SMOOTH_H, true)
    } else {
        open_stream_scenario(
            CAM_SCENARIO_VIDEO,
            CAM_FULL_W as u32,
            CAM_FULL_H as u32,
            false,
        )
    }
}

pub fn is_recording() -> bool {
    crate::video_rec::is_recording()
}

pub fn rec_secs() -> u32 {
    crate::video_rec::rec_secs()
}

pub fn start_recording(orient: u8) -> bool {
    let (active, smooth, w, h) = {
        let s = STATE.borrow();
        (s.active, s.smooth, s.w, s.h)
    };
    if !active {
        return false;
    }
    let fps = if smooth { 30 } else { 22 };
    crate::video_rec::start(w, h, fps, orient)
}

pub fn stop_recording(name_out: &mut [u8]) -> usize {
    crate::video_rec::stop(name_out)
}

pub fn close_stream() {
    if crate::video_rec::is_recording() {
        let mut tmp = [0u8; 32];
        let _ = crate::video_rec::stop(&mut tmp);
    }
    let (was_active, frames, img, kd_fd, mclk_on, ion_cpu, ion_buf_fd, ion_fd, ion_handle, gpiom, analog, seninf, isp_fd) = {
        let mut s = STATE.borrow_mut();
        let snap = (
            s.active,
            s.frames,
            s.img,
            s.kd_fd,
            s.mclk_on,
            s.ion_cpu,
            s.ion_buf_fd,
            s.ion_fd,
            s.ion_handle,
            s.gpiom,
            s.analog,
            s.seninf,
            s.isp_fd,
        );
        s.active = false;
        s.img = MmioRegion::EMPTY;
        s.kd_fd = -1;
        s.mclk_on = false;
        s.ion_cpu = 0;
        s.ion_buf_fd = -1;
        s.ion_fd = -1;
        s.ion_handle = -1;
        s.ion_mva = 0;
        s.gpiom = MmioRegion::EMPTY;
        s.analog = MmioRegion::EMPTY;
        s.seninf = MmioRegion::EMPTY;
        s.isp_fd = -1;
        snap
    };
    if img.is_valid() {
        img.and(0x4414, !1);
    }
    if kd_fd >= 0 {
        let mut w = 0u32;
        let _ = cam_feature_word(kd_fd, CAM_SUSPEND, &mut w);
        let _ = cam_feature_word(kd_fd, CAM_CLOSE, &mut w);
        if mclk_on {
            let _ = cam_mclk(kd_fd, 0);
        }
        close(kd_fd);
    }
    if ion_cpu != 0 && !cam_bad(ion_cpu) {
        let _ = munmap_raw(ion_cpu, CAM_ION_TOTAL);
    }
    if ion_buf_fd >= 0 {
        close(ion_buf_fd);
    }
    if ion_fd >= 0 && ion_handle >= 0 {
        let mut hd = IonHandleData {
            handle: ion_handle,
        };
        let _ = ioctl_ref(ion_fd, ION_IOC_FREE, &mut hd);
    }
    if ion_fd >= 0 {
        close(ion_fd);
    }
    let (mut gpiom, mut analog, mut seninf, mut img) = (gpiom, analog, seninf, img);
    gpiom.unmap();
    analog.unmap();
    seninf.unmap();
    img.unmap();
    if isp_fd >= 0 {
        close(isp_fd);
    }
    if was_active {
        ui_log(b"cam_ui: closed frames=");
        ui_log_num(frames as i64);
        ui_log(b"\n");
    }
}

#[inline(always)]
fn hot_avg(a: u32, b: u32) -> u32 {
    if a > b + 48 {
        b
    } else if b > a + 48 {
        a
    } else {
        (a + b) >> 1
    }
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

pub fn record_draw_flip(draw_ms: i64, flip_ms: i64) {
    let mut s = STATE.borrow_mut();
    s.t_draw_ms += draw_ms;
    s.t_flip_ms += flip_ms;
}

fn wait_pass1(timeout_ms: u32, clear: u32) -> bool {
    let isp_fd = STATE.borrow().isp_fd;
    if isp_fd < 0 {
        return false;
    }
    let mut irq = IspWaitIrq {
        clear,
        typ: 0,
        status: 0x400,
        user_number: 1,
        timeout: timeout_ms,
        user_name: 0,
        irq_tstamp: 0,
        b_dump_reg: 0,
        ui_type: 0,
        ui_status: 0,
        ui_user_key: 0,
        time_info: [0; 7],
        eis_sec: 0,
        eis_usec: 0,
        spec_user: 0,
    };
    ioctl_ref(isp_fd, ISP_WAIT_IRQ, &mut irq) == 0
}

pub fn poll_frame(timeout_ms: u32) -> bool {
    {
        let s = STATE.borrow();
        if !s.active || s.ion_cpu == 0 {
            return false;
        }
    }
    let t0 = now_ms();
    // ISP_IRQ_CLEAR_NONE (0): return immediately if a frame completed
    // during LCD draw/flip instead of discarding it and waiting a full
    // extra period.
    if !wait_pass1(timeout_ms, 0) {
        return false;
    }
    let t1 = now_ms();
    // Double-buffer ping-pong: aim IMGO at the opposite slot before CPU
    // reads the completed slot, eliminating live DMA tearing.
    let (done_idx, mva0, img, ion_cpu, h, stride, gain, test_pat, wb_r_q8, wb_b_q8) = {
        let mut s = STATE.borrow_mut();
        let di = s.write_idx;
        s.write_idx = 1 - di;
        (
            di,
            s.ion_mva,
            s.img,
            s.ion_cpu,
            s.h as usize,
            s.stride as usize,
            s.gain_q10,
            s.test_pattern,
            s.wb_r_q8,
            s.wb_b_q8,
        )
    };
    let next_idx = 1 - done_idx;
    let next_mva = if next_idx == 0 {
        mva0
    } else {
        mva0 + CAM_ALLOC_BYTES as u32
    };
    let inner_before = img.rd(0xf300);
    img.wr(0x7300, next_mva);
    let base_addr = (ion_cpu as usize) + done_idx * CAM_ALLOC_BYTES;
    let frame_len = stride * h;
    let _ = ion_invalidate(base_addr, frame_len as u32);
    let frame = unsafe { core::slice::from_raw_parts(base_addr as *const u8, frame_len) };

    let r_gain = if test_pat {
        gain
    } else {
        (gain * wb_r_q8) >> 8
    };
    let b_gain = if test_pat {
        gain
    } else {
        (gain * wb_b_q8) >> 8
    };
    let mut raw_min = 1023u32;
    let mut raw_max = 0u32;
    let mut raw_sum = 0u64;
    let mut sub_sum = 0u64;
    let mut r_sum = 0u64;
    let mut b_sum = 0u64;
    let mut wb_cnt = 0u64;
    let mut wb_r_sum = 0u64;
    let mut wb_g_sum = 0u64;
    let mut wb_b_sum = 0u64;

    // 90-degree clockwise mount rotation into 240x320 RGB with 4x4 Bayer
    // spatial averaging directly from cached ION memory (zero extra copy).
    {
        let mut dst = PREVIEW.borrow_mut();
        let lut = SX_LUT.borrow();
        let mut dx_blk = 0usize;
        while dx_blk < 240 {
            let mut rp0 = [0usize; 4];
            let mut bp0 = [0usize; 4];
            let mut rp1 = [0usize; 4];
            let mut bp1 = [0usize; 4];
            let mut c = 0usize;
            while c < 4 {
                let dx = dx_blk + c;
                let sy = (((239 - dx) * h) / 240) & !1;
                let sy2 = (sy + 1).min(h - 1);
                let sy3 = (sy + 2).min(h - 2);
                let sy4 = (sy + 3).min(h - 1);
                rp0[c] = sy * stride;
                bp0[c] = sy2 * stride;
                rp1[c] = sy3 * stride;
                bp1[c] = sy4 * stride;
                c += 1;
            }
            let mut dy = 0usize;
            while dy < 320 {
                let bo = lut[dy] as usize;
                let out_off = dy * 240 + dx_blk;
                let mut k = 0usize;
                while k < 4 {
                    let (r0, gr0, r1, gr1) = unpack_b_4(&frame[rp0[k]..], bo);
                    let (gb0, b0, gb1, b1) = unpack_b_4(&frame[bp0[k]..], bo);
                    let (r2, gr2, r3, gr3) = unpack_b_4(&frame[rp1[k]..], bo);
                    let (gb2, b2, gb3, b3) = unpack_b_4(&frame[bp1[k]..], bo);
                    let r_raw = (hot_avg(r0, r1) + hot_avg(r2, r3)) >> 1;
                    let g_raw = (hot_avg((gr0 + gb0) >> 1, (gr1 + gb1) >> 1)
                        + hot_avg((gr2 + gb2) >> 1, (gr3 + gb3) >> 1))
                        >> 1;
                    let b_raw = (hot_avg(b0, b1) + hot_avg(b2, b3)) >> 1;
                    if g_raw < raw_min {
                        raw_min = g_raw;
                    }
                    if g_raw > raw_max {
                        raw_max = g_raw;
                    }
                    raw_sum += g_raw as u64;
                    let r_s = r_raw.saturating_sub(64);
                    let g_s = g_raw.saturating_sub(64);
                    let b_s = b_raw.saturating_sub(64);
                    r_sum += r_s as u64;
                    sub_sum += g_s as u64;
                    b_sum += b_s as u64;
                    if g_raw > 80
                        && g_raw < 940
                        && r_raw < 940
                        && b_raw < 940
                        && r_s * 2 >= g_s
                        && r_s <= g_s * 2
                        && b_s * 2 >= g_s
                        && b_s <= g_s * 2
                    {
                        wb_cnt += 1;
                        wb_r_sum += r_s as u64;
                        wb_g_sum += g_s as u64;
                        wb_b_sum += b_s as u64;
                    }
                    let r_lin = (r_s * r_gain) >> 10;
                    let g_lin = (g_s * gain) >> 10;
                    let b_lin = (b_s * b_gain) >> 10;
                    let (r, g, b) = ccm_linear_to_srgb(r_lin, g_lin, b_lin, test_pat);
                    dst[out_off + k] = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                    k += 1;
                }
                dy += 1;
            }
            dx_blk += 4;
        }
    }
    let t2 = now_ms();
    let raw_avg = (raw_sum / (240 * 320)) as u32;
    let avg_sub = (sub_sum / (240 * 320)) as u32;
    let r_avg = (r_sum / (240 * 320)) as u32;
    let b_avg = (b_sum / (240 * 320)) as u32;
    let (ae_kd, ae_gain, ae_shutter, cur_gain, cur_wb_r, cur_wb_b, f, log_snap) = {
        let mut s = STATE.borrow_mut();
        s.t_wait_ms += t1 - t0;
        s.t_proc_ms += t2 - t1;
        // Neutral-weighted gray-world AWB soft-anchored (75/25) to daylight prior (320).
        if !s.test_pattern {
            if wb_cnt >= 512 {
                let meas_r = ((wb_g_sum * 256) / wb_r_sum.max(1)).clamp(210, 560) as u32;
                let meas_b = ((wb_g_sum * 256) / wb_b_sum.max(1)).clamp(210, 560) as u32;
                let tr = (meas_r * 3 + 320) >> 2;
                let tb = (meas_b * 3 + 320) >> 2;
                s.wb_r_q8 = (s.wb_r_q8 * 3 + tr) >> 2;
                s.wb_b_q8 = (s.wb_b_q8 * 3 + tb) >> 2;
            } else if avg_sub >= 12 {
                let meas_r = ((avg_sub * 256) / r_avg.max(1)).clamp(210, 560);
                let meas_b = ((avg_sub * 256) / b_avg.max(1)).clamp(210, 560);
                let tr = (meas_r * 3 + 320) >> 2;
                let tb = (meas_b * 3 + 320) >> 2;
                s.wb_r_q8 = (s.wb_r_q8 * 3 + tr) >> 2;
                s.wb_b_q8 = (s.wb_b_q8 * 3 + tb) >> 2;
            }
        }

        // Average-based digital boost capped at 1024 (~3.75x) to limit noise amplification.
        if s.test_pattern {
            s.gain_q10 = 273;
        } else {
            let target = if avg_sub >= 160 {
                273u32
            } else {
                let eff = avg_sub.max(4);
                ((72u32 * 1024) / eff).clamp(273, 1024)
            };
            s.gain_q10 = (s.gain_q10 * 3 + target) >> 2;
        }

        // Noise-minimizing staged hardware AE every 4 frames: favor shutter
        // integration over maxing analog gain indoors.
        let mut set_g: Option<u32> = None;
        let mut set_s: Option<u32> = None;
        if !s.test_pattern && (s.frames % 4) == 3 && s.kd_fd >= 0 {
            if avg_sub < 160 {
                if s.hw_gain < 192 {
                    let ng = ((s.hw_gain * 5) / 4).max(s.hw_gain + 12).min(192);
                    s.hw_gain = ng;
                    set_g = Some(ng);
                } else if !s.smooth && s.hw_shutter < 2448 {
                    let ns = ((s.hw_shutter * 5) / 4).min(2448);
                    s.hw_shutter = ns;
                    set_s = Some(ns);
                } else if s.hw_gain < 384 {
                    let ng = ((s.hw_gain * 5) / 4).max(s.hw_gain + 16).min(384);
                    s.hw_gain = ng;
                    set_g = Some(ng);
                } else if !s.smooth && s.hw_shutter < 3672 {
                    let ns = ((s.hw_shutter * 5) / 4).min(3672);
                    s.hw_shutter = ns;
                    set_s = Some(ns);
                } else if s.hw_gain < 512 {
                    let ng = ((s.hw_gain * 5) / 4).max(s.hw_gain + 16).min(512);
                    s.hw_gain = ng;
                    set_g = Some(ng);
                }
            } else if avg_sub > 320 {
                if s.hw_gain > 384 {
                    let ng = ((s.hw_gain * 4) / 5)
                        .min(s.hw_gain.saturating_sub(8))
                        .max(384);
                    s.hw_gain = ng;
                    set_g = Some(ng);
                } else if !s.smooth && s.hw_shutter > 2448 {
                    let ns = ((s.hw_shutter * 4) / 5).max(2448);
                    s.hw_shutter = ns;
                    set_s = Some(ns);
                } else if s.hw_gain > 192 {
                    let ng = ((s.hw_gain * 4) / 5)
                        .min(s.hw_gain.saturating_sub(8))
                        .max(192);
                    s.hw_gain = ng;
                    set_g = Some(ng);
                } else if !s.smooth && s.hw_shutter > 1224 {
                    let ns = ((s.hw_shutter * 4) / 5).max(1224);
                    s.hw_shutter = ns;
                    set_s = Some(ns);
                } else if s.hw_gain > 64 {
                    let ng = ((s.hw_gain * 4) / 5)
                        .min(s.hw_gain.saturating_sub(8))
                        .max(64);
                    s.hw_gain = ng;
                    set_g = Some(ng);
                } else if s.hw_shutter > 16 {
                    let ns = ((s.hw_shutter * 4) / 5).max(16);
                    s.hw_shutter = ns;
                    set_s = Some(ns);
                }
            }
        }

        s.frames = s.frames.wrapping_add(1);
        s.fps_frames = s.fps_frames.wrapping_add(1);
        let cur_f = s.frames;
        let wb_r = if s.test_pattern { 256 } else { s.wb_r_q8 };
        let wb_b = if s.test_pattern { 256 } else { s.wb_b_q8 };
        let snap = if cur_f == 1 || cur_f == 10 || cur_f == 25 || (cur_f % 60) == 0 {
            let now = now_ms();
            let dt = (now - s.fps_t0).max(1);
            let nf = s.fps_frames.max(1) as i64;
            let fps_x10 = (nf * 10_000) / dt;
            let tw = s.t_wait_ms / nf;
            let tp = s.t_proc_ms / nf;
            let td = s.t_draw_ms / nf;
            let tf = s.t_flip_ms / nf;
            if (cur_f % 60) == 0 {
                s.fps_t0 = now;
                s.fps_frames = 0;
                s.t_wait_ms = 0;
                s.t_proc_ms = 0;
                s.t_draw_ms = 0;
                s.t_flip_ms = 0;
            }
            Some((fps_x10, tw, tp, td, tf, s.hw_gain, s.hw_shutter, s.gain_q10, s.wb_r_q8, s.wb_b_q8))
        } else {
            None
        };
        (s.kd_fd, set_g, set_s, s.gain_q10, wb_r, wb_b, cur_f, snap)
    };
    if let Some(ng) = ae_gain {
        cam_set_gain(ae_kd, ng);
    }
    if let Some(ns) = ae_shutter {
        cam_set_shutter(ae_kd, ns);
    }
    if crate::video_rec::is_recording() {
        let prev = PREVIEW.borrow();
        crate::video_rec::push_frame(
            frame,
            stride,
            cur_gain,
            cur_wb_r,
            cur_wb_b,
            &SRGB_LUT,
            &prev,
        );
    }
    if let Some((fps_x10, tw, tp, td, tf, hw_g, hw_sh, sw_g, wr, wb)) = log_snap {
        let inner_slot: i64 = if inner_before == mva0 {
            0
        } else if inner_before == mva0 + CAM_ALLOC_BYTES as u32 {
            1
        } else {
            9
        };
        ui_log(b"cam_ui: f=");
        ui_log_num(f as i64);
        ui_log(b" fps10=");
        ui_log_num(fps_x10);
        ui_log(b" ib=");
        ui_log_num(inner_slot);
        ui_log(b" tw=");
        ui_log_num(tw);
        ui_log(b" tp=");
        ui_log_num(tp);
        ui_log(b" td=");
        ui_log_num(td);
        ui_log(b" tf=");
        ui_log_num(tf);
        ui_log(b" min=");
        ui_log_num(raw_min as i64);
        ui_log(b" avg=");
        ui_log_num(raw_avg as i64);
        ui_log(b" max=");
        ui_log_num(raw_max as i64);
        ui_log(b" hwg=");
        ui_log_num(hw_g as i64);
        ui_log(b" sh=");
        ui_log_num(hw_sh as i64);
        ui_log(b" swg=");
        ui_log_num(sw_g as i64);
        ui_log(b" wbr=");
        ui_log_num(wr as i64);
        ui_log(b" wbb=");
        ui_log_num(wb as i64);
        ui_log(b"\n");
    }
    true
}

fn cam_crc(mut c: u32, data: &[u8]) -> u32 {
    for &b in data {
        c ^= b as u32;
        let mut i = 0;
        while i < 8 {
            if c & 1 != 0 {
                c = (c >> 1) ^ 0xedb8_8320;
            } else {
                c >>= 1;
            }
            i += 1;
        }
    }
    c
}

fn cam_adler(s1: &mut u32, s2: &mut u32, data: &[u8]) {
    let mut a = *s1;
    let mut b = *s2;
    let mut n = 0u32;
    for &x in data {
        a += x as u32;
        b += a;
        n += 1;
        if n == 4096 {
            a %= 65521;
            b %= 65521;
            n = 0;
        }
    }
    *s1 = a % 65521;
    *s2 = b % 65521;
}

fn cam_put_be32(fd: isize, v: u32) {
    let b = [
        (v >> 24) as u8,
        (v >> 16) as u8,
        (v >> 8) as u8,
        v as u8,
    ];
    let _ = write_fd(fd, &b);
}

fn unpack_row_b(frame: &[u8], y: usize, out: &mut [u16; CAM_FULL_W]) {
    let src = &frame[y * CAM_FULL_STRIDE..];
    let mut x = 0usize;
    while x < CAM_FULL_W {
        let g = (x / 4) * 5;
        let w = (src[g] as u64)
            | ((src[g + 1] as u64) << 8)
            | ((src[g + 2] as u64) << 16)
            | ((src[g + 3] as u64) << 24)
            | ((src[g + 4] as u64) << 32);
        out[x] = (w & 0x3ff) as u16;
        out[x + 1] = ((w >> 10) & 0x3ff) as u16;
        out[x + 2] = ((w >> 20) & 0x3ff) as u16;
        out[x + 3] = ((w >> 30) & 0x3ff) as u16;
        x += 4;
    }
}

fn unpack_col_b(frame: &[u8], sx: usize, out: &mut [u16]) {
    let g_off = (sx >> 2) * 5;
    let shift = ((sx & 3) * 10) as u32;
    let mut sy = 0usize;
    while sy < CAM_FULL_H {
        let g = sy * CAM_FULL_STRIDE + g_off;
        let w = (frame[g] as u64)
            | ((frame[g + 1] as u64) << 8)
            | ((frame[g + 2] as u64) << 16)
            | ((frame[g + 3] as u64) << 24)
            | ((frame[g + 4] as u64) << 32);
        out[sy] = ((w >> shift) & 0x3ff) as u16;
        sy += 1;
    }
}

#[inline(always)]
pub(crate) fn ccm_linear_to_srgb(r_lin: u32, g_lin: u32, b_lin: u32, test_pat: bool) -> (u8, u8, u8) {
    let rl = r_lin.min(511) as i32;
    let gl = g_lin.min(511) as i32;
    let bl = b_lin.min(511) as i32;
    if test_pat {
        return (
            SRGB_LUT[rl.min(255) as usize],
            SRGB_LUT[gl.min(255) as usize],
            SRGB_LUT[bl.min(255) as usize],
        );
    }
    // Calibrated D65 forwardMatrix1 CCM with 1.08x luminance-preserving vividness
    // (Q9 / 512, exact row sums = 512 so neutral grays stay exact).
    let mut rc = (1389 * rl - 816 * gl - 61 * bl + 256) >> 9;
    let mut gc = (-172 * rl + 652 * gl + 32 * bl + 256) >> 9;
    let mut bc = (60 * rl - 773 * gl + 1225 * bl + 256) >> 9;
    rc = rc.clamp(0, 255);
    gc = gc.clamp(0, 255);
    bc = bc.clamp(0, 255);
    // Gentle chroma roll-off only in true black-floor read noise (linear luma < 8).
    let luma = (rl + (gl << 1) + bl) >> 2;
    if luma < 8 {
        let inv = 8 - luma;
        rc = (luma * inv + rc * luma) >> 3;
        gc = (luma * inv + gc * luma) >> 3;
        bc = (luma * inv + bc * luma) >> 3;
    }
    (
        SRGB_LUT[rc.clamp(0, 255) as usize],
        SRGB_LUT[gc.clamp(0, 255) as usize],
        SRGB_LUT[bc.clamp(0, 255) as usize],
    )
}

fn demosaic_png_row(
    frame: &[u8],
    oy: usize,
    rows: &mut [[u16; CAM_FULL_W]; 3],
    dst_rgb: &mut [u8; CAM_FULL_W * 3],
    png_gain: u32,
    orient: u8,
) {
    let (test_pat, wb_r_q8, wb_b_q8) = {
        let s = STATE.borrow();
        (s.test_pattern, s.wb_r_q8, s.wb_b_q8)
    };
    let (r_pg, b_pg) = if test_pat {
        (png_gain, png_gain)
    } else {
        (
            (png_gain * wb_r_q8) >> 8,
            (png_gain * wb_b_q8) >> 8,
        )
    };
    let o = orient & 3;
    if o == 1 || o == 3 {
        // Landscape: 1600x1200, stream raw rows directly.
        let y = if o == 1 { oy } else { CAM_FULL_H - 1 - oy };
        let yp = if y == 0 { 0 } else { y - 1 };
        let yn = if y + 1 >= CAM_FULL_H {
            CAM_FULL_H - 1
        } else {
            y + 1
        };
        let [c0, c1, c2] = rows;
        unpack_row_b(frame, yp, c0);
        unpack_row_b(frame, y, c1);
        unpack_row_b(frame, yn, c2);
        let mut xd = 2usize;
        while xd < CAM_FULL_W - 2 {
            let a = c1[xd - 2] as i32;
            let b = c1[xd + 2] as i32;
            let v = c1[xd] as i32;
            let avg = (a + b) >> 1;
            if (a - b).abs() < 64 && (v - avg).abs() > 96 {
                c1[xd] = avg as u16;
            }
            xd += 1;
        }
        let even_y = (y & 1) == 0;
        let mut x = 0usize;
        while x < CAM_FULL_W {
            let xl = if x == 0 { 0 } else { x - 1 };
            let xr = if x + 1 >= CAM_FULL_W {
                CAM_FULL_W - 1
            } else {
                x + 1
            };
            let even_x = (x & 1) == 0;
            let (rr, gg, bb) = if even_y && even_x {
                (
                    c1[x] as u32,
                    (c1[xl] as u32 + c1[xr] as u32 + c0[x] as u32 + c2[x] as u32) / 4,
                    (c0[xl] as u32 + c0[xr] as u32 + c2[xl] as u32 + c2[xr] as u32) / 4,
                )
            } else if even_y && !even_x {
                (
                    (c1[xl] as u32 + c1[xr] as u32) / 2,
                    c1[x] as u32,
                    (c0[x] as u32 + c2[x] as u32) / 2,
                )
            } else if !even_y && even_x {
                (
                    (c0[x] as u32 + c2[x] as u32) / 2,
                    c1[x] as u32,
                    (c1[xl] as u32 + c1[xr] as u32) / 2,
                )
            } else {
                (
                    (c0[xl] as u32 + c0[xr] as u32 + c2[xl] as u32 + c2[xr] as u32) / 4,
                    (c1[xl] as u32 + c1[xr] as u32 + c0[x] as u32 + c2[x] as u32) / 4,
                    c1[x] as u32,
                )
            };
            let ox = if o == 1 { x } else { CAM_FULL_W - 1 - x };
            let p = ox * 3;
            let r_lin = (rr.saturating_sub(64) * r_pg) >> 10;
            let g_lin = (gg.saturating_sub(64) * png_gain) >> 10;
            let b_lin = (bb.saturating_sub(64) * b_pg) >> 10;
            let (rc, gc, bc) = ccm_linear_to_srgb(r_lin, g_lin, b_lin, test_pat);
            dst_rgb[p] = rc;
            dst_rgb[p + 1] = gc;
            dst_rgb[p + 2] = bc;
            x += 1;
        }
    } else {
        // Portrait: 1200x1600, slide 3 raw columns (sx-1, sx, sx+1) in PNG_ROWS.
        let sx = if o == 0 { oy } else { CAM_FULL_W - 1 - oy };
        let sxp = if sx == 0 { 0 } else { sx - 1 };
        let sxn = if sx + 1 >= CAM_FULL_W {
            CAM_FULL_W - 1
        } else {
            sx + 1
        };
        let [c0, c1, c2] = rows;
        unpack_col_b(frame, sxp, c0);
        unpack_col_b(frame, sx, c1);
        unpack_col_b(frame, sxn, c2);
        let mut yd = 2usize;
        while yd < CAM_FULL_H - 2 {
            let a = c1[yd - 2] as i32;
            let b = c1[yd + 2] as i32;
            let v = c1[yd] as i32;
            let avg = (a + b) >> 1;
            if (a - b).abs() < 64 && (v - avg).abs() > 96 {
                c1[yd] = avg as u16;
            }
            yd += 1;
        }
        let even_x = (sx & 1) == 0;
        let mut sy = 0usize;
        while sy < CAM_FULL_H {
            let yu = if sy == 0 { 0 } else { sy - 1 };
            let yd2 = if sy + 1 >= CAM_FULL_H {
                CAM_FULL_H - 1
            } else {
                sy + 1
            };
            let even_y = (sy & 1) == 0;
            let (rr, gg, bb) = if even_y && even_x {
                (
                    c1[sy] as u32,
                    (c0[sy] as u32 + c2[sy] as u32 + c1[yu] as u32 + c1[yd2] as u32) / 4,
                    (c0[yu] as u32 + c2[yu] as u32 + c0[yd2] as u32 + c2[yd2] as u32) / 4,
                )
            } else if even_y && !even_x {
                (
                    (c0[sy] as u32 + c2[sy] as u32) / 2,
                    c1[sy] as u32,
                    (c1[yu] as u32 + c1[yd2] as u32) / 2,
                )
            } else if !even_y && even_x {
                (
                    (c1[yu] as u32 + c1[yd2] as u32) / 2,
                    c1[sy] as u32,
                    (c0[sy] as u32 + c2[sy] as u32) / 2,
                )
            } else {
                (
                    (c0[yu] as u32 + c2[yu] as u32 + c0[yd2] as u32 + c2[yd2] as u32) / 4,
                    (c0[sy] as u32 + c2[sy] as u32 + c1[yu] as u32 + c1[yd2] as u32) / 4,
                    c1[sy] as u32,
                )
            };
            let ox = if o == 0 { CAM_FULL_H - 1 - sy } else { sy };
            let p = ox * 3;
            let r_lin = (rr.saturating_sub(64) * r_pg) >> 10;
            let g_lin = (gg.saturating_sub(64) * png_gain) >> 10;
            let b_lin = (bb.saturating_sub(64) * b_pg) >> 10;
            let (rc, gc, bc) = ccm_linear_to_srgb(r_lin, g_lin, b_lin, test_pat);
            dst_rgb[p] = rc;
            dst_rgb[p + 1] = gc;
            dst_rgb[p + 2] = bc;
            sy += 1;
        }
    }
}

fn denoise_and_filter_png_row(
    raw_ring: &[[u8; CAM_FULL_W * 3]; 3],
    i_up: usize,
    i_cur: usize,
    i_dn: usize,
    prev_rgb: &mut [u8; CAM_FULL_W * 3],
    out_row: &mut [u8; FILTERED_ROW],
    png_gain: u32,
    out_w: usize,
) {
    // Centered 5x3 luma-guided chroma denoiser + crisp 3x3 4-neighbor luma filter.
    let mut den = PNG_DENOISE_RGB.borrow_mut();
    let row_up = &raw_ring[i_up];
    let row_cur = &raw_ring[i_cur];
    let row_dn = &raw_ring[i_dn];
    let gain_boost = if png_gain > 640 {
        8i32
    } else if png_gain > 384 {
        4i32
    } else {
        0i32
    };
    let y_th = 12 + gain_boost;
    let c_th = 26 + gain_boost * 3;
    let rows3 = [row_up, row_cur, row_dn];
    let mut xd = 0usize;
    while xd < out_w {
        let base = xd * 3;
        let cr = row_cur[base] as i32;
        let cg = row_cur[base + 1] as i32;
        let cb = row_cur[base + 2] as i32;
        let yc = (cr + (cg << 1) + cb) >> 2;

        // Crisp luma: 4-neighbor edge-preserving average (center weight 4).
        let mut y_sum = yc * 4;
        let mut y_w = 4i32;
        if xd > 0 {
            let b = base - 3;
            let ny = (row_cur[b] as i32 + ((row_cur[b + 1] as i32) << 1) + row_cur[b + 2] as i32) >> 2;
            if (ny - yc).abs() <= y_th {
                y_sum += ny;
                y_w += 1;
            }
        }
        if xd + 1 < out_w {
            let b = base + 3;
            let ny = (row_cur[b] as i32 + ((row_cur[b + 1] as i32) << 1) + row_cur[b + 2] as i32) >> 2;
            if (ny - yc).abs() <= y_th {
                y_sum += ny;
                y_w += 1;
            }
        }
        {
            let ny = (row_up[base] as i32 + ((row_up[base + 1] as i32) << 1) + row_up[base + 2] as i32) >> 2;
            if (ny - yc).abs() <= y_th {
                y_sum += ny;
                y_w += 1;
            }
        }
        {
            let ny = (row_dn[base] as i32 + ((row_dn[base + 1] as i32) << 1) + row_dn[base + 2] as i32) >> 2;
            if (ny - yc).abs() <= y_th {
                y_sum += ny;
                y_w += 1;
            }
        }
        let y_out = y_sum / y_w;

        // 5x3 luma-guided chroma average (center weight 2).
        let mut dr_sum = (cr - yc) * 2;
        let mut dg_sum = (cg - yc) * 2;
        let mut db_sum = (cb - yc) * 2;
        let mut cw = 2i32;
        let x0 = xd.saturating_sub(2);
        let x1 = (xd + 2).min(out_w - 1);
        let mut ri = 0usize;
        while ri < 3 {
            let rp = rows3[ri];
            let mut xk = x0;
            while xk <= x1 {
                if !(ri == 1 && xk == xd) {
                    let b = xk * 3;
                    let nr = rp[b] as i32;
                    let ng = rp[b + 1] as i32;
                    let nb = rp[b + 2] as i32;
                    let ny = (nr + (ng << 1) + nb) >> 2;
                    if (ny - yc).abs() <= c_th {
                        dr_sum += nr - ny;
                        dg_sum += ng - ny;
                        db_sum += nb - ny;
                        cw += 1;
                    }
                }
                xk += 1;
            }
            ri += 1;
        }
        den[base] = (y_out + dr_sum / cw).clamp(0, 255) as u8;
        den[base + 1] = (y_out + dg_sum / cw).clamp(0, 255) as u8;
        den[base + 2] = (y_out + db_sum / cw).clamp(0, 255) as u8;
        xd += 1;
    }

    // Adaptive PNG filter selection (Sub=1, Up=2, Avg=3, Paeth=4) using
    // minimum-sum-of-abs-signed-bytes heuristic.
    let row_bytes = out_w * 3;
    let mut best_filt = 4u8;
    let mut best_score = u32::MAX;
    let mut f = 1u8;
    while f <= 4 {
        let mut score = 0u32;
        let mut i = 0usize;
        while i < row_bytes {
            let cur = den[i];
            let a = if i >= 3 { den[i - 3] } else { 0 };
            let b = prev_rgb[i];
            let c = if i >= 3 { prev_rgb[i - 3] } else { 0 };
            let pred = match f {
                1 => a,
                2 => b,
                3 => ((a as u16 + b as u16) >> 1) as u8,
                _ => {
                    let p = a as i32 + b as i32 - c as i32;
                    let pa = (p - a as i32).abs();
                    let pb = (p - b as i32).abs();
                    let pc = (p - c as i32).abs();
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
            };
            let d = cur.wrapping_sub(pred) as i8;
            score = score.wrapping_add((d as i32).unsigned_abs());
            if score >= best_score {
                break;
            }
            i += 1;
        }
        if score < best_score {
            best_score = score;
            best_filt = f;
        }
        f += 1;
    }

    out_row[0] = best_filt;
    let mut i = 0usize;
    while i < row_bytes {
        let cur = den[i];
        let a = if i >= 3 { den[i - 3] } else { 0 };
        let b = prev_rgb[i];
        let c = if i >= 3 { prev_rgb[i - 3] } else { 0 };
        let pr = match best_filt {
            1 => a,
            2 => b,
            3 => ((a as u16 + b as u16) >> 1) as u8,
            _ => {
                let p = a as i32 + b as i32 - c as i32;
                let pa = (p - a as i32).abs();
                let pb = (p - b as i32).abs();
                let pc = (p - c as i32).abs();
                if pa <= pb && pa <= pc {
                    a
                } else if pb <= pc {
                    b
                } else {
                    c
                }
            }
        };
        out_row[1 + i] = cur.wrapping_sub(pr);
        i += 1;
    }
    prev_rgb[..row_bytes].copy_from_slice(&den[..row_bytes]);
}

fn next_photo_path(path_buf: &mut [u8; 32], name_out: &mut [u8; 32]) -> (usize, usize) {
    let mut idx = 1u32;
    while idx <= 9999 {
        let d0 = b'0' + ((idx / 1000) % 10) as u8;
        let d1 = b'0' + ((idx / 100) % 10) as u8;
        let d2 = b'0' + ((idx / 10) % 10) as u8;
        let d3 = b'0' + (idx % 10) as u8;
        let name: [u8; 12] = [b'I', b'M', b'G', b'_', d0, d1, d2, d3, b'.', b'p', b'n', b'g'];
        let prefix = b"/mnt/photos/";
        let mut i = 0usize;
        while i < prefix.len() {
            path_buf[i] = prefix[i];
            i += 1;
        }
        let mut j = 0usize;
        while j < name.len() {
            path_buf[i + j] = name[j];
            name_out[j] = name[j];
            j += 1;
        }
        path_buf[i + j] = 0;
        let fd = open(&path_buf[..i + j + 1], O_RDONLY);
        if fd < 0 {
            return (i + j + 1, name.len());
        }
        close(fd);
        idx += 1;
    }
    (0, 0)
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

fn bit_rev(mut code: u32, n: u8) -> u32 {
    let mut rev = 0u32;
    let mut i = 0u8;
    while i < n {
        rev = (rev << 1) | (code & 1);
        code >>= 1;
        i += 1;
    }
    rev
}

/// Build length-limited canonical Huffman code lengths using fixed-size stack
/// arrays (no heap), mirroring the Python-verified algorithm.
fn build_code_lengths<const N: usize, const M: usize>(
    freqs: &[u32; N],
    max_bits: u8,
    lens: &mut [u8; N],
) {
    let mut i = 0usize;
    while i < N {
        lens[i] = 0;
        i += 1;
    }
    let mut node_freq = [0u32; M];
    let mut node_left = [-1i16; M];
    let mut node_right = [-1i16; M];
    let mut node_used = [false; M];
    let mut node_sym = [-1i16; M];
    let mut num_nodes = 0usize;

    i = 0;
    while i < N {
        if freqs[i] > 0 {
            node_freq[num_nodes] = freqs[i];
            node_sym[num_nodes] = i as i16;
            num_nodes += 1;
        }
        i += 1;
    }
    if num_nodes == 0 {
        return;
    }
    if num_nodes == 1 {
        lens[node_sym[0] as usize] = 1;
        return;
    }

    let mut active_count = num_nodes;
    while active_count > 1 {
        let mut m1: isize = -1;
        let mut m2: isize = -1;
        let mut k = 0usize;
        while k < num_nodes {
            if !node_used[k] {
                if m1 < 0 || node_freq[k] < node_freq[m1 as usize] {
                    m2 = m1;
                    m1 = k as isize;
                } else if m2 < 0 || node_freq[k] < node_freq[m2 as usize] {
                    m2 = k as isize;
                }
            }
            k += 1;
        }
        let u1 = m1 as usize;
        let u2 = m2 as usize;
        node_used[u1] = true;
        node_used[u2] = true;
        node_freq[num_nodes] = node_freq[u1].saturating_add(node_freq[u2]);
        node_left[num_nodes] = u1 as i16;
        node_right[num_nodes] = u2 as i16;
        num_nodes += 1;
        active_count -= 1;
    }

    // Iterative DFS for symbol depths.
    let mut stack_node = [0u16; M];
    let mut stack_depth = [0u8; M];
    let mut sp = 1usize;
    stack_node[0] = (num_nodes - 1) as u16;
    stack_depth[0] = 0;
    while sp > 0 {
        sp -= 1;
        let u = stack_node[sp] as usize;
        let d = stack_depth[sp];
        if node_left[u] < 0 {
            let sym = node_sym[u] as usize;
            lens[sym] = if d == 0 { 1 } else { d };
        } else {
            stack_node[sp] = node_left[u] as u16;
            stack_depth[sp] = d.saturating_add(1);
            sp += 1;
            stack_node[sp] = node_right[u] as u16;
            stack_depth[sp] = d.saturating_add(1);
            sp += 1;
        }
    }

    // Clamp to max_bits and repair Kraft sum.
    let limit = 1u32 << max_bits;
    let mut kraft = 0u32;
    let mut clamped = false;
    i = 0;
    while i < N {
        if lens[i] > max_bits {
            lens[i] = max_bits;
            clamped = true;
        }
        if lens[i] > 0 {
            kraft += 1u32 << (max_bits - lens[i]);
        }
        i += 1;
    }
    if clamped {
        while kraft > limit {
            let mut best: isize = -1;
            let mut k = 0usize;
            while k < N {
                if lens[k] > 0 && lens[k] < max_bits {
                    if best < 0 || lens[k] < lens[best as usize] {
                        best = k as isize;
                    }
                }
                k += 1;
            }
            if best < 0 {
                break;
            }
            let b = best as usize;
            kraft -= 1u32 << (max_bits - lens[b] - 1);
            lens[b] += 1;
        }
        while kraft < limit {
            let mut best: isize = -1;
            let mut k = 0usize;
            while k < N {
                if lens[k] > 1 {
                    let delta = 1u32 << (max_bits - lens[k]);
                    if kraft + delta <= limit {
                        if best < 0 || lens[k] > lens[best as usize] {
                            best = k as isize;
                        }
                    }
                }
                k += 1;
            }
            if best < 0 {
                break;
            }
            let b = best as usize;
            kraft += 1u32 << (max_bits - lens[b]);
            lens[b] -= 1;
        }
    }
}

fn build_canonical_codes<const N: usize>(lens: &[u8; N], max_bits: u8, codes: &mut [u16; N]) {
    let mut bl_count = [0u16; 16];
    let mut i = 0usize;
    while i < N {
        let l = lens[i] as usize;
        if l > 0 && l <= 15 {
            bl_count[l] += 1;
        }
        i += 1;
    }
    let mut next_code = [0u32; 16];
    let mut code = 0u32;
    let mut bits = 1usize;
    while bits <= max_bits as usize {
        code = (code + bl_count[bits - 1] as u32) << 1;
        next_code[bits] = code;
        bits += 1;
    }
    i = 0;
    while i < N {
        let l = lens[i];
        if l > 0 {
            codes[i] = bit_rev(next_code[l as usize], l) as u16;
            next_code[l as usize] += 1;
        } else {
            codes[i] = 0;
        }
        i += 1;
    }
}

struct ZlibWriter<'a> {
    fd: isize,
    idat: &'a mut [u8; 16384],
    idat_len: usize,
    bit_buf: u32,
    bit_cnt: u32,
    ok: bool,
    total_written: u32,
}

impl<'a> ZlibWriter<'a> {
    fn flush_idat(&mut self) {
        if self.idat_len == 0 || !self.ok {
            return;
        }
        cam_put_be32(self.fd, self.idat_len as u32);
        if write_fd(self.fd, b"IDAT") != 4 {
            self.ok = false;
            return;
        }
        let slice = &self.idat[..self.idat_len];
        if write_fd(self.fd, slice) != self.idat_len as isize {
            self.ok = false;
            return;
        }
        let mut crc = cam_crc(0xffff_ffffu32, b"IDAT");
        crc = cam_crc(crc, slice);
        cam_put_be32(self.fd, crc ^ 0xffff_ffff);
        self.total_written += 12 + self.idat_len as u32;
        self.idat_len = 0;
    }

    fn push_byte(&mut self, b: u8) {
        self.idat[self.idat_len] = b;
        self.idat_len += 1;
        if self.idat_len == 16384 {
            self.flush_idat();
        }
    }

    fn put_bits(&mut self, val: u32, n: u32) {
        self.bit_buf |= val << self.bit_cnt;
        self.bit_cnt += n;
        while self.bit_cnt >= 8 {
            let b = (self.bit_buf & 0xff) as u8;
            self.push_byte(b);
            self.bit_buf >>= 8;
            self.bit_cnt -= 8;
        }
    }
}

fn flush_dyn_block(
    tok_count: usize,
    bfinal: u32,
    lit_toks: &[u16; LZ_TOK_CAP],
    dist_toks: &[u16; LZ_TOK_CAP],
    zw: &mut ZlibWriter<'_>,
) {
    if !zw.ok {
        return;
    }
    let mut lit_freq = [0u32; 286];
    let mut dist_freq = [0u32; 30];
    lit_freq[256] = 1; // EOB
    let mut t = 0usize;
    while t < tok_count {
        let lv = lit_toks[t] as usize;
        let dv = dist_toks[t] as u32;
        if dv == 0 {
            lit_freq[lv] += 1;
        } else {
            let mlen = (lv - 256) + 3;
            let mut li = 0usize;
            while li < 28 && mlen >= LEN_BASE[li + 1] as usize {
                li += 1;
            }
            lit_freq[257 + li] += 1;
            let mut di = 0usize;
            while di < 29 && dv >= DIST_BASE[di + 1] as u32 {
                di += 1;
            }
            dist_freq[di] += 1;
        }
        t += 1;
    }
    let mut any_dist = false;
    let mut d = 0usize;
    while d < 30 {
        if dist_freq[d] > 0 {
            any_dist = true;
            break;
        }
        d += 1;
    }
    if !any_dist {
        dist_freq[0] = 1;
    }

    let mut lit_lens = [0u8; 286];
    let mut dist_lens = [0u8; 30];
    let mut lit_codes = [0u16; 286];
    let mut dist_codes = [0u16; 30];
    build_code_lengths::<286, 572>(&lit_freq, 15, &mut lit_lens);
    build_code_lengths::<30, 60>(&dist_freq, 15, &mut dist_lens);
    build_canonical_codes(&lit_lens, 15, &mut lit_codes);
    build_canonical_codes(&dist_lens, 15, &mut dist_codes);

    let mut hlit = 286usize;
    while hlit > 257 && lit_lens[hlit - 1] == 0 {
        hlit -= 1;
    }
    let mut hdist = 30usize;
    while hdist > 1 && dist_lens[hdist - 1] == 0 {
        hdist -= 1;
    }

    // Combined lengths -> RLE sequence.
    let mut combined = [0u8; 316];
    let mut ci = 0usize;
    while ci < hlit {
        combined[ci] = lit_lens[ci];
        ci += 1;
    }
    let mut dj = 0usize;
    while dj < hdist {
        combined[ci + dj] = dist_lens[dj];
        dj += 1;
    }
    let total_cl = hlit + hdist;

    let mut rle_sym = [0u8; 316];
    let mut rle_ext = [0u8; 316];
    let mut rle_eb = [0u8; 316];
    let mut rle_n = 0usize;
    let mut i = 0usize;
    while i < total_cl {
        let v = combined[i];
        if v == 0 {
            let mut j = i;
            while j < total_cl && combined[j] == 0 {
                j += 1;
            }
            let mut run = j - i;
            while run >= 11 {
                let c = run.min(138);
                rle_sym[rle_n] = 18;
                rle_ext[rle_n] = (c - 11) as u8;
                rle_eb[rle_n] = 7;
                rle_n += 1;
                run -= c;
            }
            if run >= 3 {
                rle_sym[rle_n] = 17;
                rle_ext[rle_n] = (run - 3) as u8;
                rle_eb[rle_n] = 3;
                rle_n += 1;
                run = 0;
            }
            while run > 0 {
                rle_sym[rle_n] = 0;
                rle_ext[rle_n] = 0;
                rle_eb[rle_n] = 0;
                rle_n += 1;
                run -= 1;
            }
            i = j;
        } else {
            rle_sym[rle_n] = v;
            rle_ext[rle_n] = 0;
            rle_eb[rle_n] = 0;
            rle_n += 1;
            i += 1;
            while i < total_cl && combined[i] == v {
                let mut j = i;
                while j < total_cl && combined[j] == v {
                    j += 1;
                }
                let mut run = j - i;
                while run >= 3 {
                    let c = run.min(6);
                    rle_sym[rle_n] = 16;
                    rle_ext[rle_n] = (c - 3) as u8;
                    rle_eb[rle_n] = 2;
                    rle_n += 1;
                    run -= c;
                }
                while run > 0 {
                    rle_sym[rle_n] = v;
                    rle_ext[rle_n] = 0;
                    rle_eb[rle_n] = 0;
                    rle_n += 1;
                    run -= 1;
                }
                i = j;
            }
        }
    }

    let mut cl_freq = [0u32; 19];
    i = 0;
    while i < rle_n {
        cl_freq[rle_sym[i] as usize] += 1;
        i += 1;
    }
    let mut cl_lens = [0u8; 19];
    let mut cl_codes = [0u16; 19];
    build_code_lengths::<19, 38>(&cl_freq, 7, &mut cl_lens);
    build_canonical_codes(&cl_lens, 7, &mut cl_codes);

    let mut hclen = 19usize;
    while hclen > 4 && cl_lens[CL_ORDER[hclen - 1]] == 0 {
        hclen -= 1;
    }

    // Dynamic Huffman block header: BFINAL | (BTYPE=10 << 1).
    zw.put_bits((0b10 << 1) | (bfinal & 1), 3);
    zw.put_bits((hlit - 257) as u32, 5);
    zw.put_bits((hdist - 1) as u32, 5);
    zw.put_bits((hclen - 4) as u32, 4);
    i = 0;
    while i < hclen {
        zw.put_bits(cl_lens[CL_ORDER[i]] as u32, 3);
        i += 1;
    }
    i = 0;
    while i < rle_n {
        let s = rle_sym[i] as usize;
        zw.put_bits(cl_codes[s] as u32, cl_lens[s] as u32);
        if rle_eb[i] > 0 {
            zw.put_bits(rle_ext[i] as u32, rle_eb[i] as u32);
        }
        i += 1;
    }

    // Emit tokens.
    t = 0;
    while t < tok_count {
        let lv = lit_toks[t] as usize;
        let dv = dist_toks[t] as u32;
        if dv == 0 {
            zw.put_bits(lit_codes[lv] as u32, lit_lens[lv] as u32);
        } else {
            let mlen = (lv - 256) + 3;
            let mut li = 0usize;
            while li < 28 && mlen >= LEN_BASE[li + 1] as usize {
                li += 1;
            }
            let sym = 257 + li;
            zw.put_bits(lit_codes[sym] as u32, lit_lens[sym] as u32);
            let le = LEN_EXTRA[li] as u32;
            if le > 0 {
                zw.put_bits((mlen - LEN_BASE[li] as usize) as u32, le);
            }
            let mut di = 0usize;
            while di < 29 && dv >= DIST_BASE[di + 1] as u32 {
                di += 1;
            }
            zw.put_bits(dist_codes[di] as u32, dist_lens[di] as u32);
            let de = DIST_EXTRA[di] as u32;
            if de > 0 {
                zw.put_bits(dv - DIST_BASE[di] as u32, de);
            }
        }
        t += 1;
    }
    zw.put_bits(lit_codes[256] as u32, lit_lens[256] as u32);
}

fn save_png(path: &[u8], frame: &[u8], png_gain: u32, orient: u8) -> u32 {
    let o = orient & 3;
    let (out_w, out_h) = if o == 1 || o == 3 {
        (CAM_FULL_W, CAM_FULL_H)
    } else {
        (CAM_FULL_H, CAM_FULL_W)
    };
    let filtered_row = 1 + out_w * 3;
    let fd = open(path, O_WRONLY | O_CREAT | O_TRUNC);
    if fd < 0 {
        return 0;
    }
    let mut ok = true;
    let mut total_written = 0u32;
    let sig = [137u8, 80, 78, 71, 13, 10, 26, 10];
    if write_fd(fd, &sig) != sig.len() as isize {
        ok = false;
    } else {
        total_written += sig.len() as u32;
    }
    let mut ihdr_crc = 0xffff_ffffu32;
    if ok {
        cam_put_be32(fd, 13);
        if write_fd(fd, b"IHDR") != 4 {
            ok = false;
        }
        ihdr_crc = cam_crc(ihdr_crc, b"IHDR");
        let ihdr: [u8; 13] = [
            (out_w >> 24) as u8,
            (out_w >> 16) as u8,
            (out_w >> 8) as u8,
            out_w as u8,
            (out_h >> 24) as u8,
            (out_h >> 16) as u8,
            (out_h >> 8) as u8,
            out_h as u8,
            8,
            2,
            0,
            0,
            0,
        ];
        if write_fd(fd, &ihdr) != ihdr.len() as isize {
            ok = false;
        }
        ihdr_crc = cam_crc(ihdr_crc, &ihdr);
        cam_put_be32(fd, ihdr_crc ^ 0xffff_ffff);
        if ok {
            total_written += 25;
        }
    }

    let mut rows = PNG_ROWS.borrow_mut();
    let mut prev_rgb = PNG_PREV_RGB.borrow_mut();
    let mut raw_ring = PNG_RAW_RING.borrow_mut();
    let mut rowbuf = PNG_ROW.borrow_mut();
    let mut ring = LZ_BUF.borrow_mut();
    let mut head = LZ_HEAD.borrow_mut();
    let mut head2 = LZ_HEAD2.borrow_mut();
    let mut idat = IDAT_BUF.borrow_mut();
    let mut tok_lit = LZ_TOK_LIT.borrow_mut();
    let mut tok_dist = LZ_TOK_DIST.borrow_mut();

    for b in prev_rgb[..out_w * 3].iter_mut() {
        *b = 0;
    }
    let mut hi = 0usize;
    while hi < 4096 {
        head[hi] = u32::MAX;
        head2[hi] = u32::MAX;
        hi += 1;
    }

    let mut zw = ZlibWriter {
        fd,
        idat: &mut idat,
        idat_len: 0,
        bit_buf: 0,
        bit_cnt: 0,
        ok,
        total_written,
    };

    // Zlib header (CM=8, CINFO=7, FLEVEL=2). Deflate blocks use Dynamic Huffman (BTYPE=10).
    zw.put_bits(0x78, 8);
    zw.put_bits(0x9c, 8);

    let mut ad_s1 = 1u32;
    let mut ad_s2 = 0u32;
    let mut next_y = 0usize;
    let mut wp = 0u32;
    let mut rp = 0u32;
    let mut tok_count = 0usize;

    if out_h > 0 {
        demosaic_png_row(frame, 0, &mut rows, &mut raw_ring[0], png_gain, o);
    }
    if out_h > 1 {
        demosaic_png_row(frame, 1, &mut rows, &mut raw_ring[1], png_gain, o);
    }

    while zw.ok && (rp < wp || next_y < out_h) {
        while next_y < out_h && (wp - rp) < (filtered_row as u32 + 258) {
            if next_y >= 1 && next_y + 1 < out_h {
                demosaic_png_row(
                    frame,
                    next_y + 1,
                    &mut rows,
                    &mut raw_ring[(next_y + 1) % 3],
                    png_gain,
                    o,
                );
            }
            denoise_and_filter_png_row(
                &raw_ring,
                next_y.saturating_sub(1) % 3,
                next_y % 3,
                (next_y + 1).min(out_h - 1) % 3,
                &mut prev_rgb,
                &mut rowbuf,
                png_gain,
                out_w,
            );
            cam_adler(&mut ad_s1, &mut ad_s2, &rowbuf[..filtered_row]);
            let mut k = 0usize;
            while k < filtered_row {
                ring[(wp as usize + k) & 0xffff] = rowbuf[k];
                k += 1;
            }
            wp = wp.wrapping_add(filtered_row as u32);
            next_y += 1;
        }
        let avail = (wp - rp).min(258) as usize;
        let max_dist = rp.min(32768);
        let b0 = ring[(rp as usize) & 0xffff];
        let mut best_len = 0usize;
        let mut best_dist = 0u32;
        if avail >= 3 {
            let b1 = ring[(rp as usize + 1) & 0xffff];
            let b2 = ring[(rp as usize + 2) & 0xffff];
            let h = (((b0 as usize * 251) ^ b1 as usize) * 251 ^ b2 as usize) & 0xfff;
            let hc1 = head[h];
            let hc2 = head2[h];
            head2[h] = hc1;
            head[h] = rp;
            let h_dist1 = if hc1 != u32::MAX && rp > hc1 {
                rp - hc1
            } else {
                0
            };
            let h_dist2 = if hc2 != u32::MAX && rp > hc2 {
                rp - hc2
            } else {
                0
            };
            let cands: [u32; 5] = [1, 3, filtered_row as u32, h_dist1, h_dist2];
            let mut ci = 0usize;
            while ci < 5 {
                let d = cands[ci];
                ci += 1;
                if d < 1 || d > max_dist {
                    continue;
                }
                let src_base = rp.wrapping_sub(d) as usize;
                if ring[(src_base + best_len) & 0xffff]
                    != ring[(rp as usize + best_len) & 0xffff]
                {
                    continue;
                }
                if ring[src_base & 0xffff] != b0 {
                    continue;
                }
                let mut ml = 1usize;
                while ml < avail
                    && ring[(src_base + ml) & 0xffff] == ring[(rp as usize + ml) & 0xffff]
                {
                    ml += 1;
                }
                if ml > best_len {
                    best_len = ml;
                    best_dist = d;
                    if best_len == avail {
                        break;
                    }
                }
            }
        }
        if best_len >= 3 {
            tok_lit[tok_count] = (256 + (best_len - 3)) as u16;
            tok_dist[tok_count] = best_dist as u16;
            tok_count += 1;
            if best_len <= 16 {
                let mut step = 1usize;
                while step < best_len && (rp as usize + step + 2) < wp as usize {
                    let p = rp as usize + step;
                    let hh = (((ring[p & 0xffff] as usize * 251)
                        ^ ring[(p + 1) & 0xffff] as usize)
                        * 251
                        ^ ring[(p + 2) & 0xffff] as usize)
                        & 0xfff;
                    head[hh] = p as u32;
                    step += 1;
                }
            }
            rp = rp.wrapping_add(best_len as u32);
        } else {
            tok_lit[tok_count] = b0 as u16;
            tok_dist[tok_count] = 0;
            tok_count += 1;
            rp = rp.wrapping_add(1);
        }
        if tok_count == LZ_TOK_CAP {
            let bfinal = if rp >= wp && next_y >= out_h { 1 } else { 0 };
            flush_dyn_block(tok_count, bfinal, &tok_lit, &tok_dist, &mut zw);
            tok_count = 0;
        }
    }

    // Flush remaining tokens (or empty final block), byte align, and Adler-32 trailer.
    if zw.ok {
        if tok_count > 0 || (wp == 0 && next_y == 0) {
            flush_dyn_block(tok_count, 1, &tok_lit, &tok_dist, &mut zw);
        }
        if zw.bit_cnt > 0 {
            let b = (zw.bit_buf & 0xff) as u8;
            zw.push_byte(b);
        }
        let adler = (ad_s2 << 16) | ad_s1;
        zw.push_byte((adler >> 24) as u8);
        zw.push_byte((adler >> 16) as u8);
        zw.push_byte((adler >> 8) as u8);
        zw.push_byte(adler as u8);
        zw.flush_idat();
        let iend = [0u8, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82];
        if write_fd(fd, &iend) != iend.len() as isize {
            zw.ok = false;
        } else {
            zw.total_written += iend.len() as u32;
        }
    }
    ok = zw.ok;
    total_written = zw.total_written;
    close(fd);
    if !ok {
        let _ = crate::unlink_file(path);
    }
    sync_fs();
    if ok {
        total_written
    } else {
        0
    }
}

/// Capture one full 1600x1200 PNG regardless of QUALITY/SMOOTH preview mode,
/// then resume the previous preview mode. Returns filename length copied to
/// `name_out`, or 0 on failure.
pub fn capture_photo(name_out: &mut [u8; 32], orient: u8) -> usize {
    let (was_active, was_smooth, saved_gain, saved_shutter, saved_pat, saved_swg, saved_wb_r, saved_wb_b) = {
        let s = STATE.borrow();
        (
            s.active,
            s.smooth,
            s.hw_gain,
            s.hw_shutter,
            s.test_pattern,
            s.gain_q10,
            s.wb_r_q8,
            s.wb_b_q8,
        )
    };
    let png_gain = if saved_pat {
        273
    } else {
        saved_swg.clamp(273, 896)
    };
    let need_reopen = !was_active || was_smooth;
    if need_reopen {
        if !open_stream_scenario(
            CAM_SCENARIO_CAPTURE,
            CAM_FULL_W as u32,
            CAM_FULL_H as u32,
            false,
        ) {
            ui_log(b"cam_ui: snap reopen failed\n");
            return 0;
        }
        let kd_fd = {
            let mut s = STATE.borrow_mut();
            s.wb_r_q8 = saved_wb_r;
            s.wb_b_q8 = saved_wb_b;
            if s.kd_fd >= 0 {
                s.hw_gain = saved_gain;
                if saved_shutter != 1224 {
                    s.hw_shutter = saved_shutter;
                }
                if saved_pat {
                    s.test_pattern = true;
                }
            }
            s.kd_fd
        };
        if kd_fd >= 0 {
            cam_set_gain(kd_fd, saved_gain);
            if saved_shutter != 1224 {
                cam_set_shutter(kd_fd, saved_shutter);
            }
            if saved_pat {
                cam_set_reg(kd_fd, 0x3c00, 0x04);
            }
        }
    }
    let mut got = false;
    let settle_frames = if need_reopen { 3 } else { 1 };
    let mut settled = 0;
    let mut tries = 0;
    while tries < 5 && settled < settle_frames {
        if wait_pass1(1000, 1) {
            got = true;
            settled += 1;
        }
        tries += 1;
    }
    let mut saved_bytes = 0u32;
    let mut path_buf = [0u8; 32];
    let plen;
    let mut nlen = 0usize;
    let (ion_cpu, img, frames, write_idx, stride, h) = {
        let s = STATE.borrow();
        (s.ion_cpu, s.img, s.frames, s.write_idx, s.stride, s.h)
    };
    if got && ion_cpu != 0 {
        if img.is_valid() {
            img.and(0x4414, !1);
        }
        let read_idx = if !need_reopen && frames > 0 {
            1 - write_idx
        } else {
            0
        };
        let snap_addr = (ion_cpu as usize) + read_idx * CAM_ALLOC_BYTES;
        let frame_len = (stride * h) as usize;
        let _ = ion_invalidate(snap_addr, frame_len as u32);
        let snap_slice = unsafe { core::slice::from_raw_parts(snap_addr as *const u8, frame_len) };
        let (p, n) = next_photo_path(&mut path_buf, name_out);
        plen = p;
        nlen = n;
        if plen > 0 {
            let t0 = now_ms();
            saved_bytes = save_png(&path_buf[..plen], snap_slice, png_gain, orient);
            if saved_bytes > 0 && nlen > 0 {
                let prev = PREVIEW.borrow();
                crate::photos_ui::write_thumb_from_view(&name_out[..nlen], &prev);
            }
            ui_log(b"cam_ui: saved ");
            ui_log(&path_buf[..plen - 1]);
            ui_log(b" bytes=");
            ui_log_num(saved_bytes as i64);
            ui_log(b" ms=");
            ui_log_num(now_ms() - t0);
            ui_log(b"\n");
        }
    } else {
        ui_log(b"cam_ui: snap wait failed\n");
    }
    // Resume preview mode cleanly.
    if was_smooth {
        if open_stream(true) {
            let kd_fd = {
                let mut s = STATE.borrow_mut();
                if s.kd_fd >= 0 {
                    s.wb_r_q8 = saved_wb_r;
                    s.wb_b_q8 = saved_wb_b;
                    s.hw_gain = saved_gain;
                    if saved_pat {
                        s.test_pattern = true;
                    }
                }
                s.kd_fd
            };
            if kd_fd >= 0 {
                cam_set_gain(kd_fd, saved_gain);
                if saved_pat {
                    cam_set_reg(kd_fd, 0x3c00, 0x04);
                }
            }
        }
    } else {
        let (active, img, ion_mva) = {
            let mut s = STATE.borrow_mut();
            let a = s.active;
            let im = s.img;
            let mv = s.ion_mva;
            if a && im.is_valid() {
                s.write_idx = 0;
                s.fps_t0 = now_ms();
                s.fps_frames = 0;
            }
            (a, im, mv)
        };
        if active && img.is_valid() {
            img.wr(0x7300, ion_mva);
            img.or(0x4414, 1);
        }
    }
    if saved_bytes > 0 {
        nlen
    } else {
        0
    }
}
