// Console probe for the main camera. The sensor stays powered only for the
// id and size check, then the close ioctl powers it off.

const CAM_FEATURE: usize = 0xc010_690f;
const CAM_GETINFO2: usize = 0xc00c_6941;
const CAM_GET_CSI_CLK: usize = 0xc004_6955;
const CAM_CONTROL: usize = 0xc010_6914;
const CAM_SET_MCLK: usize = 0xc00c_693c;
const CAM_SET_DRIVER: u32 = 0xc23;
const CAM_OPEN: u32 = 0xc21;
const CAM_CLOSE: u32 = 0xc22;
const CAM_SUSPEND: u32 = 0xc1f; // SENSOR_FEATURE_SET_STREAMING_SUSPEND
const CAM_SET_REGISTER: u32 = 0xbc3;
const CAM_GET_REGISTER: u32 = 0xbc4;
const CAM_CHECK_ID: u32 = 0xbe1;
const CAM_SCENARIO_CAPTURE: u32 = 1;
const CAM_SCENARIO_VIDEO: u32 = 2;
const CAM_SCENARIO_HS_VIDEO: u32 = 3;
const CAM_SMOOTH_W: u32 = 1280;
const CAM_SMOOTH_H: u32 = 720;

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
#[derive(Clone, Copy)]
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
struct CamInfo2 {
    sensor_id: u32,
    info: *mut u8,
    resolution: *mut u8,
}

fn cam_feature(fd: isize, feature: u32, para: *mut u8, len: *mut u32) -> isize {
    let mut req = CamFeature {
        invoke: 0,
        feature,
        para,
        para_len: len,
    };
    ioctl_ref(fd, CAM_FEATURE, &mut req)
}

fn cam_mclk(fd: isize, on: u8) -> isize {
    let mut req = CamMclk { on, freq: 24, tg: 0 };
    ioctl_ref(fd, CAM_SET_MCLK, &mut req)
}

fn write_hex16(fd: isize, v: u32) {
    let hex = b"0123456789abcdef";
    let mut out = [0u8; 4];
    out[0] = hex[((v >> 12) & 0xf) as usize];
    out[1] = hex[((v >> 8) & 0xf) as usize];
    out[2] = hex[((v >> 4) & 0xf) as usize];
    out[3] = hex[(v & 0xf) as usize];
    write_fd(fd, &out);
}

fn cam_probe(tty: isize) {
    {
        let fd = open(b"/dev/kd_camera_hw\0", O_RDWR, 0);
        if fd < 0 {
            write_fd(tty, b"cam: open failed\n");
            return;
        }
        // SET_DRIVER's liveness check powers the sensor without enabling the
        // CMMCLK CCF gate, so MCLK must be on before the first ID read.
        if cam_mclk(fd, 1) < 0 {
            write_fd(tty, b"cam: mclk on failed\n");
            close_fd(fd);
            return;
        }
        let mut len = 4u32;
        let mut word = 0u32;
        let para = &mut word as *mut u32 as *mut u8;
        if cam_feature(fd, CAM_SET_DRIVER, para, &mut len) < 0 || word >= 0x8000_0000 {
            write_fd(tty, b"cam: sensor search failed\n");
            let _ = cam_mclk(fd, 0);
            close_fd(fd);
            return;
        }
        len = 4;
        unsafe { core::ptr::write_volatile(&mut word, 0) };
        if cam_feature(fd, CAM_OPEN, para, &mut len) < 0 {
            write_fd(tty, b"cam: power on failed\n");
            let _ = cam_mclk(fd, 0);
            close_fd(fd);
            return;
        }
        let mut ctrl = CamControl {
            invoke: 0,
            scenario: CAM_SCENARIO_CAPTURE,
            window: 0 as *mut u8,
            config: 0 as *mut u8,
        };
        let control_rc = unsafe { sys3(
            SYS_IOCTL,
            fd as usize,
            CAM_CONTROL,
            &mut ctrl as *mut _ as usize,
        ) };
        len = 4;
        word = 0;
        let id_rc = cam_feature(fd, CAM_CHECK_ID, para, &mut len);
        let mut info = [0u8; 296];
        let mut resolution = [0u8; 148];
        let mut gi = CamInfo2 {
            sensor_id: 0,
            info: info.as_mut_ptr(),
            resolution: resolution.as_mut_ptr(),
        };
        let info_rc = unsafe { sys3(
            SYS_IOCTL,
            fd as usize,
            CAM_GETINFO2,
            &mut gi as *mut _ as usize,
        ) };
        len = 4;
        let mut close_word = 0u32;
        let _ = cam_feature(
            fd,
            CAM_CLOSE,
            &mut close_word as *mut u32 as *mut u8,
            &mut len,
        );
        let _ = cam_mclk(fd, 0);
        close_fd(fd);

        let width = u16::from_le_bytes([resolution[4], resolution[5]]);
        let height = u16::from_le_bytes([resolution[6], resolution[7]]);
        write_fd(tty, b"cam: id 0x");
        write_hex16(tty, word);
        write_fd(tty, b" ");
        write_dec(tty, width as u64);
        write_fd(tty, b"x");
        write_dec(tty, height as u64);
        if id_rc < 0 || info_rc < 0 || control_rc < 0 || word != 0x20f || width != 1600 || height != 1200 {
            write_fd(tty, b" check failed\n");
        } else {
            write_fd(tty, b" off\n");
        }
    }
}

// ---------------------------------------------------------------- capture path
// One full-size 1600x1200 frame, direct-MMIO path from the plan paper.
// Trigger from the console with `cam capture` (or bare `capture`).

const CAM_IMG_W: usize = 1600;
const CAM_IMG_H: usize = 1200;
const CAM_STRIDE: usize = 2000;
const CAM_FRAME_BYTES: usize = CAM_IMG_H * CAM_STRIDE;
const CAM_ALLOC_BYTES: usize = (CAM_FRAME_BYTES + 4095) & !4095;

const IMGSYS_LEN: usize = 0xa000;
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
const ION_SYS_GET_PHYS: u32 = 1;
const ION_HEAP_CAMERA_MASK: u32 = 1 << 12;
const M4U_PORT_CAM_IMGO: usize = 18;
const M4U_IOCTL_CONFIG_PORT_ARRAY: usize = 0x4004_671a;

const ISP_RESET_CAM_P1: usize = 0x0000_6b00;
const ISP_RESET_BUF: usize = 0x0000_6b04;
const ISP_WAIT_IRQ: usize = 0x4054_6b09;
const ISP_BUFFER_CTRL: usize = 0xc014_6b0e;
const ISP_BUF_IMGO: u32 = 4;
const ISP_RT_BUF_CTRL_DMA_EN: u32 = 5;
const ISP_RT_DMA_IMGO: usize = 4; // enum _isp_dma_enum_ _imgo_
const ISP_RT_DMA_MAX: usize = 22; // enum _isp_dma_enum_ _rt_dma_max_

const CAM_PNG_PATH: &[u8] = b"/mnt/photos/capture.png\0";
const FILTERED_ROW: usize = 1 + CAM_IMG_W * 3; // filter byte + RGB888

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

// sizeof(struct ion_mm_data) == 48 on 32-bit ARM: mm_cmd at +0, union at +8.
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

// sizeof(struct ion_sys_data) == 96 on 32-bit ARM: sys_cmd at +0, union at +8.
#[repr(C)]
struct IonSysData {
    sys_cmd: u32,
    pad0: u32,
    handle: i32,
    phy_addr: u32,
    len: u32,
    tail: [u8; 76],
}

// 136 bytes, listed as u32 words so Rust cannot add a different i64 padding.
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

// 152 bytes: 12-byte header, 4-byte pad, data at +16.
#[repr(C)]
struct IspDequeBuf {
    count: u32,
    sof_cnt: u32,
    img_cnt: u32,
    pad0: u32,
    data: IspRtBufInfo,
}

// 20 bytes.
#[repr(C)]
struct IspBufferCtrl {
    ctrl: u32,
    buf_id: u32,
    data_ptr: *mut IspRtBufInfo,
    ex_data_ptr: *mut IspRtBufInfo,
    p_extend: *mut u8,
}

// 84 bytes.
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

struct CamIon {
    ok: bool,
    fd: isize,
    handle: i32,
    buf_fd: isize,
    cpu: isize,
    mva: u32,
    len: u32,
}

static CAM_ROWS: BssCell<[[u16; CAM_IMG_W]; 3]> = BssCell::new([[0; CAM_IMG_W]; 3]);
static CAM_PNG_ROW: BssCell<[u8; FILTERED_ROW]> = BssCell::new([0; FILTERED_ROW]);
// RAW10 5-byte group unpack selector: 0 = MIPI CSI-2 (candidate A),
// 1 = dense little-endian 40-bit stream (candidate B). Diagnostic fallback
// for the handset until the bit order is confirmed by decoding a real frame.
static CAM_UNPACK_MODE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

// Layout checks against the 32-bit ARM kernel headers (see plan paper).
#[cfg(target_arch = "arm")]
const _: () = {
    assert!(core::mem::size_of::<IonAllocData>() == 20);
    assert!(core::mem::offset_of!(IonAllocData, handle) == 16);
    assert!(core::mem::size_of::<IonFdData>() == 8);
    assert!(core::mem::size_of::<IonCustomData>() == 8);
    assert!(core::mem::size_of::<IonMmData>() == 48);
    assert!(core::mem::offset_of!(IonMmData, handle) == 8);
    assert!(core::mem::offset_of!(IonMmData, reserve_iova_end) == 28);
    assert!(core::mem::size_of::<IonSysData>() == 96);
    assert!(core::mem::offset_of!(IonSysData, handle) == 8);
    assert!(core::mem::offset_of!(IonSysData, phy_addr) == 12);
    assert!(core::mem::offset_of!(IonSysData, len) == 16);
    assert!(core::mem::size_of::<IspRtBufInfo>() == 136);
    assert!(core::mem::offset_of!(IspRtBufInfo, base_v_addr_lo) == 8);
    assert!(core::mem::offset_of!(IspRtBufInfo, base_p_addr) == 16);
    assert!(core::mem::offset_of!(IspRtBufInfo, buf_idx) == 132);
    assert!(core::mem::size_of::<IspDequeBuf>() == 152);
    assert!(core::mem::offset_of!(IspDequeBuf, data) == 16);
    assert!(core::mem::size_of::<IspBufferCtrl>() == 20);
    assert!(core::mem::size_of::<IspWaitIrq>() == 84);
    assert!(CAM_IMG_W % 4 == 0);
    assert!(FILTERED_ROW * 13 <= 65535);
    assert!((CAM_IMG_H + 12) / 13 == 93);
};

fn cam_bad(p: isize) -> bool {
    (p as usize) >= (-4095isize) as usize
}

fn cam_sleep_us(us: u32) {
    sleep_ns(0, (us * 1000) as i32);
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

    fn map(tty: isize, name: &[u8], fd: isize, pgoff: usize, len: usize) -> Self {
        let p = unsafe { sys6(SYS_MMAP2, 0, len, 3, 1, fd as usize, pgoff) };
        if cam_bad(p) {
            cam_log_rc(tty, name, p);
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
    fn wr(&self, off: usize, val: u32) {
        assert!(self.is_valid() && off + 4 <= self.len && (off & 3) == 0);
        unsafe { core::ptr::write_volatile((self.base as *mut u8).add(off) as *mut u32, val) }
    }

    #[inline(always)]
    fn or(&self, off: usize, mask: u32) {
        self.wr(off, self.rd(off) | mask);
    }

    #[inline(always)]
    fn and(&self, off: usize, mask: u32) {
        self.wr(off, self.rd(off) & mask);
    }
}

// v457: ensure pin 126 (GPIO126) is muxed to func1 = CMMCLK0.
// MT6739 pin mode registers live on the GPIO base (0x10005000, reg_bases[0]);
// pins 120..127 are 4 bits each at +0x3f0, so pin 126 is bits [27:24].
// Stock streaming has pin 126 func1 (pinmux-stream.txt); the pinctrl state
// cam0_mclk_on also specifies pinmux <0x7e01> (pin 126, mode 1).
fn cam_gpiom_force_mclk(tty: isize, gpiom: MmioRegion) {
    let mode = gpiom.rd( 0x3f0);
    cam_log_reg(tty, b"pre GPIOM_3f0", gpiom, 0x3f0);
    cam_log_reg(tty, b"pre GPIOM_330", gpiom, 0x330);
    if ((mode >> 24) & 0xf) != 1 {
        gpiom.wr( 0x3f0, (mode & !(0xf << 24)) | (1 << 24));
    }
    cam_log_reg(tty, b"post GPIOM_3f0", gpiom, 0x3f0);
}

fn cam_hex32(fd: isize, v: u32) {
    let hex = b"0123456789abcdef";
    let mut out = [0u8; 8];
    let mut i = 0usize;
    while i < 8 {
        out[i] = hex[((v >> (28 - 4 * i)) & 0xf) as usize];
        i += 1;
    }
    write_fd(fd, &out);
}

fn cam_log_rc(tty: isize, name: &[u8], rc: isize) {
    write_fd(tty, b"cam: ");
    write_fd(tty, name);
    write_fd(tty, b" rc=");
    if rc < 0 {
        write_fd(tty, b"-");
        write_dec(tty, (-rc) as u64);
    } else {
        write_dec(tty, rc as u64);
    }
    write_fd(tty, b"\n");
}

fn cam_log_hex(tty: isize, name: &[u8], v: u32) {
    write_fd(tty, b"cam: ");
    write_fd(tty, name);
    write_fd(tty, b"=0x");
    cam_hex32(tty, v);
    write_fd(tty, b"\n");
}

fn cam_log_reg(tty: isize, name: &[u8], base: MmioRegion, off: usize) {
    cam_log_hex(tty, name, base.rd( off));
}

fn cam_feature_word(fd: isize, feature: u32, word: &mut u32) -> isize {
    let mut len = 4u32;
    cam_feature(
        fd,
        feature,
        word as *mut u32 as *mut u8,
        &mut len as *mut u32,
    )
}

fn write_hex8(fd: isize, v: u32) {
    let hex = b"0123456789abcdef";
    let out = [
        hex[((v >> 4) & 0xf) as usize],
        hex[(v & 0xf) as usize],
    ];
    write_fd(fd, &out);
}

fn cam_sens_rd(fd: isize, addr: u32) -> i32 {
    let mut reg = CamReg { addr, data: 0 };
    let mut len = 8u32;
    let rc = cam_feature(
        fd,
        CAM_GET_REGISTER,
        &mut reg as *mut _ as *mut u8,
        &mut len,
    );
    if rc < 0 {
        -1
    } else {
        (reg.data & 0xff) as i32
    }
}

fn cam_sens_wr(fd: isize, addr: u32, data: u32) -> isize {
    let mut reg = CamReg { addr, data };
    let mut len = 8u32;
    cam_feature(
        fd,
        CAM_SET_REGISTER,
        &mut reg as *mut _ as *mut u8,
        &mut len,
    )
}

fn cam_sensor_reg(tty: isize, fd: isize, name: &[u8], addr: u32) {
    let mut reg = CamReg { addr, data: 0 };
    let mut len = 8u32;
    let rc = cam_feature(
        fd,
        CAM_GET_REGISTER,
        &mut reg as *mut _ as *mut u8,
        &mut len,
    );
    if rc < 0 {
        cam_log_rc(tty, name, rc);
    } else {
        cam_log_hex(tty, name, reg.data);
    }
}

fn cam_regs(tty: isize) {
    let fd = open(b"/dev/kd_camera_hw\0", O_RDWR, 0);
        if fd < 0 {
            cam_log_rc(tty, b"open kd_camera_hw", fd);
            return;
        }
        let rc = cam_mclk(fd, 1);
        if rc < 0 {
            cam_log_rc(tty, b"mclk_on", rc);
            close_fd(fd);
            return;
        }
        let mut w = 0u32;
        let rc = cam_feature_word(fd, CAM_SET_DRIVER, &mut w);
        if rc < 0 || w >= 0x8000_0000 {
            cam_log_rc(tty, b"set_driver", rc);
            let _ = cam_mclk(fd, 0);
            close_fd(fd);
            return;
        }
        let rc = cam_feature_word(fd, CAM_OPEN, &mut w);
        if rc < 0 {
            cam_log_rc(tty, b"open_sensor", rc);
            let _ = cam_mclk(fd, 0);
            close_fd(fd);
            return;
        }
        let ranges: [(u32, u32); 7] = [
            (0x0100, 16),
            (0x0200, 32),
            (0x0300, 96),
            (0x0380, 32),
            (0x0400, 16),
            (0x3800, 32),
            (0x3900, 16),
        ];
        let mut r = 0usize;
        while r < ranges.len() {
            let (base, len) = ranges[r];
            let mut off = 0u32;
            while off < len {
                let row = base + off;
                write_fd(tty, b"cam: reg ");
                write_hex16(tty, row);
                write_fd(tty, b":");
                let mut c = 0u32;
                while c < 16 && off + c < len {
                    let v = cam_sens_rd(fd, row + c);
                    write_fd(tty, b" ");
                    if v < 0 {
                        write_fd(tty, b"--");
                    } else {
                        write_hex8(tty, v as u32);
                    }
                    c += 1;
                }
                write_fd(tty, b"\n");
                off += 16;
            }
            r += 1;
        }
        cam_sensor_power_off(tty, fd);
        close_fd(fd);
    cam_log(tty, b"sensor off");
    cam_log(tty, b"regs done");
}

fn cam_get_clk(fd: isize, id: u32) -> u32 {
    let mut word = id;
    let rc = unsafe { sys3(
        SYS_IOCTL,
        fd as usize,
        CAM_GET_CSI_CLK,
        &mut word as *mut u32 as usize,
    ) };
    if rc < 0 {
        0xffff_ffff
    } else {
        word
    }
}



fn cam_m4u_enable_imgo(tty: isize) {
    // This kernel builds m4u with __M4U_USE_PROC_NODE (m4u.c:2385), so the
    // ioctl interface is /proc/m4u; /dev/m4u only exists if that is disabled.
    let mut fd = open(b"/proc/m4u\0", O_RDWR, 0);
    if fd < 0 {
        cam_log_rc(tty, b"open /proc/m4u", fd);
        fd = open(b"/dev/m4u\0", O_RDWR, 0);
        if fd < 0 {
            cam_log_rc(tty, b"open m4u", fd);
            return;
        }
    }
    let mut ports = [0u8; 29];
    ports[M4U_PORT_CAM_IMGO] = 3; // EN | VIRTUAL
    let rc = ioctl_ref(fd, M4U_IOCTL_CONFIG_PORT_ARRAY, &mut ports);
    cam_log_rc(tty, b"m4u port18", rc);
    close_fd(fd);
}

fn cam_ion_alloc(tty: isize) -> CamIon {
    let mut r = CamIon {
        ok: false,
        fd: -1,
        handle: -1,
        buf_fd: -1,
        cpu: 0,
        mva: 0,
        len: 0,
    };
    r.fd = open(b"/dev/ion\0", O_RDWR, 0);
    if r.fd < 0 {
        cam_log_rc(tty, b"open ion", r.fd);
        return r;
    }
    let mut alloc = IonAllocData {
        len: CAM_ALLOC_BYTES as u32,
        align: 4096,
        heap_id_mask: ION_HEAP_CAMERA_MASK,
        flags: 0,
        handle: -1,
    };
    let rc = ioctl_ref(r.fd, ION_IOC_ALLOC, &mut alloc);
    cam_log_rc(tty, b"ion alloc", rc);
    if rc < 0 {
        return r;
    }
    r.handle = alloc.handle;
    cam_log_hex(tty, b"ion handle", r.handle as u32);
    let mut fddata = IonFdData {
        handle: r.handle,
        fd: -1,
    };
    let mut rc = ioctl_ref(r.fd, ION_IOC_MAP, &mut fddata);
    if rc < 0 {
        fddata.handle = r.handle;
        fddata.fd = -1;
        rc = ioctl_ref(r.fd, ION_IOC_SHARE, &mut fddata);
    }
    cam_log_rc(tty, b"ion map", rc);
    if rc < 0 {
        return r;
    }
    r.buf_fd = fddata.fd as isize;
    let cpu = unsafe { sys6(
        SYS_MMAP2,
        0,
        CAM_ALLOC_BYTES,
        3,
        1,
        r.buf_fd as usize,
        0,
    ) };
    if cam_bad(cpu) {
        cam_log_rc(tty, b"ion mmap", cpu);
        return r;
    }
    r.cpu = cpu;
    // ION_CMD_MULTIMEDIA / CONFIG_BUFFER with module id 18 (M4U_PORT_CAM_IMGO).
    let mut mm = IonMmData {
        mm_cmd: ION_MM_CONFIG_BUFFER,
        pad0: 0,
        handle: r.handle,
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
    let rc = ioctl_ref(r.fd, ION_IOC_CUSTOM, &mut custom);
    cam_log_rc(tty, b"ion config", rc);
    if rc < 0 {
        return r;
    }
    // ION_CMD_SYSTEM / GET_PHYS -> M4U MVA, not a physical address.
    let mut sysd = IonSysData {
        sys_cmd: ION_SYS_GET_PHYS,
        pad0: 0,
        handle: r.handle,
        phy_addr: 0,
        len: 0,
        tail: [0; 76],
    };
    let mut custom = IonCustomData {
        cmd: ION_CMD_SYSTEM,
        arg: &mut sysd as *mut _ as u32,
    };
    let rc = ioctl_ref(r.fd, ION_IOC_CUSTOM, &mut custom);
    cam_log_rc(tty, b"ion get_phys", rc);
    if rc < 0 {
        return r;
    }
    cam_log_hex(tty, b"ion mva", sysd.phy_addr);
    cam_log_hex(tty, b"ion len", sysd.len);
    r.mva = sysd.phy_addr;
    r.len = sysd.len;
    if r.mva == 0 {
        cam_log(tty, b"ion mva is zero");
        return r;
    }
    r.ok = true;
    r
}

fn cam_log(tty: isize, text: &[u8]) {
    write_fd(tty, b"cam: ");
    write_fd(tty, text);
    write_fd(tty, b"\n");
}

fn cam_ion_release(r: CamIon) {
    if r.cpu != 0 && !cam_bad(r.cpu) {
        unsafe { sys3(SYS_MUNMAP, r.cpu as usize, CAM_ALLOC_BYTES, 0) };
    }
    if r.buf_fd >= 0 {
        close_fd(r.buf_fd);
    }
    if r.fd >= 0 && r.handle >= 0 {
        let mut hd = IonHandleData { handle: r.handle };
        let _ = ioctl_ref(r.fd, ION_IOC_FREE, &mut hd);
    }
    if r.fd >= 0 {
        close_fd(r.fd);
    }
}

fn cam_program_frontend(
    seninf: MmioRegion,
    analog: MmioRegion,
    img: MmioRegion,
) {
    cam_program_frontend_wh(seninf, analog, img, CAM_IMG_W as u32, CAM_IMG_H as u32);
}

fn cam_program_frontend_wh(
    seninf: MmioRegion,
    analog: MmioRegion,
    img: MmioRegion,
    w: u32,
    h: u32,
) {
    // v455: make sure the IMGSYS camera clock gates are actually open.
    // Stock streaming IMG_CG_CON (IMGSYS+0x0) reads 0x00000c1e: bits 0,5,6,7,8,9
    // (larb2_smi, cam_smi, cam_cam, sen_tg, sen_cam, cam_sv) are 0 = ungated.
    // CG_CLR (IMGSYS+0x8) is write-1-to-ungate; clear only those camera bits.
    img.wr( 0x0008, 0x0000_03e1);

    // SENINF init for the four SENINF blocks and three control blocks.
    let seninf_or = [0x120usize, 0x520, 0x920, 0xd20];
    let mut i = 0usize;
    while i < seninf_or.len() {
        seninf.or( seninf_or[i], 0x8000_0000);
        i += 1;
    }
    let seninf_en = [0x100usize, 0x500, 0x900];
    i = 0;
    while i < seninf_en.len() {
        seninf.or( seninf_en[i], 1);
        i += 1;
    }
    // Top mux / MUX0 control, stock streaming final words (rd-stream.txt):
    // 0x8 = 0x3210 (setSeninfTopMuxCtrl), 0x120 = 0xa6df8180 (bit31 mux en,
    // bit29, [27:22]=27, [21:16]=31, bit15 src=8, bit8 pulse, bit7;
    // setSeninfMuxCtrl), 0x124 = 0x8000007f.
    // SENINF top control: stock setMclk1 (0x19894-0x198a2) sets bits 10
    // (0x400) and 11 (0x800) while MCLK is on; stock streaming reads 0xc00.
    // v452 never wrote +0x0, leaving the sensor interface disabled.
    seninf.wr( 0x0, 0x0000_0c00);
    seninf.wr( 0x8, 0x0000_3210);
    seninf.wr( 0x120, 0xa6df_8180);
    seninf.wr( 0x124, 0x8000_007f);

    // MIPI analog block (0x11c10000).
    analog.and( 0x4c, 0xfefb_efbe);
    analog.and( 0x50, 0xfefb_efbe);
    let mipi_or8 = [0x00usize, 0x04, 0x08, 0x0c, 0x10];
    i = 0;
    while i < mipi_or8.len() {
        analog.or( mipi_or8[i], 8);
        i += 1;
    }
    let old = analog.rd( 0x24);
    analog.wr( 0x24, old | 1);
    analog.wr( 0x24, old | 0x11);
    cam_sleep_us(30);
    analog.and( 0x24, !0x10);
    analog.or( 0x20, 3);
    cam_sleep_us(1);
    i = 0;
    while i < mipi_or8.len() {
        analog.or( mipi_or8[i], 1);
        i += 1;
    }
    // Stock streaming ANA words not produced by the power-up steps above.
    analog.wr( 0x28, 0x0000_0024);
    analog.wr( 0x30, 0x1080_3393);

    // CSI-2 / D-PHY config words from the stock streaming snapshot
    // (rd-stream.txt): v451 never wrote these, leaving the D-PHY/MIPI RX
    // unconfigured so no MIPI packets reached TG1 (SENINF 0x134/0x138 read 0).
    seninf.wr( 0x200, 0x8000_0005);
    // v456: stock setMclk1 (0x19894-0x19908) also writes SENINF+0x204.
    // With TG=0 it clears bits [5:0] and [21:16], so stock streaming reads
    // 0x204 = 0x00000000 (rd-stream/exp-stream omit it; rd-idle had 0x10001).
    // VortexOS never wrote 0x204 before, leaving this D-PHY control word at
    // its reset/stale value.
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

    // SENINF CSI2 path (0x15008000), NCSI2, one lane, order 1, RAW10.
    let csi_en = [0x10u32, 1, 2, 4, 8];
    i = 0;
    while i < csi_en.len() {
        seninf.or( 0x3d8, csi_en[i]);
        i += 1;
    }
    seninf.or( 0x338, 1);
    seninf.wr( 0x33c, 0x1541);
    seninf.or( 0x338, 4);
    cam_sleep_us(500);
    seninf.and( 0x338, !1);
    seninf.and( 0x3d8, !0x1f);
    // Stock streaming reads SENINF+0x3ac = 0x00000000 (C2599 DPCM type 0);
    // stock-regpoke2 proved 0x8000 does not stall TG, but match stock exactly.
    seninf.wr( 0x3ac, 0x0000_0000);
    let mut v = seninf.rd( 0x100);
    seninf.wr( 0x100, (v & !0xf000) | 0x8000);
    seninf.wr( 0x3a8, 0x1500);
    // Stock final SENINF+0x3a0 = 0x05896171 (v451's partial OR gave
    // 0x04010011, missing bits 5,6,8,13,14,19,23,24).
    seninf.wr( 0x3a0, 0x0589_6171);
    seninf.wr( 0x3b0, 0x8000_7fff);
    seninf.wr( 0x3d8, 0x10);

    // setSeninfVC: single stream VC0. The C2599 driver returns no VC info,
    // so the stock HAL passes all-zero VC fields (0x3dc and 0x3e4 both 0).
    seninf.wr( 0x3dc, 0x0000_0000);
    seninf.wr( 0x3e4, 0x0000_0000);

    // v462: pulse SENINF+0x120 MUX0 reset bits [1:0] AFTER CSI2 setup,
    // matching setSeninfMuxCtrl.asm:57-64 (orr #3, bic #3). Previously we
    // wrote 0xa6df_8180 directly before 0x200/0x204/0x3a0/0x3d8 and never
    // pulsed [1:0].
    let m0 = seninf.rd( 0x120);
    seninf.wr( 0x120, m0 | 3);
    seninf.wr( 0x120, m0 & !3);

    // TG setTgCfg: enable bit 1, data bits 0, bit 24 and format RAW_R=1.
    v = img.rd( 0x4410);
    img.wr( 0x4410, (v | 2) & !0x300);
    v = img.rd( 0x4028) | 0x0100_0000;
    v = (v & !0x0007_0000) | 0x0001_0000;
    img.wr( 0x4028, v);
    img.and( 0x4420, !0x10);
    img.and( 0x4420, !3);
    img.wr( 0x4418, w << 16);
    img.wr( 0x441c, h << 16);
    // v460: the remaining stock streaming TG words. Stock streaming dumps
    // show 0x4424=0x1430, 0x4434=0x10, 0x4438=0x0fffffff and the frame-size
    // pair 0x44f0/0x44f8=(h << 16 | w) with 0x44f4/0x44fc=0x10.
    let wh = (h << 16) | w;
    img.wr( 0x4424, 0x0000_1430);
    img.wr( 0x4434, 0x0000_0010);
    img.wr( 0x4438, 0x0fff_ffff);
    img.wr( 0x44f0, wh);
    img.wr( 0x44f4, 0x0000_0010);
    img.wr( 0x44f8, wh);
    img.wr( 0x44fc, 0x0000_0010);
    // setTgViewFinderMode: bits 0/2 on mode. Leave VF_CON bit 0 (VF enable)
    // CLEAR here: the kernel BUFFER_CTRL ENQUE checks TG_VF_CON bit 0
    // (camera_isp.c:5102-5110) and returns -EFAULT (-14) if it is set while
    // ring_buf[rt_dma].active is false (DMA_EN has not run yet). Stock's
    // final streaming TG_VF_CON is 0x00001001; cam_capture_hw sets bit 0
    // with img.or( 0x4414, 1) after enqueue + DMA_EN.
    img.or( 0x4410, 1);
    img.or( 0x4410, 4);
    v = img.rd( 0x4414);
    img.wr( 0x4414, (v & !3) | 0x1000);
}

fn cam_capture_hw(
    tty: isize,
    isp_fd: isize,
    kd_fd: isize,
    img: MmioRegion,
    seninf: MmioRegion,
    analog: MmioRegion,
    gpio: MmioRegion,
    gpiom: MmioRegion,
    ion: &CamIon,
) -> bool {
    cam_log_reg(tty, b"pre LARB2_1380", img, 0x1380);
    cam_log_reg(tty, b"pre EN1", img, 0x4004);
    cam_log_reg(tty, b"pre EN2", img, 0x4008);
    cam_log_reg(tty, b"pre INT_EN", img, 0x4020);
    cam_log_reg(tty, b"pre FMT_SEL", img, 0x4028);
    cam_log_reg(tty, b"pre CTRL_SEL", img, 0x4034);
    cam_log_reg(tty, b"pre TG_MODE", img, 0x4410);
    cam_log_reg(tty, b"pre TG_VF", img, 0x4414);
    cam_log_reg(tty, b"pre STRIDE", img, 0x7310);
    // CQ0/CQ-shadow register state before direct programming (fallback evidence).
    cam_log_reg(tty, b"pre CQ0_40a0", img, 0x40a0);
    cam_log_reg(tty, b"pre CQ0_40a4", img, 0x40a4);
    cam_log_reg(tty, b"pre CQ0_40a8", img, 0x40a8);
    cam_log_reg(tty, b"pre CQ0_40ac", img, 0x40ac);
    cam_log_reg(tty, b"pre CQ0_40b0", img, 0x40b0);
    cam_log_reg(tty, b"pre CQ0_40c4", img, 0x40c4);
    cam_log_reg(tty, b"pre CQ0_40c8", img, 0x40c8);
    cam_log_reg(tty, b"pre IMG_CG", img, 0x0000);

    cam_program_frontend(seninf, analog, img);
    cam_log_reg(tty, b"post IMG_CG", img, 0x0000);
    cam_log_reg(tty, b"post IMG_DEL0", img, 0x0010);
    cam_log_reg(tty, b"post IMG_DEL1", img, 0x0014);
    cam_log_reg(tty, b"post IMG_DEL2", img, 0x0018);
    cam_log_reg(tty, b"post IMG_DEL3", img, 0x001c);
    cam_log_reg(tty, b"post IMG_DEL4", img, 0x0020);
    cam_log_reg(tty, b"post IMG_DEL5", img, 0x0024);
    cam_log_reg(tty, b"post IMG_DEL6", img, 0x0028);
    cam_log_reg(tty, b"post IMG_DEL7", img, 0x002c);
    cam_log_reg(tty, b"post IMG_DEL8", img, 0x0030);
    cam_log_reg(tty, b"post IMG_SEL", img, 0x0034);
    cam_log_reg(tty, b"post IMG_MBD0", img, 0x0038);
    cam_log_reg(tty, b"post IMG_MBD1", img, 0x003c);
    cam_log_reg(tty, b"post IMG_MBD2", img, 0x0040);
    cam_log_reg(tty, b"post IMG_MBH0", img, 0x0060);
    cam_log_reg(tty, b"post IMG_MBDG", img, 0x006c);
    cam_log_reg(tty, b"post IMG_MBM1", img, 0x0078);
    cam_log_reg(tty, b"post IMG_MBBS6", img, 0x009c);
    cam_log_reg(tty, b"post SENINF_100", seninf, 0x100);
    cam_log_reg(tty, b"post SENINF_3ac", seninf, 0x3ac);
    cam_log_reg(tty, b"post SENINF_3d8", seninf, 0x3d8);
    cam_log_reg(tty, b"post SENINF_120", seninf, 0x120);
    cam_log_reg(tty, b"post SENINF_338", seninf, 0x338);
    cam_log_reg(tty, b"post SENINF_3a0", seninf, 0x3a0);
    cam_log_reg(tty, b"post SENINF_3a8", seninf, 0x3a8);
    cam_log_reg(tty, b"post SENINF_3b0", seninf, 0x3b0);
    cam_log_reg(tty, b"post SENINF_33c", seninf, 0x33c);
    cam_log_reg(tty, b"post SENINF_8", seninf, 0x8);
    cam_log_reg(tty, b"post SENINF_3dc", seninf, 0x3dc);
    cam_log_reg(tty, b"post SENINF_3e4", seninf, 0x3e4);
    cam_log_reg(tty, b"post SENINF_124", seninf, 0x124);
    cam_log_reg(tty, b"post SENINF_128", seninf, 0x128);
    cam_log_reg(tty, b"post SENINF_0", seninf, 0x0);
    cam_log_reg(tty, b"post SENINF_8", seninf, 0x8);
    cam_log_reg(tty, b"post SENINF_120", seninf, 0x120);
    cam_log_reg(tty, b"post SENINF_200", seninf, 0x200);
    cam_log_reg(tty, b"post SENINF_208", seninf, 0x208);
    cam_log_reg(tty, b"post SENINF_324", seninf, 0x324);
    cam_log_reg(tty, b"post SENINF_3a0", seninf, 0x3a0);
    cam_log_reg(tty, b"post SENINF_360", seninf, 0x360);
    cam_log_reg(tty, b"post SENINF_364", seninf, 0x364);
    cam_log_reg(tty, b"post SENINF_378", seninf, 0x378);
    cam_log_reg(tty, b"post SENINF_388", seninf, 0x388);
    cam_log_reg(tty, b"post SENINF_390", seninf, 0x390);
    cam_log_reg(tty, b"post SENINF_3cc", seninf, 0x3cc);
    cam_log_reg(tty, b"post ANA_28", analog, 0x28);
    cam_log_reg(tty, b"post ANA_30", analog, 0x30);
    cam_log_hex(tty, b"clk ckgen3", cam_get_clk(kd_fd, 3));
    cam_log_hex(tty, b"clk camtg8", cam_get_clk(kd_fd, 8));
    cam_log_hex(tty, b"clk seninf35", cam_get_clk(kd_fd, 35));
    cam_log_hex(tty, b"clk camtg2_41", cam_get_clk(kd_fd, 41));
    cam_log_reg(tty, b"post ANA_00", analog, 0x00);
    cam_log_reg(tty, b"post ANA_20", analog, 0x20);
    cam_log_reg(tty, b"post ANA_24", analog, 0x24);
    cam_log_reg(tty, b"post ANA_4c", analog, 0x4c);
    cam_log_reg(tty, b"post ANA_50", analog, 0x50);
    cam_log_reg(tty, b"post TG_INTER", img, 0x444c);
    cam_log_reg(tty, b"post TG_MODE", img, 0x4410);
    cam_log_reg(tty, b"post TG_4424", img, 0x4424);
    cam_log_reg(tty, b"post TG_4434", img, 0x4434);
    cam_log_reg(tty, b"post TG_4438", img, 0x4438);
    cam_log_reg(tty, b"post TG_4440", img, 0x4440);
    cam_log_reg(tty, b"post TG_4448", img, 0x4448);
    cam_log_reg(tty, b"post TG_44f0", img, 0x44f0);
    cam_log_reg(tty, b"post TG_44f8", img, 0x44f8);

    // IMGO (0x15007300): 1600x1200 packed RAW10 (2000 bytes/line).
    // Stock streaming 0x7310 is 0x000107d0 (base 2000, bits[17:16]=1),
    // not the static 0x003307d0 candidate. YSIZE stays 1199 because stock
    // 0x730c=0 is the viewfinder RRZO path; a full 1200-line IMGO needs 1199.
    img.wr( 0x7300, ion.mva);
    img.wr( 0x7304, 0);
    img.wr( 0x7308, 1999);
    img.wr( 0x730c, 1199);
    img.wr( 0x7310, 0x0001_07d0);
    img.wr( 0x7314, 0x8180_8000);
    img.wr( 0x7318, 0x0055_5500);

    // Top words copied from the live stock streaming dump (rd-stream.txt):
    // EN1 0x0e0e1ff3 (v449's 0x02001001 stalled stock TG immediately),
    // EN2 0x000000ad, INT_EN 0x14280400, FMT_SEL 0x03811013, CTRL_SEL 0x0.
    // v452/v453 never wrote the CAM_CTL_FMT_SEL/SEL/PIX_ID/SRAM_CFG group:
    // stock streaming has 0x4010=0xbf2, 0x4014=0x80, 0x4018=0xd8123e6c,
    // 0x401c=0x81, 0x4058=0x10000, all written by ISP_TOP_CTRL::_config.
    // v464: zero P1_D (RAW_D) and P2 enable/format words. In v463, P1
    // DMA_ERR cleared (0x4070=0x10) and IMGO wrote 0x6c8 real bytes into our
    // ION buffer, while 0x4010/0x4014 (EN1_D/EN2_D = 0x0bf2 / 0x80) left
    // LSCI_D active at MVA 0 -> M4U fault on CAM_LSCI_1 (LARB2 port 3) and
    // ERR_P1_D (0x4074=0x40000000).
    img.wr( 0x4010, 0x0000_0000);
    img.wr( 0x4014, 0x0000_0000);
    img.wr( 0x4018, 0x0000_0000);
    img.wr( 0x401c, 0x0000_0000);
    img.wr( 0x4058, 0x0001_0000);
    // v465: IMGO-only FMT_SEL_P1 (clear two-pixel/twin bits 23 & 25 from
    // stock's 0x0381_1013 that left odd columns eo/oo at 0 in v464) and
    // CTRL_SEL_P1 pure raw bit 6 (ISP_CAM_CTL_SEL_P1_IMGO_SEL).
    img.wr( 0x4028, 0x0101_1013);
    img.wr( 0x402c, 0x0000_0000);
    img.wr( 0x4034, 0x0000_0040);
    img.wr( 0x4020, 0x1428_0400);
    // v463: IMGO-only EN1/EN2 (0x02001001 / 0x00000001, matching the
    // configpipe-true.asm decode for pure IMGO RAW10).
    img.wr( 0x4004, 0x0200_1001);
    img.wr( 0x4008, 0x0000_0001);
    // v461: stock streaming top sync/enable words (exp-stream.txt SNAP:
    // 0x4104=0x40, 0x4108=0x40, 0x410c=0x1).
    img.wr( 0x4104, 0x0000_0040);
    img.wr( 0x4108, 0x0000_0040);
    img.wr( 0x410c, 0x0000_0001);
    // v462: ISP_TOP_CTRL::_config writes 0x4170=0xf (raw path) and config
    // words 0x4024/0x403c/0x4040/0x4048; keep 0x4030=0 with P1_D/P2 off.
    img.wr( 0x4024, 0x0000_0006);
    img.wr( 0x4030, 0x0000_0000);
    img.wr( 0x403c, 0x0000_084c);
    img.wr( 0x4040, 0x0000_4020);
    img.wr( 0x4048, 0x0001_1481);
    img.wr( 0x4170, 0x0000_000f);

    cam_log_reg(tty, b"post TOP_4010", img, 0x4010);
    cam_log_reg(tty, b"post TOP_4014", img, 0x4014);
    cam_log_reg(tty, b"post TOP_4018", img, 0x4018);
    cam_log_reg(tty, b"post TOP_401c", img, 0x401c);
    cam_log_reg(tty, b"post TOP_4058", img, 0x4058);
    cam_log_reg(tty, b"post EN1", img, 0x4004);
    cam_log_reg(tty, b"post EN2", img, 0x4008);
    cam_log_reg(tty, b"post INT_EN", img, 0x4020);
    cam_log_reg(tty, b"post FMT_SEL", img, 0x4028);
    cam_log_reg(tty, b"post CTRL_SEL", img, 0x4034);
    cam_log_reg(tty, b"post TOP_4104", img, 0x4104);
    cam_log_reg(tty, b"post TOP_4108", img, 0x4108);
    cam_log_reg(tty, b"post TOP_410c", img, 0x410c);
    cam_log_reg(tty, b"post TOP_4170", img, 0x4170);
    cam_log_reg(tty, b"post TG_4420", img, 0x4420);
    cam_log_reg(tty, b"post TG_VF", img, 0x4414);
    cam_log_reg(tty, b"post STRIDE", img, 0x7310);
    cam_log_reg(tty, b"post CON", img, 0x7314);
    cam_log_reg(tty, b"post CON2", img, 0x7318);
    cam_log_reg(tty, b"post CQ0_40a0", img, 0x40a0);
    cam_log_reg(tty, b"post CQ0_40a8", img, 0x40a8);

    let mut rt = IspRtBufInfo {
        mem_id: ion.handle as u32,
        size: CAM_FRAME_BYTES as u32,
        base_v_addr_lo: ion.cpu as u32,
        base_v_addr_hi: 0,
        base_p_addr: ion.mva,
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
        ctrl: 0, // ENQUE
        buf_id: ISP_BUF_IMGO,
        data_ptr: &mut rt as *mut _,
        ex_data_ptr: 0 as *mut _,
        p_extend: 0 as *mut u8,
    };
    let rc = ioctl_ref(isp_fd, ISP_BUFFER_CTRL, &mut bc);
    cam_log_rc(tty, b"enqueue", rc);
    if rc < 0 {
        return false;
    }
    cam_log_reg(tty, b"after enq base", img, 0x7300);

    // Mark _imgo_ active in the kernel RT buffer ring. The PASS1_DON ISR
    // (ISP_DONE_Buf_Time) returns early unless ring_buf[4].active is set, and
    // the only setter is BUFFER_CTRL ctrl 5 (DMA_EN) with a 22-byte array at
    // pExtend (camera_isp.c:6188-6230, 7064-7083). Enqueue stays before the
    // VF start, when the driver takes the offline ISP_RTBC_ENQUE path that
    // writes base_pAddr to IMGO_BASE and does not require active.
    let mut active = [0u8; ISP_RT_DMA_MAX];
    active[ISP_RT_DMA_IMGO] = 1;
    let mut bd = IspBufferCtrl {
        ctrl: ISP_RT_BUF_CTRL_DMA_EN,
        buf_id: ISP_BUF_IMGO,
        data_ptr: 0 as *mut _,
        ex_data_ptr: 0 as *mut _,
        p_extend: active.as_mut_ptr(),
    };
    let rc = ioctl_ref(isp_fd, ISP_BUFFER_CTRL, &mut bd);
    cam_log_rc(tty, b"dma_en", rc);
    if rc < 0 {
        return false;
    }

    // Start TG/ISP first, then stream the sensor.
    img.or( 0x4414, 1);
    let mut ctrl = CamControl {
        invoke: 0,
        scenario: CAM_SCENARIO_CAPTURE,
        window: 0 as *mut u8,
        config: 0 as *mut u8,
    };
    let rc = ioctl_ref(kd_fd, CAM_CONTROL, &mut ctrl);
    cam_log_rc(tty, b"control", rc);
    if rc < 0 {
        return false;
    }
    cam_sensor_reg(tty, kd_fd, b"sens 0000", 0x0000);
    cam_sensor_reg(tty, kd_fd, b"sens 0001", 0x0001);
    cam_sensor_reg(tty, kd_fd, b"sens 0100", 0x0100);
    cam_sensor_reg(tty, kd_fd, b"sens 0103", 0x0103);
    cam_sensor_reg(tty, kd_fd, b"sens 0340", 0x0340);
    cam_sensor_reg(tty, kd_fd, b"sens 0341", 0x0341);
    cam_sensor_reg(tty, kd_fd, b"sens 0202", 0x0202);
    cam_sensor_reg(tty, kd_fd, b"sens 0203", 0x0203);
    cam_sensor_reg(tty, kd_fd, b"sens 3808", 0x3808);
    cam_sensor_reg(tty, kd_fd, b"sens 3809", 0x3809);
    cam_sensor_reg(tty, kd_fd, b"sens 380a", 0x380a);
    cam_sensor_reg(tty, kd_fd, b"sens 380b", 0x380b);
    // v456: verify the init-table PLL/MIPI words landed (stock init table).
    cam_sensor_reg(tty, kd_fd, b"sens 3c00", 0x3c00);
    cam_sensor_reg(tty, kd_fd, b"sens 3c01", 0x3c01);
    cam_sensor_reg(tty, kd_fd, b"sens 0404", 0x0404);
    cam_sensor_reg(tty, kd_fd, b"sens 0405", 0x0405);
    cam_sensor_reg(tty, kd_fd, b"sens 0406", 0x0406);
    cam_sensor_reg(tty, kd_fd, b"sens 0407", 0x0407);
    cam_sensor_reg(tty, kd_fd, b"sens 340f", 0x340f);
    // v459: verify the corrected init-table addresses (stock open writes
    // 0x0400=0x47, 0x3224=0x70, 0x3584=0x02 then 0x22, and 0x3500=0) plus
    // the stream-on gain writes (0xe01a/0xe01d/0xe020) and init tail 0x3904.
    cam_sensor_reg(tty, kd_fd, b"sens 0400", 0x0400);
    cam_sensor_reg(tty, kd_fd, b"sens 3224", 0x3224);
    cam_sensor_reg(tty, kd_fd, b"sens 3584", 0x3584);
    cam_sensor_reg(tty, kd_fd, b"sens 3500", 0x3500);
    cam_sensor_reg(tty, kd_fd, b"sens 3904", 0x3904);
    cam_sensor_reg(tty, kd_fd, b"sens e01a", 0xe01a);
    cam_sensor_reg(tty, kd_fd, b"sens e01d", 0xe01d);
    cam_sensor_reg(tty, kd_fd, b"sens e020", 0xe020);
    cam_log_reg(tty, b"ctl TG_INTER", img, 0x444c);
    cam_log_reg(tty, b"ctl SENINF_128", seninf, 0x128);

    let mut irq = IspWaitIrq {
        clear: 1,
        typ: 0,
        status: 0x400,
        user_number: 1,
        timeout: 1000,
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
    let rc = ioctl_ref(isp_fd, ISP_WAIT_IRQ, &mut irq);
    cam_log_rc(tty, b"wait_irq", rc);
    cam_log_hex(tty, b"irq status", irq.status);
    cam_log_hex(tty, b"irq tstamp", irq.irq_tstamp);
    cam_log_hex(tty, b"p1_st_0x404c", img.rd( 0x404c));
    cam_log_hex(tty, b"p1_st2_0x4054", img.rd( 0x4054));
    cam_log_reg(tty, b"ctl2 TG_INTER", img, 0x444c);
    cam_log_reg(tty, b"ctl2 TG_MODE", img, 0x4410);
    cam_log_reg(tty, b"ctl2 TG_VF", img, 0x4414);
    cam_log_reg(tty, b"ctl2 TG_4420", img, 0x4420);
    cam_log_reg(tty, b"ctl2 TG_4440", img, 0x4440);
    cam_log_reg(tty, b"ctl2 TG_4448", img, 0x4448);
    cam_log_reg(tty, b"ctl2 TOP_4104", img, 0x4104);
    cam_log_reg(tty, b"ctl2 TOP_4108", img, 0x4108);
    cam_log_reg(tty, b"ctl2 TOP_410c", img, 0x410c);
    cam_log_reg(tty, b"ctl2 TOP_4170", img, 0x4170);
    cam_log_reg(tty, b"ctl2 TOP_4024", img, 0x4024);
    cam_log_reg(tty, b"ctl2 TOP_4030", img, 0x4030);
    cam_log_reg(tty, b"ctl2 TOP_403c", img, 0x403c);
    cam_log_reg(tty, b"ctl2 TOP_4040", img, 0x4040);
    cam_log_reg(tty, b"ctl2 TOP_4048", img, 0x4048);
    cam_log_reg(tty, b"ctl2 TOP_4078", img, 0x4078);
    cam_log_reg(tty, b"ctl2 TOP_407c", img, 0x407c);
    cam_log_reg(tty, b"ctl2 TOP_4080", img, 0x4080);
    cam_log_reg(tty, b"ctl2 TOP_4084", img, 0x4084);
    cam_log_reg(tty, b"ctl2 TOP_4088", img, 0x4088);
    cam_log_reg(tty, b"ctl2 TOP_408c", img, 0x408c);
    cam_log_reg(tty, b"ctl2 TOP_4094", img, 0x4094);
    cam_log_reg(tty, b"ctl2 TOP_40f4", img, 0x40f4);
    cam_log_reg(tty, b"ctl2 TG_4418", img, 0x4418);
    cam_log_reg(tty, b"ctl2 TG_441c", img, 0x441c);
    cam_log_reg(tty, b"ctl2 TG_4424", img, 0x4424);
    cam_log_reg(tty, b"ctl2 TG_4434", img, 0x4434);
    cam_log_reg(tty, b"ctl2 TG_4438", img, 0x4438);
    cam_log_reg(tty, b"ctl2 TG_44f0", img, 0x44f0);
    cam_log_reg(tty, b"ctl2 TG_44f8", img, 0x44f8);
    cam_log_reg(tty, b"ctl2 SENINF_3a0", seninf, 0x3a0);
    cam_log_reg(tty, b"ctl2 SENINF_3d8", seninf, 0x3d8);
    cam_log_reg(tty, b"ctl2 SENINF_338", seninf, 0x338);
    cam_log_reg(tty, b"ctl2 SENINF_128", seninf, 0x128);
    cam_log_reg(tty, b"ctl2 CSI2_EN", seninf, 0xa00);
    cam_log_reg(tty, b"ctl2 CSI2_IRQ", seninf, 0xac8);
    cam_log_reg(tty, b"ctl2 CSI2_PKT", seninf, 0xadc);
    cam_log_reg(tty, b"ctl2 SENINF_134", seninf, 0x134);
    cam_log_reg(tty, b"ctl2 SENINF_138", seninf, 0x138);
    cam_log_reg(tty, b"ctl2 SENINF_130", seninf, 0x130);
    cam_log_reg(tty, b"ctl2 SENINF_148", seninf, 0x148);
    cam_log_reg(tty, b"ctl2 SENINF_14c", seninf, 0x14c);
    cam_log_reg(tty, b"ctl2 SENINF_150", seninf, 0x150);
    cam_log_reg(tty, b"ctl2 SENINF_154", seninf, 0x154);
    cam_log_reg(tty, b"ctl2 SENINF_3bc", seninf, 0x3bc);
    cam_log_reg(tty, b"ctl2 SENINF_3c8", seninf, 0x3c8);
    cam_log_reg(tty, b"ctl2 SENINF_3cc", seninf, 0x3cc);
    cam_log_reg(tty, b"ctl2 SENINF_3d0", seninf, 0x3d0);
    // v456: D-PHY control/status telemetry. Stock setMclk1 writes 0x204=0;
    // stock setSeninfCSI2 checks 0x344 & 0x10001 and 0x348 & 0x101 after its
    // 500us reset wait; stock streaming has 0x344=0x00410141, 0x348=0x4101,
    // 0x3b4=0x1004, 0x300/304/30c/310=0x80.
    cam_log_reg(tty, b"ctl2 SENINF_204", seninf, 0x204);
    cam_log_reg(tty, b"ctl2 SENINF_344", seninf, 0x344);
    cam_log_reg(tty, b"ctl2 SENINF_348", seninf, 0x348);
    cam_log_reg(tty, b"ctl2 SENINF_3b4", seninf, 0x3b4);
    cam_log_reg(tty, b"ctl2 SENINF_300", seninf, 0x300);
    cam_log_reg(tty, b"ctl2 SENINF_304", seninf, 0x304);
    cam_log_reg(tty, b"ctl2 SENINF_30c", seninf, 0x30c);
    cam_log_reg(tty, b"ctl2 SENINF_310", seninf, 0x310);
    // v456: compare pinctrl/IO config against the stock streaming GPIO dump
    // (stock: 0x24900000, 0x00924924, 0x007fffff, 0x007d007b, 0x007eff9f,
    // 0x00010040, 0x0000003f, 0x00000001 at +0,10,30,40,50,60,90,d0).
    // Pin 126 mode lives at +0x3f0 (pins 120..127, 4 bits each); CMMCLK0=1.
    if gpio.is_valid() {
        cam_log_reg(tty, b"ctl2 GPIO_0", gpio, 0x0);
        cam_log_reg(tty, b"ctl2 GPIO_10", gpio, 0x10);
        cam_log_reg(tty, b"ctl2 GPIO_30", gpio, 0x30);
        cam_log_reg(tty, b"ctl2 GPIO_40", gpio, 0x40);
        cam_log_reg(tty, b"ctl2 GPIO_50", gpio, 0x50);
        cam_log_reg(tty, b"ctl2 GPIO_60", gpio, 0x60);
        cam_log_reg(tty, b"ctl2 GPIO_90", gpio, 0x90);
        cam_log_reg(tty, b"ctl2 GPIO_d0", gpio, 0xd0);
    }
    // v457: real pinmux mode registers (GPIO base 0x10005000), not io_cfg_lt.
    // Pin 126 bits [27:24] must be 1 (CMMCLK0 func1) during streaming.
    if gpiom.is_valid() {
        cam_log_reg(tty, b"ctl2 GPIOM_3f0", gpiom, 0x3f0);
        cam_log_reg(tty, b"ctl2 GPIOM_330", gpiom, 0x330);
    }
    cam_log_reg(tty, b"ctl2 IMG_CG", img, 0x0000);
    cam_log_reg(tty, b"post enq fbc", img, 0x40f0);
    if rc < 0 {
        // Under _rtbc_use_cq0c_ BUFFER_CTRL IS_RDY reports ready only when
        // IMGO FBC_CNT != 0 (camera_isp.c:5996); with FBC left off it always
        // returns 1, so poll the raw PASS1_DON status bit instead.
        let mut seen = 0u32;
        let mut tries = 0u32;
        while tries < 100 {
            sleep_ms(20);
            let v = img.rd( 0x404c);
            if v & 0x400 != 0 {
                seen = v;
                break;
            }
            tries += 1;
        }
        cam_log_hex(tty, b"poll p1_0x4c", seen);
        cam_log_hex(tty, b"poll p1_0x54", img.rd( 0x4054));
        cam_log_reg(tty, b"poll TG_INTER", img, 0x444c);
        cam_log_reg(tty, b"poll SENINF_3a0", seninf, 0x3a0);
    }

    let mut dq = IspDequeBuf {
        count: 0,
        sof_cnt: 0,
        img_cnt: 0,
        pad0: 0,
        data: rt,
    };
    let mut bc = IspBufferCtrl {
        ctrl: 3, // DEQUE
        buf_id: ISP_BUF_IMGO,
        data_ptr: 0 as *mut _,
        ex_data_ptr: 0 as *mut _,
        p_extend: &mut dq as *mut _ as *mut u8,
    };
    let rc = ioctl_ref(isp_fd, ISP_BUFFER_CTRL, &mut bc);
    cam_log_rc(tty, b"dequeue", rc);
    cam_log_hex(tty, b"dq count", dq.count);
    cam_log_hex(tty, b"dq img_cnt", dq.img_cnt);
    cam_log_hex(tty, b"dq size", dq.data.size);
    cam_log_hex(tty, b"dq ts_s", dq.data.time_stamp_s);
    cam_log_hex(tty, b"dq ts_us", dq.data.time_stamp_us);
    rc == 0 && dq.count != 0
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
    write_fd(fd, &b);
}

fn cam_unpack_row(frame: &[u8], y: usize, out: &mut [u16]) {
    let row_off = y * CAM_STRIDE;
    let mut x = 0usize;
    while x < CAM_IMG_W {
        let g = row_off + (x / 4) * 5;
        let b0 = frame[g] as u16;
        let b1 = frame[g + 1] as u16;
        let b2 = frame[g + 2] as u16;
        let b3 = frame[g + 3] as u16;
        let b4 = frame[g + 4] as u16;
        if CAM_UNPACK_MODE.load(core::sync::atomic::Ordering::Relaxed) == 1 {
            // Candidate B: dense little-endian 40-bit stream.
            let w = (b0 as u64)
                | ((b1 as u64) << 8)
                | ((b2 as u64) << 16)
                | ((b3 as u64) << 24)
                | ((b4 as u64) << 32);
            out[x] = (w & 0x3ff) as u16;
            out[x + 1] = ((w >> 10) & 0x3ff) as u16;
            out[x + 2] = ((w >> 20) & 0x3ff) as u16;
            out[x + 3] = ((w >> 30) & 0x3ff) as u16;
        } else {
            // Candidate A: MIPI CSI-2 RAW10 byte order.
            out[x] = (b0 << 2) | (b4 & 3);
            out[x + 1] = (b1 << 2) | ((b4 >> 2) & 3);
            out[x + 2] = (b2 << 2) | ((b4 >> 4) & 3);
            out[x + 3] = (b3 << 2) | ((b4 >> 6) & 3);
        }
        x += 4;
    }
}

fn cam_fill_row(frame: &[u8], y: usize, rows: &mut [[u16; CAM_IMG_W]; 3], out_row: &mut [u8; FILTERED_ROW]) {
    let yp = if y == 0 { 0 } else { y - 1 };
    let yn = if y + 1 >= CAM_IMG_H {
        CAM_IMG_H - 1
    } else {
        y + 1
    };
    cam_unpack_row(frame, yp, &mut rows[0]);
    cam_unpack_row(frame, y, &mut rows[1]);
    cam_unpack_row(frame, yn, &mut rows[2]);
    let c0 = &rows[0];
    let c1 = &rows[1];
    let c2 = &rows[2];
    out_row[0] = 0; // PNG filter type 0 (None)
    let out = &mut out_row[1..];
    let even_y = (y & 1) == 0;
    let mut x = 0usize;
    while x < CAM_IMG_W {
        let xl = if x == 0 { 0 } else { x - 1 };
        let xr = if x + 1 >= CAM_IMG_W {
            CAM_IMG_W - 1
        } else {
            x + 1
        };
        let even_x = (x & 1) == 0;
        let rr: u32;
        let gg: u32;
        let bb: u32;
        if even_y && even_x {
            // R site: R=self, G=4-neighbour, B=4 diagonal.
            rr = c1[x] as u32;
            gg = (c1[xl] as u32 + c1[xr] as u32 + c0[x] as u32 + c2[x] as u32) / 4;
            bb = (c0[xl] as u32 + c0[xr] as u32 + c2[xl] as u32 + c2[xr] as u32) / 4;
        } else if even_y && !even_x {
            // Gr site: G=self, R=horizontal, B=vertical.
            gg = c1[x] as u32;
            rr = (c1[xl] as u32 + c1[xr] as u32) / 2;
            bb = (c0[x] as u32 + c2[x] as u32) / 2;
        } else if !even_y && even_x {
            // Gb site: G=self, R=vertical, B=horizontal.
            gg = c1[x] as u32;
            rr = (c0[x] as u32 + c2[x] as u32) / 2;
            bb = (c1[xl] as u32 + c1[xr] as u32) / 2;
        } else {
            // B site: B=self, G=4-neighbour, R=4 diagonal.
            bb = c1[x] as u32;
            gg = (c1[xl] as u32 + c1[xr] as u32 + c0[x] as u32 + c2[x] as u32) / 4;
            rr = (c0[xl] as u32 + c0[xr] as u32 + c2[xl] as u32 + c2[xr] as u32) / 4;
        }
        // 10-bit samples -> 8-bit RGB (1023 >> 2 == 255).
        let p = x * 3;
        out[p] = (rr >> 2) as u8;
        out[p + 1] = (gg >> 2) as u8;
        out[p + 2] = (bb >> 2) as u8;
        x += 1;
    }
}

fn cam_diag_unpack(frame: &[u8], y: usize, mode: u32, out: &mut [u16]) {
    let saved = CAM_UNPACK_MODE.swap(mode, core::sync::atomic::Ordering::Relaxed);
    cam_unpack_row(frame, y, out);
    CAM_UNPACK_MODE.store(saved, core::sync::atomic::Ordering::Relaxed);
}

fn cam_diag_raw5(tty: isize, name: &[u8], b: &[u8; 5]) {
    let hex = b"0123456789abcdef";
    write_fd(tty, b"cam: ");
    write_fd(tty, name);
    write_fd(tty, b"=");
    let mut i = 0usize;
    while i < 5 {
        let hi = hex[(b[i] >> 4) as usize];
        let lo = hex[(b[i] & 0xf) as usize];
        write_fd(tty, &[hi, lo]);
        if i + 1 < 5 {
            write_fd(tty, b" ");
        }
        i += 1;
    }
    write_fd(tty, b"\n");
}

fn cam_diag_px4(tty: isize, name: &[u8], px: &[u16; 4]) {
    write_fd(tty, b"cam: ");
    write_fd(tty, name);
    write_fd(tty, b"=");
    let mut i = 0usize;
    while i < 4 {
        write_dec(tty, px[i] as u64);
        if i + 1 < 4 {
            write_fd(tty, b",");
        }
        i += 1;
    }
    write_fd(tty, b"\n");
}

// Compact on-device stats so the serial log alone can answer the RAW10
// packing (candidate A vs B) and RAW_R parity questions without pulling the
// 5.76 MB PNG over the slow console link.
fn cam_frame_diag(tty: isize, frame: &[u8]) {
    let n = (CAM_STRIDE * CAM_IMG_H).min(frame.len());
    let mut nz = 0u32;
    let mut i = 0usize;
    while i < n {
        if frame[i] != 0 {
            nz += 1;
        }
        i += 1;
    }
    cam_log_hex(tty, b"diag nonzero", nz);

    let mut raw = [0u8; 5];
    let mut k = 0usize;
    while k < 5 {
        raw[k] = frame[k];
        k += 1;
    }
    cam_diag_raw5(tty, b"diag raw0", &raw);

    let mut rows = CAM_ROWS.borrow_mut();
    let mut px = [0u16; 4];
    cam_diag_unpack(frame, 0, 0, &mut rows[0]);
    px.copy_from_slice(&rows[0][..4]);
    cam_diag_px4(tty, b"diag A0-3", &px);
    cam_diag_unpack(frame, 0, 1, &mut rows[0]);
    px.copy_from_slice(&rows[0][..4]);
    cam_diag_px4(tty, b"diag B0-3", &px);

    // Parity-class means over the centre 256x256 window, active unpack mode.
    // idx: 0=ee, 1=eo, 2=oe, 3=oo (bit1 row parity, bit0 col parity).
    let mut sum = [0u64; 4];
    let mut cnt = [0u64; 4];
    let mut y = 600usize;
    while y < 856 {
        cam_diag_unpack(frame, y, CAM_UNPACK_MODE.load(core::sync::atomic::Ordering::Relaxed), &mut rows[0]);
        let mut x = 800usize;
        while x < 1056 {
            let idx = ((y & 1) << 1) | (x & 1);
            sum[idx] += rows[0][x] as u64;
            cnt[idx] += 1;
            x += 1;
        }
        y += 1;
    }
    let names: [&[u8]; 4] = [b"diag par ee", b"diag par eo", b"diag par oe", b"diag par oo"];
    let mut j = 0usize;
    while j < 4 {
        let avg = if cnt[j] != 0 { sum[j] / cnt[j] } else { 0 };
        cam_log_hex(tty, names[j], avg as u32);
        j += 1;
    }

    // Mean absolute horizontal neighbour difference for rows 600..607 under
    // each candidate: the correct packing is spatially coherent and much lower.
    let mut mode = 0u32;
    while mode < 2 {
        let mut total = 0u64;
        let mut pairs = 0u64;
        let mut yy = 600usize;
        while yy < 608 {
            cam_diag_unpack(frame, yy, mode, &mut rows[0]);
            let mut x = 0usize;
            while x + 1 < CAM_IMG_W {
                let a = rows[0][x] as i64;
                let b = rows[0][x + 1] as i64;
                let d = a - b;
                total += d.abs() as u64;
                pairs += 1;
                x += 1;
            }
            yy += 1;
        }
        let avg = if pairs != 0 { total / pairs } else { 0 };
        cam_log_hex(
            tty,
            if mode == 0 { b"diag A adjdiff" } else { b"diag B adjdiff" },
            avg as u32,
        );
        mode += 1;
    }
}

fn cam_save_png(tty: isize, frame: &[u8]) -> bool {
    let fd = open(CAM_PNG_PATH, O_WRONLY | O_CREAT | O_TRUNC, 0o644);
    if fd < 0 {
        cam_log_rc(tty, b"open png", fd);
        return false;
    }
    let mut ok = true;
    let sig = [137u8, 80, 78, 71, 13, 10, 26, 10];
    if write_fd(fd, &sig) != sig.len() as isize {
        ok = false;
    }
    // IHDR: width 1600, height 1200, 8-bit RGB, no interlace.
    let mut ihdr_crc = 0xffff_ffffu32;
    if ok {
        cam_put_be32(fd, 13);
        if write_fd(fd, b"IHDR") != 4 {
            ok = false;
        }
        ihdr_crc = cam_crc(ihdr_crc, b"IHDR");
        let ihdr: [u8; 13] = [
            (CAM_IMG_W >> 24) as u8,
            (CAM_IMG_W >> 16) as u8,
            (CAM_IMG_W >> 8) as u8,
            CAM_IMG_W as u8,
            (CAM_IMG_H >> 24) as u8,
            (CAM_IMG_H >> 16) as u8,
            (CAM_IMG_H >> 8) as u8,
            CAM_IMG_H as u8,
            8,
            2, // truecolor RGB
            0,
            0,
            0,
        ];
        if write_fd(fd, &ihdr) != ihdr.len() as isize {
            ok = false;
        }
        ihdr_crc = cam_crc(ihdr_crc, &ihdr);
        cam_put_be32(fd, ihdr_crc ^ 0xffff_ffff);
    }
    // IDAT: zlib stream of stored deflate blocks, max 13 rows per block.
    const ROWS_PER_BLOCK: usize = 13;
    const BLOCKS: usize = (CAM_IMG_H + ROWS_PER_BLOCK - 1) / ROWS_PER_BLOCK;
    const RAW_BYTES: usize = CAM_IMG_H * FILTERED_ROW;
    const ZLIB_LEN: usize = 2 + RAW_BYTES + BLOCKS * 5 + 4;
    let mut idat_crc = 0xffff_ffffu32;
    if ok {
        cam_put_be32(fd, ZLIB_LEN as u32);
        if write_fd(fd, b"IDAT") != 4 {
            ok = false;
        }
        idat_crc = cam_crc(idat_crc, b"IDAT");
        let zh = [0x78u8, 0x01];
        if write_fd(fd, &zh) != 2 {
            ok = false;
        }
        idat_crc = cam_crc(idat_crc, &zh);
    }
    let mut rows = CAM_ROWS.borrow_mut();
    let mut rowbuf = CAM_PNG_ROW.borrow_mut();
    let mut ad_s1 = 1u32;
    let mut ad_s2 = 0u32;
    let mut y = 0usize;
    while ok && y < CAM_IMG_H {
        let nrows = if y + ROWS_PER_BLOCK <= CAM_IMG_H {
            ROWS_PER_BLOCK
        } else {
            CAM_IMG_H - y
        };
        let blen = nrows * FILTERED_ROW;
        let final_bit: u8 = if y + nrows >= CAM_IMG_H { 1 } else { 0 };
        let hdr = [
            final_bit,
            (blen & 0xff) as u8,
            ((blen >> 8) & 0xff) as u8,
            (!blen & 0xff) as u8,
            ((!blen >> 8) & 0xff) as u8,
        ];
        if write_fd(fd, &hdr) != hdr.len() as isize {
            ok = false;
            break;
        }
        idat_crc = cam_crc(idat_crc, &hdr);
        let mut r = 0usize;
        while r < nrows {
            cam_fill_row(frame, y + r, &mut *rows, &mut *rowbuf);
            let slice = &rowbuf[..FILTERED_ROW];
            if write_fd(fd, slice) != slice.len() as isize {
                ok = false;
                break;
            }
            idat_crc = cam_crc(idat_crc, slice);
            cam_adler(&mut ad_s1, &mut ad_s2, slice);
            r += 1;
        }
        y += nrows;
    }
    if ok {
        let adler = (ad_s2 << 16) | ad_s1;
        let ab = [
            (adler >> 24) as u8,
            (adler >> 16) as u8,
            (adler >> 8) as u8,
            adler as u8,
        ];
        if write_fd(fd, &ab) != 4 {
            ok = false;
        }
        idat_crc = cam_crc(idat_crc, &ab);
        cam_put_be32(fd, idat_crc ^ 0xffff_ffff);
        // IEND: zero length, type IEND, CRC 0xAE426082.
        let iend = [0u8, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82];
        if write_fd(fd, &iend) != iend.len() as isize {
            ok = false;
        }
    }
    close_fd(fd);
    sync_fs();
    if ok {
        cam_log(tty, b"png saved");
        cam_log_hex(tty, b"png bytes", (57 + ZLIB_LEN) as u32);
    } else {
        cam_log(tty, b"png write failed");
    }
    ok
}

fn cam_sensor_power_off(tty: isize, kd_fd: isize) {
    // Stop sensor streaming first (writes 0x0100 = 0 through the c2599
    // feature_control suspend case). CAM_CLOSE -> sensor close() is a no-op
    // in the c2599 driver and only powers the rails down afterwards.
    let mut w = 0u32;
    let rc = cam_feature_word(kd_fd, CAM_SUSPEND, &mut w);
    cam_log_rc(tty, b"sensor stop", rc);
    let _ = cam_feature_word(kd_fd, CAM_CLOSE, &mut w);
    let _ = cam_mclk(kd_fd, 0);
}

#[allow(dead_code)]
fn cam_capture(tty: isize) {
    // v465: Candidate B (dense LE 40-bit) proven on v464 (~4x lower adjdiff).
    cam_capture_mode(tty, 1);
}

const CAM_MODE_NV: &[u8] = b"/mnt/vendor/nvdata/vortex/cam-mode\0";
const CAM_MODE_TMP: &[u8] = b"/data/local/tmp/vx-cam-mode\0";

fn cam_mode_is_smooth() -> bool {
    let mut buf = [0u8; 16];
    let mut n = read_file_bytes(CAM_MODE_NV, &mut buf);
    if n == 0 {
        n = read_file_bytes(CAM_MODE_TMP, &mut buf);
    }
    n >= 6 && &buf[..6] == b"smooth"
}

fn cam_mode_cmd(tty: isize, arg: &[u8]) {
    if arg == b"quality" || arg == b"smooth" {
        mkdir(b"/mnt/vendor/nvdata/vortex\0");
        mkdir(b"/data/local\0");
        mkdir(b"/data/local/tmp\0");
        let val: &[u8] = if arg == b"smooth" {
            b"smooth\n"
        } else {
            b"quality\n"
        };
        let _ = write_file_create(CAM_MODE_NV, val);
        let _ = write_file_create(CAM_MODE_TMP, val);
    }
    {
        if cam_mode_is_smooth() {
            write_fd(tty, b"cam: mode smooth\n");
        } else {
            write_fd(tty, b"cam: mode quality\n");
        }
    }
}

#[allow(dead_code)]
fn cam_fps(tty: isize) {
    cam_fps_mode(tty, b"");
}

fn cam_fps_mode(tty: isize, arg: &[u8]) {
    let smooth = if arg == b"smooth" {
        true
    } else if arg == b"quality" {
        false
    } else {
        cam_mode_is_smooth()
    };
    if smooth {
        cam_fps_test(tty, CAM_SCENARIO_HS_VIDEO, CAM_SMOOTH_W, CAM_SMOOTH_H, 10, &[]);
    } else {
        cam_fps_test(tty, CAM_SCENARIO_VIDEO, CAM_IMG_W as u32, CAM_IMG_H as u32, 10, &[]);
    }
}

fn cam_fps_test(
    tty: isize,
    scenario: u32,
    w_in: u32,
    h_in: u32,
    secs_in: u32,
    regs: &[(u32, u32)],
) {
    let w = w_in.clamp(16, 1600);
    let h = h_in.clamp(16, 1200);
    let secs = secs_in.clamp(1, 20);
    let stride = (((w * 10 + 7) / 8) + 3) & !3;
    let frame_bytes = stride * h;
    {
        write_fd(tty, b"cam: fps start sc=");
        write_dec(tty, scenario as u64);
        write_fd(tty, b" ");
        write_dec(tty, w as u64);
        write_fd(tty, b"x");
        write_dec(tty, h as u64);
        write_fd(tty, b" ");
        write_dec(tty, secs as u64);
        write_fd(tty, b"s regs=");
        write_dec(tty, regs.len() as u64);
        write_fd(tty, b"\n");
        let isp_fd = open(b"/dev/camera-isp\0", O_RDWR, 0);
        if isp_fd < 0 {
            cam_log_rc(tty, b"open camera-isp", isp_fd);
            return;
        }
        let mut rc = ioctl_noarg(isp_fd, ISP_RESET_CAM_P1);
        cam_log_rc(tty, b"reset_p1", rc);
        rc = ioctl_noarg(isp_fd, ISP_RESET_BUF);
        cam_log_rc(tty, b"reset_buf", rc);

        let mut img = MmioRegion::map(tty, b"mmap imgsys", isp_fd, 0x15000, IMGSYS_LEN);
        let mut seninf = MmioRegion::map(tty, b"mmap seninf", isp_fd, 0x15008, SENINF_LEN);
        let mut analog = MmioRegion::map(tty, b"mmap analog", isp_fd, 0x11c10, ANALOG_LEN);
        let mut gpio = MmioRegion::map(tty, b"mmap gpio", isp_fd, 0x10002, GPIO_LEN);
        let mut gpiom = MmioRegion::map(tty, b"mmap gpiom", isp_fd, 0x10005, GPIO_LEN);
        let maps_ok = img.is_valid() && seninf.is_valid() && analog.is_valid() && gpiom.is_valid();

        let mut ion = CamIon {
            ok: false,
            fd: -1,
            handle: -1,
            buf_fd: -1,
            cpu: 0,
            mva: 0,
            len: 0,
        };
        let mut kd_fd = -1isize;
        let mut mclk_on = false;
        let mut sensor_opened = false;

        if maps_ok {
            cam_m4u_enable_imgo(tty);
            ion = cam_ion_alloc(tty);
        } else {
            cam_log(tty, b"mmap failed");
        }

        if ion.ok {
            kd_fd = open(b"/dev/kd_camera_hw\0", O_RDWR, 0);
            if kd_fd < 0 {
                cam_log_rc(tty, b"open kd_camera_hw", kd_fd);
            } else {
                let mut wdrv = 0u32;
                let rc = cam_mclk(kd_fd, 1);
                cam_log_rc(tty, b"mclk_on", rc);
                if rc >= 0 {
                    mclk_on = true;
                    if gpiom.is_valid() {
                        cam_gpiom_force_mclk(tty, gpiom);
                    }
                    let rc = cam_feature_word(kd_fd, CAM_SET_DRIVER, &mut wdrv);
                    cam_log_rc(tty, b"set_driver", rc);
                    if rc >= 0 && wdrv < 0x8000_0000 {
                        let rc = cam_feature_word(kd_fd, CAM_OPEN, &mut wdrv);
                        cam_log_rc(tty, b"open_sensor", rc);
                        if rc >= 0 {
                            sensor_opened = true;
                        }
                    }
                }
            }
        }

        if sensor_opened {
            let img_p = img;
            let seninf_p = seninf;
            let analog_p = analog;
            cam_program_frontend_wh(seninf_p, analog_p, img_p, w, h);

            img_p.wr( 0x7300, ion.mva);
            img_p.wr( 0x7304, 0);
            img_p.wr( 0x7308, stride - 1);
            img_p.wr( 0x730c, h - 1);
            img_p.wr( 0x7310, 0x0001_0000 | stride);
            img_p.wr( 0x7314, 0x8180_8000);
            img_p.wr( 0x7318, 0x0055_5500);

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

            let mut rt = IspRtBufInfo {
                mem_id: ion.handle as u32,
                size: frame_bytes,
                base_v_addr_lo: ion.cpu as u32,
                base_v_addr_hi: 0,
                base_p_addr: ion.mva,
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
                ex_data_ptr: 0 as *mut _,
                p_extend: 0 as *mut u8,
            };
            let enq_rc = ioctl_ref(isp_fd, ISP_BUFFER_CTRL, &mut bc);
            cam_log_rc(tty, b"enqueue", enq_rc);
            if enq_rc >= 0 {
                let mut active = [0u8; ISP_RT_DMA_MAX];
                active[ISP_RT_DMA_IMGO] = 1;
                let mut bd = IspBufferCtrl {
                    ctrl: ISP_RT_BUF_CTRL_DMA_EN,
                    buf_id: ISP_BUF_IMGO,
                    data_ptr: 0 as *mut _,
                    ex_data_ptr: 0 as *mut _,
                    p_extend: active.as_mut_ptr(),
                };
                let dma_rc = ioctl_ref(isp_fd, ISP_BUFFER_CTRL, &mut bd);
                cam_log_rc(tty, b"dma_en", dma_rc);
                if dma_rc >= 0 {
                    img_p.or( 0x4414, 1);
                    let ctrl_rc = if regs.is_empty() {
                        let mut ctrl = CamControl {
                            invoke: 0,
                            scenario,
                            window: 0 as *mut u8,
                            config: 0 as *mut u8,
                        };
                        ioctl_ref(kd_fd, CAM_CONTROL, &mut ctrl)
                    } else {
                        let mut i = 0usize;
                        let mut last = 0isize;
                        while i < regs.len() {
                            let (addr, val) = regs[i];
                            last = cam_sens_wr(kd_fd, addr, val);
                            write_fd(tty, b"cam: wr ");
                            write_hex16(tty, addr);
                            write_fd(tty, b"=");
                            write_hex8(tty, val);
                            if last < 0 {
                                write_fd(tty, b" ERR\n");
                            } else {
                                write_fd(tty, b"\n");
                            }
                            i += 1;
                        }
                        // Bypass CAM_CONTROL so c2599 set_shutter() cannot
                        // clobber custom 0x0340/0x0341/0x0202/0x0203 timing.
                        let _ = cam_sens_wr(kd_fd, 0x0100, 1);
                        cam_sleep_us(10_000);
                        let _ = cam_sens_wr(kd_fd, 0xe01a, 0x50);
                        let _ = cam_sens_wr(kd_fd, 0xe01d, 0x44);
                        let _ = cam_sens_wr(kd_fd, 0xe020, 0x9f);
                        let _ = cam_sens_wr(kd_fd, 0x340f, 0x13);
                        cam_sleep_us(2_000);
                        last
                    };
                    cam_log_rc(tty, b"control", ctrl_rc);
                    if ctrl_rc >= 0 {
                        let t0 = now_ms();
                        let target_ms = secs as i64 * 1000;
                        let mut frames = 0u32;
                        let mut timeouts = 0u32;
                        let mut consec_to = 0u32;
                        while now_ms() - t0 < target_ms {
                            let mut irq = IspWaitIrq {
                                clear: 1,
                                typ: 0,
                                status: 0x400,
                                user_number: 1,
                                timeout: 1000,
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
                            let wrc = ioctl_ref(isp_fd, ISP_WAIT_IRQ, &mut irq);
                            if wrc == 0 {
                                frames += 1;
                                consec_to = 0;
                            } else {
                                timeouts += 1;
                                consec_to += 1;
                                if consec_to >= 3 {
                                    break;
                                }
                            }
                        }
                        let elapsed = (now_ms() - t0).max(1) as u32;
                        let fps_x10 = (frames as u64 * 10_000 / elapsed as u64) as u32;
                        cam_log_hex(tty, b"fps frames", frames);
                        cam_log_hex(tty, b"fps ms", elapsed);
                        cam_log_hex(tty, b"fps x10", fps_x10);
                        cam_log_hex(tty, b"fps timeouts", timeouts);
                        cam_log_reg(tty, b"fps SENINF_130", seninf_p, 0x130);
                        cam_log_reg(tty, b"fps SENINF_134", seninf_p, 0x134);
                        cam_log_reg(tty, b"fps SENINF_138", seninf_p, 0x138);
                        cam_log_reg(tty, b"fps TG_INTER", img_p, 0x444c);
                        cam_log_reg(tty, b"fps TG_4440", img_p, 0x4440);
                        cam_log_reg(tty, b"fps TG_4448", img_p, 0x4448);
                        write_fd(tty, b"cam: fps_dec w=");
                        write_dec(tty, w as u64);
                        write_fd(tty, b" h=");
                        write_dec(tty, h as u64);
                        write_fd(tty, b" frames=");
                        write_dec(tty, frames as u64);
                        write_fd(tty, b" ms=");
                        write_dec(tty, elapsed as u64);
                        write_fd(tty, b" fps_x10=");
                        write_dec(tty, fps_x10 as u64);
                        write_fd(tty, b" to=");
                        write_dec(tty, timeouts as u64);
                        write_fd(tty, b"\n");
                    }
                    img_p.and( 0x4414, !1);
                }
            }
            cam_sensor_power_off(tty, kd_fd);
            close_fd(kd_fd);
            cam_log(tty, b"sensor off");
        } else if kd_fd >= 0 {
            if mclk_on {
                let _ = cam_mclk(kd_fd, 0);
            }
            close_fd(kd_fd);
        }

        cam_ion_release(ion);
        analog.unmap();
        gpiom.unmap();
        gpio.unmap();
        seninf.unmap();
        img.unmap();
        close_fd(isp_fd);
        cam_log(tty, b"fps done");
    }
}

fn cam_capture_mode(tty: isize, mode: u32) {
    CAM_UNPACK_MODE.store(mode, core::sync::atomic::Ordering::Relaxed);
    cam_capture_run(tty);
}

fn cam_capture_run(tty: isize) {
    {
        cam_log(tty, if CAM_UNPACK_MODE.load(core::sync::atomic::Ordering::Relaxed) == 1 {
            b"capture start (B)"
        } else {
            b"capture start (A)"
        });
        let isp_fd = open(b"/dev/camera-isp\0", O_RDWR, 0);
        if isp_fd < 0 {
            cam_log_rc(tty, b"open camera-isp", isp_fd);
            return;
        }
        let mut rc = ioctl_noarg(isp_fd, ISP_RESET_CAM_P1);
        cam_log_rc(tty, b"reset_p1", rc);
        rc = ioctl_noarg(isp_fd, ISP_RESET_BUF);
        cam_log_rc(tty, b"reset_buf", rc);

        let mut img = MmioRegion::map(tty, b"mmap imgsys", isp_fd, 0x15000, IMGSYS_LEN);
        let mut seninf = MmioRegion::map(tty, b"mmap seninf", isp_fd, 0x15008, SENINF_LEN);
        let mut analog = MmioRegion::map(tty, b"mmap analog", isp_fd, 0x11c10, ANALOG_LEN);
        let mut gpio = MmioRegion::map(tty, b"mmap gpio", isp_fd, 0x10002, GPIO_LEN);
        let mut gpiom = MmioRegion::map(tty, b"mmap gpiom", isp_fd, 0x10005, GPIO_LEN);
        let maps_ok = img.is_valid() && seninf.is_valid() && analog.is_valid() && gpiom.is_valid();

        let mut ion = CamIon {
            ok: false,
            fd: -1,
            handle: -1,
            buf_fd: -1,
            cpu: 0,
            mva: 0,
            len: 0,
        };
        let mut kd_fd = -1isize;
        let mut mclk_on = false;
        let mut sensor_opened = false;
        let mut frame_ok = false;

        if maps_ok {
            cam_m4u_enable_imgo(tty);
            if img.is_valid() {
                // LARB2 is at 0x15001000 (DT smi_larb2@15001000); port 0
                // non-secure CON is +0x380 -> offset 0x1380 in this map.
                cam_log_reg(tty, b"larb2_1380", img, 0x1380);
            }
            ion = cam_ion_alloc(tty);
        } else {
            cam_log(tty, b"mmap failed");
        }

        if ion.ok {
            kd_fd = open(b"/dev/kd_camera_hw\0", O_RDWR, 0);
            if kd_fd < 0 {
                cam_log_rc(tty, b"open kd_camera_hw", kd_fd);
            } else {
                let mut w = 0u32;
                // MCLK must be running before SET_DRIVER's liveness check:
                // imgsensor_check_is_alive reads the sensor ID before userspace
                // would otherwise reach SET_MCLK_PLL.
                let rc = cam_mclk(kd_fd, 1);
                cam_log_rc(tty, b"mclk_on", rc);
                if rc >= 0 {
                    mclk_on = true;
                    if gpiom.is_valid() {
                        cam_gpiom_force_mclk(tty, gpiom);
                    }
                    let rc = cam_feature_word(kd_fd, CAM_SET_DRIVER, &mut w);
                    cam_log_rc(tty, b"set_driver", rc);
                    if rc >= 0 && w < 0x8000_0000 {
                        let rc = cam_feature_word(kd_fd, CAM_OPEN, &mut w);
                        cam_log_rc(tty, b"open_sensor", rc);
                        if rc >= 0 {
                            sensor_opened = true;
                        }
                    }
                }
            }
        }

        if sensor_opened {
            frame_ok = cam_capture_hw(
                tty,
                isp_fd,
                kd_fd,
                img,
                seninf,
                analog,
                gpio,
                gpiom,
                &ion,
            );
            // Stop TG/ISP before cutting sensor power.
            if img.is_valid() {
                img.and( 0x4414, !1);
            }
            cam_sensor_power_off(tty, kd_fd);
            close_fd(kd_fd);
            cam_log(tty, b"sensor off");
        } else if kd_fd >= 0 {
            if mclk_on {
                let _ = cam_mclk(kd_fd, 0);
            }
            close_fd(kd_fd);
        }

        if frame_ok && ion.ok {
            let frame = unsafe { core::slice::from_raw_parts(ion.cpu as *const u8, CAM_ALLOC_BYTES) };
            cam_frame_diag(tty, frame);
            cam_save_png(tty, frame);
        } else {
            cam_log(tty, b"capture failed");
        }

        cam_ion_release(ion);
        analog.unmap();
        gpiom.unmap();
        gpio.unmap();
        seninf.unmap();
        img.unmap();
        close_fd(isp_fd);
        cam_log(tty, b"capture done");
    }
}
