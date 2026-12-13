#![allow(non_camel_case_types)]

use super::gpu_surface::{GpuVideoRing, SAMPLE_H, SAMPLE_W, egl_get_proc_address};
use anyhow::{Result, anyhow};
use libloading::Library;
use parking_lot::{Condvar, Mutex};
use rune::NativeSurface;
use rune::native_surface::{ByteFrame, ColorInfo, Format};
use std::error::Error;
use std::ffi::{CStr, CString, c_char, c_int, c_ulong, c_void};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

type mpv_handle = c_void;
type mpv_render_context = c_void;

#[repr(C)]
struct mpv_render_param {
    kind: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct mpv_opengl_init_params {
    get_proc_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
struct mpv_opengl_drm_params_v2 {
    fd: c_int,
    crtc_id: c_int,
    connector_id: c_int,
    atomic_request_ptr: *mut *mut c_void,
    render_fd: c_int,
}

#[repr(C)]
struct mpv_opengl_fbo {
    fbo: c_int,
    w: c_int,
    h: c_int,
    internal_format: c_int,
}

#[repr(C)]
struct mpv_event {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct mpv_event_property {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct mpv_event_end_file {
    reason: c_int,
    error: c_int,
}

const MPV_FORMAT_STRING: c_int = 1;
const MPV_FORMAT_FLAG: c_int = 3;
const MPV_FORMAT_DOUBLE: c_int = 5;
const MPV_FORMAT_NODE: c_int = 6;
const MPV_FORMAT_NODE_ARRAY: c_int = 7;
const MPV_FORMAT_NODE_MAP: c_int = 8;

#[repr(C)]
struct Node {
    value: NodeValue,
    format: c_int,
}

#[repr(C)]
union NodeValue {
    number: f64,
    integer: i64,
    list: *const NodeList,
}

#[repr(C)]
struct NodeList {
    num: c_int,
    values: *const Node,
    keys: *const *const c_char,
}

impl Node {
    unsafe fn entries(&self, format: c_int) -> Option<(&NodeList, &[Node])> {
        if self.format != format {
            return None;
        }
        let list = unsafe { self.value.list.as_ref()? };
        let values = if list.num <= 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(list.values, list.num as usize) }
        };
        Some((list, values))
    }

    unsafe fn field(&self, key: &[u8]) -> Option<&Node> {
        let (list, values) = unsafe { self.entries(MPV_FORMAT_NODE_MAP)? };
        values.iter().enumerate().find_map(|(i, value)| {
            let name = unsafe { CStr::from_ptr(*list.keys.add(i)) };
            (name.to_bytes() == key).then_some(value)
        })
    }

    fn number(&self) -> Option<f64> {
        (self.format == MPV_FORMAT_DOUBLE).then(|| unsafe { self.value.number })
    }

    unsafe fn cache_state(&self) -> Option<PropValue> {
        let ranges = unsafe { self.field(b"seekable-ranges")? };
        let (_, ranges) = unsafe { ranges.entries(MPV_FORMAT_NODE_ARRAY)? };
        let ranges = ranges
            .iter()
            .filter_map(|entry| {
                let start = unsafe { entry.field(b"start")? }.number()?;
                let end = unsafe { entry.field(b"end")? }.number()?;
                (start.is_finite() && end.is_finite() && end > start).then_some((start, end))
            })
            .collect();
        Some(PropValue::Cache { ranges })
    }
}

const EV_SHUTDOWN: c_int = 1;
const EV_END_FILE: c_int = 7;
const EV_FILE_LOADED: c_int = 8;
const EV_PLAYBACK_RESTART: c_int = 21;
const EV_PROPERTY_CHANGE: c_int = 22;

const RP_API_TYPE: c_int = 1;
const RP_OPENGL_INIT_PARAMS: c_int = 2;
const RP_OPENGL_FBO: c_int = 3;
const RP_FLIP_Y: c_int = 4;
const RP_NEXT_FRAME_INFO: c_int = 11;
const RP_BLOCK_FOR_TARGET_TIME: c_int = 12;
const RP_DRM_DISPLAY_V2: c_int = 16;
const RP_SW_SIZE: c_int = 17;
const RP_SW_FORMAT: c_int = 18;
const RP_SW_STRIDE: c_int = 19;
const RP_SW_POINTER: c_int = 20;

const RENDER_UPDATE_FRAME: u64 = 1;
const FRAME_PRESENT: u64 = 1;
const FRAME_REDRAW: u64 = 2;
const FRAME_REPEAT: u64 = 4;
const SAMPLE_INTERVAL: Duration = Duration::from_millis(600);

#[repr(C)]
#[derive(Default)]
struct RenderFrameInfo {
    flags: u64,
    target_time: i64,
}

struct Fns {
    create: unsafe extern "C" fn() -> *mut mpv_handle,
    initialize: unsafe extern "C" fn(*mut mpv_handle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(*mut mpv_handle),
    set_option_string: unsafe extern "C" fn(*mut mpv_handle, *const c_char, *const c_char) -> c_int,
    set_property_async: unsafe extern "C" fn(*mut mpv_handle, u64, *const c_char, c_int, *mut c_void) -> c_int,
    get_property: unsafe extern "C" fn(*mut mpv_handle, *const c_char, c_int, *mut c_void) -> c_int,
    command: unsafe extern "C" fn(*mut mpv_handle, *mut *const c_char) -> c_int,
    command_async: unsafe extern "C" fn(*mut mpv_handle, u64, *mut *const c_char) -> c_int,
    observe_property: unsafe extern "C" fn(*mut mpv_handle, u64, *const c_char, c_int) -> c_int,
    wait_event: unsafe extern "C" fn(*mut mpv_handle, f64) -> *mut mpv_event,
    free: unsafe extern "C" fn(*mut c_void),
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    rc_create: unsafe extern "C" fn(*mut *mut mpv_render_context, *mut mpv_handle, *mut mpv_render_param) -> c_int,
    rc_set_update_callback:
        unsafe extern "C" fn(*mut mpv_render_context, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void),
    rc_update: unsafe extern "C" fn(*mut mpv_render_context) -> u64,
    rc_get_info: unsafe extern "C" fn(*mut mpv_render_context, mpv_render_param) -> c_int,
    rc_render: unsafe extern "C" fn(*mut mpv_render_context, *mut mpv_render_param) -> c_int,
    rc_free: unsafe extern "C" fn(*mut mpv_render_context),
    client_api_version: unsafe extern "C" fn() -> c_ulong,
}

const LIBRARY_NAMES: &[&str] = &["libmpv.so.2", "libmpv.so.1", "libmpv.so"];

fn linux_candidates(exe_dir: Option<&std::path::Path>) -> Vec<PathBuf> {
    let bundled = |name: &str| {
        exe_dir
            .map(|d| d.join("../lib").join(name))
            .filter(|p| p.is_file())
    };
    let [so2, so1, bare] = LIBRARY_NAMES else {
        unreachable!()
    };
    let mut c = Vec::new();
    if let Some(p) = bundled(so2) {
        c.push(p);
    }
    c.push(PathBuf::from(so2));
    if let Some(p) = bundled(so1) {
        c.push(p);
    }
    c.push(PathBuf::from(so1));
    c.push(PathBuf::from(bare));
    c
}

fn lib() -> Result<&'static (Library, Fns)> {
    static LIB: std::sync::OnceLock<Result<(Library, Fns), String>> = std::sync::OnceLock::new();
    LIB.get_or_init(|| {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.to_path_buf()));
        let candidates = linux_candidates(exe_dir.as_deref());
        open_library(candidates)
    })
    .as_ref()
    .map_err(|e| anyhow!("{e}"))
}

fn open_library(candidates: impl IntoIterator<Item = PathBuf>) -> Result<(Library, Fns), String> {
    unsafe {
        let mut last_err = String::from("libmpv not found");
        let mut first_real_err: Option<String> = None;
        for c in candidates {
            match Library::new(&c) {
                Ok(l) => {
                    macro_rules! sym {
                        ($n:literal) => {
                            *l.get(concat!($n, "\0").as_bytes()).map_err(|e| e.to_string())?
                        };
                    }
                    let fns = Fns {
                        create: sym!("mpv_create"),
                        initialize: sym!("mpv_initialize"),
                        terminate_destroy: sym!("mpv_terminate_destroy"),
                        set_option_string: sym!("mpv_set_option_string"),
                        set_property_async: sym!("mpv_set_property_async"),
                        get_property: sym!("mpv_get_property"),
                        command: sym!("mpv_command"),
                        command_async: sym!("mpv_command_async"),
                        observe_property: sym!("mpv_observe_property"),
                        wait_event: sym!("mpv_wait_event"),
                        free: sym!("mpv_free"),
                        error_string: sym!("mpv_error_string"),
                        rc_create: sym!("mpv_render_context_create"),
                        rc_set_update_callback: sym!("mpv_render_context_set_update_callback"),
                        rc_update: sym!("mpv_render_context_update"),
                        rc_get_info: sym!("mpv_render_context_get_info"),
                        rc_render: sym!("mpv_render_context_render"),
                        rc_free: sym!("mpv_render_context_free"),
                        client_api_version: sym!("mpv_client_api_version"),
                    };
                    if crate::perf::on() {
                        let v = (fns.client_api_version)();
                        eprintln!(
                            "[mpv] loaded {} (client API {}.{})",
                            c.display(),
                            v >> 16,
                            v & 0xffff
                        );
                    }
                    return Ok((l, fns));
                }
                Err(e) => {
                    last_err = match e.source() {
                        Some(source) => format!("{} ({e}, {source})", c.display()),
                        None => format!("{} ({e})", c.display()),
                    };
                    if first_real_err.is_none() && c.is_absolute() && c.is_file() {
                        first_real_err = Some(last_err.clone());
                    }
                }
            }
        }
        Err(first_real_err.unwrap_or(last_err))
    }
}

pub fn available() -> bool {
    lib().is_ok()
}

#[derive(Clone, Debug)]
pub struct FrameSample {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub ambient: [f32; 3],
}

#[derive(Clone, Debug)]
pub enum MpvEvent {
    FileLoaded,
    PlaybackRestart,
    EndFile { eof: bool, error: Option<String> },
    Prop(&'static str, PropValue),
    Frame { sample: Option<FrameSample> },
    Shutdown,
}

#[derive(Clone, Debug)]
pub enum PropValue {
    Double(f64),
    Flag(bool),
    #[allow(dead_code)]
    Str(String),
    Cache { ranges: Vec<(f64, f64)> },
}

const OBSERVED: &[(&str, c_int)] = &[
    ("time-pos", MPV_FORMAT_DOUBLE),
    ("duration", MPV_FORMAT_DOUBLE),
    ("pause", MPV_FORMAT_FLAG),
    ("eof-reached", MPV_FORMAT_FLAG),
    ("paused-for-cache", MPV_FORMAT_FLAG),
    ("seeking", MPV_FORMAT_FLAG),
    ("demuxer-cache-time", MPV_FORMAT_DOUBLE),
    ("demuxer-cache-state", MPV_FORMAT_NODE),
    ("speed", MPV_FORMAT_DOUBLE),
    ("volume", MPV_FORMAT_DOUBLE),
    ("mute", MPV_FORMAT_FLAG),
    ("dwidth", MPV_FORMAT_DOUBLE),
    ("dheight", MPV_FORMAT_DOUBLE),
    ("container-fps", MPV_FORMAT_DOUBLE),
    ("core-idle", MPV_FORMAT_FLAG),
];

struct Handle(*mut mpv_handle);
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

struct RenderShared {
    wake: Mutex<bool>,
    cv: Condvar,
    target: Mutex<(u32, u32)>,
    sample_enabled: AtomicBool,
    presented_frames: AtomicU64,
    frame_id: AtomicU64,
    stop: AtomicBool,
    force: AtomicBool,
    slot_starved: AtomicBool,
    backend_label: Mutex<String>,
}

impl RenderShared {
    fn wake(&self, force: bool) {
        if force {
            self.force.store(true, Ordering::Release);
        }
        let mut w = self.wake.lock();
        *w = true;
        self.cv.notify_one();
    }
}

pub struct Mpv {
    h: Arc<Handle>,
    render: Arc<RenderShared>,
    threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

unsafe extern "C" fn on_render_update(ctx: *mut c_void) {
    let shared = unsafe { &*(ctx as *const RenderShared) };
    let mut w = shared.wake.lock();
    *w = true;
    shared.cv.notify_one();
}

#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct Block([u8; 64]);

fn average_ambient_rgba(rgba: &[u8]) -> [f32; 3] {
    let mut r = 0u64;
    let mut g = 0u64;
    let mut b = 0u64;
    let mut n = 0u64;
    for px in rgba.chunks_exact(4) {
        r += px[0] as u64;
        g += px[1] as u64;
        b += px[2] as u64;
        n += 1;
    }
    if n == 0 {
        return [0.0, 0.0, 0.0];
    }
    let d = (n * 255) as f32;
    [r as f32 / d, g as f32 / d, b as f32 / d]
}

fn sample_from_bgra(bgra: &[u8], w: u32, h: u32) -> FrameSample {
    let mut rgba = Vec::with_capacity((SAMPLE_W * SAMPLE_H * 4) as usize);
    for sy in 0..SAMPLE_H {
        let y = ((sy as u64 * h as u64) / SAMPLE_H as u64).min(h.saturating_sub(1) as u64) as usize;
        for sx in 0..SAMPLE_W {
            let x = ((sx as u64 * w as u64) / SAMPLE_W as u64).min(w.saturating_sub(1) as u64) as usize;
            let idx = (y * w as usize + x) * 4;
            if idx + 3 < bgra.len() {
                rgba.push(bgra[idx + 2]);
                rgba.push(bgra[idx + 1]);
                rgba.push(bgra[idx]);
                rgba.push(255);
            } else {
                rgba.extend_from_slice(&[0, 0, 0, 255]);
            }
        }
    }
    let ambient = average_ambient_rgba(&rgba);
    FrameSample {
        width: SAMPLE_W,
        height: SAMPLE_H,
        rgba,
        ambient,
    }
}

struct OwnedRenderContext {
    rctx: *mut mpv_render_context,
    rc_free: unsafe extern "C" fn(*mut mpv_render_context),
}

impl Drop for OwnedRenderContext {
    fn drop(&mut self) {
        if !self.rctx.is_null() {
            unsafe { (self.rc_free)(self.rctx) };
            self.rctx = std::ptr::null_mut();
        }
    }
}

enum RenderPipeline {
    Gpu {
        rctx: OwnedRenderContext,
        ring: GpuVideoRing,
        import_failed: Arc<AtomicBool>,
    },
    Sw {
        rctx: OwnedRenderContext,
        buf: Vec<Block>,
        last_size: (u32, u32),
        fmt: CString,
    },
}

unsafe fn set_sw_hwdec(f: &Fns, h: *mut mpv_handle) {
    let name = CString::new("hwdec").unwrap();
    let val = CString::new("auto-copy").unwrap();
    let mut p: *const c_char = val.as_ptr();
    unsafe {
        (f.set_property_async)(h, 0, name.as_ptr(), MPV_FORMAT_STRING, &mut p as *mut *const c_char as *mut c_void);
    }
}

unsafe fn create_sw_pipeline(
    f: &Fns,
    h: *mut mpv_handle,
    shared: &Arc<RenderShared>,
) -> Result<RenderPipeline> {
    unsafe { set_sw_hwdec(f, h) };
    let api = CString::new("sw")?;
    let mut params = [
        mpv_render_param {
            kind: RP_API_TYPE,
            data: api.as_ptr() as *mut c_void,
        },
        mpv_render_param {
            kind: 0,
            data: std::ptr::null_mut(),
        },
    ];
    let mut rctx: *mut mpv_render_context = std::ptr::null_mut();
    let rc = unsafe { (f.rc_create)(&mut rctx, h, params.as_mut_ptr()) };
    if rc < 0 || rctx.is_null() {
        return Err(anyhow!("render context: {}", err_str(rc)));
    }
    let owned = OwnedRenderContext {
        rctx,
        rc_free: f.rc_free,
    };
    unsafe {
        (f.rc_set_update_callback)(owned.rctx, Some(on_render_update), Arc::as_ptr(shared) as *mut c_void);
    }
    if crate::perf::on() {
        eprintln!("[mpv] software ByteFrame fallback active");
    }
    *shared.backend_label.lock() = "SW ByteFrame (Vulkan upload)".into();
    Ok(RenderPipeline::Sw {
        rctx: owned,
        buf: Vec::new(),
        last_size: (0, 0),
        fmt: CString::new("bgr0")?,
    })
}

unsafe fn create_render_pipeline(
    f: &Fns,
    h: *mut mpv_handle,
    shared: &Arc<RenderShared>,
) -> Result<RenderPipeline> {
    match GpuVideoRing::try_new().and_then(|mut ring| {
        ring.ensure_size(64, 36)?;
        Ok(ring)
    }) {
        Ok(ring) => {
            let api = CString::new("opengl")?;
            let mut gl_init = mpv_opengl_init_params {
                get_proc_address: egl_get_proc_address,
                get_proc_address_ctx: std::ptr::null_mut(),
            };
            let mut drm_v2 = mpv_opengl_drm_params_v2 {
                fd: -1,
                crtc_id: 0,
                connector_id: 0,
                atomic_request_ptr: std::ptr::null_mut(),
                render_fd: ring.drm_fd(),
            };
            let mut params = [
                mpv_render_param {
                    kind: RP_API_TYPE,
                    data: api.as_ptr() as *mut c_void,
                },
                mpv_render_param {
                    kind: RP_OPENGL_INIT_PARAMS,
                    data: (&mut gl_init as *mut mpv_opengl_init_params).cast(),
                },
                mpv_render_param {
                    kind: RP_DRM_DISPLAY_V2,
                    data: (&mut drm_v2 as *mut mpv_opengl_drm_params_v2).cast(),
                },
                mpv_render_param {
                    kind: 0,
                    data: std::ptr::null_mut(),
                },
            ];
            let mut rctx: *mut mpv_render_context = std::ptr::null_mut();
            let rc = unsafe { (f.rc_create)(&mut rctx, h, params.as_mut_ptr()) };
            if rc >= 0 && !rctx.is_null() {
                let owned = OwnedRenderContext {
                    rctx,
                    rc_free: f.rc_free,
                };
                unsafe {
                    (f.rc_set_update_callback)(
                        owned.rctx,
                        Some(on_render_update),
                        Arc::as_ptr(shared) as *mut c_void,
                    );
                }
                let label = ring.format_label();
                if crate::perf::on() {
                    eprintln!("[mpv] zero-copy GPU video active: {label}");
                }
                *shared.backend_label.lock() = label;
                return Ok(RenderPipeline::Gpu {
                    rctx: owned,
                    ring,
                    import_failed: Arc::new(AtomicBool::new(false)),
                });
            }
            if crate::perf::on() {
                eprintln!("[mpv] opengl render context failed ({}), falling back to ByteFrame", err_str(rc));
            }
        }
        Err(e) => {
            if crate::perf::on() {
                eprintln!("[mpv] zero-copy dmabuf unavailable ({e}), falling back to ByteFrame");
            }
        }
    }

    unsafe { create_sw_pipeline(f, h, shared) }
}

struct InitHandleGuard {
    h: *mut mpv_handle,
    destroy: unsafe extern "C" fn(*mut mpv_handle),
}

impl Drop for InitHandleGuard {
    fn drop(&mut self) {
        if !self.h.is_null() {
            unsafe { (self.destroy)(self.h) };
        }
    }
}

impl Mpv {
    pub fn new(
        options: &[(&str, &str)],
        surface: NativeSurface,
        events: impl Fn(MpvEvent) + Send + Sync + 'static,
    ) -> Result<Arc<Self>> {
        let (_, f) = lib()?;
        let events = Arc::new(events);
        unsafe {
            let raw_h = (f.create)();
            if raw_h.is_null() {
                return Err(anyhow!("mpv_create failed"));
            }
            let mut guard = InitHandleGuard {
                h: raw_h,
                destroy: f.terminate_destroy,
            };
            for (k, v) in options {
                let k = CString::new(*k)?;
                let v = CString::new(*v)?;
                (f.set_option_string)(guard.h, k.as_ptr(), v.as_ptr());
            }
            let rc = (f.initialize)(guard.h);
            if rc < 0 {
                return Err(anyhow!("mpv_initialize failed: {}", err_str(rc)));
            }
            for (i, (name, fmt)) in OBSERVED.iter().enumerate() {
                let n = CString::new(*name)?;
                (f.observe_property)(guard.h, i as u64, n.as_ptr(), *fmt);
            }
            let h = guard.h;
            guard.h = std::ptr::null_mut();

            let render = Arc::new(RenderShared {
                wake: Mutex::new(false),
                cv: Condvar::new(),
                target: Mutex::new((640, 360)),
                sample_enabled: AtomicBool::new(true),
                presented_frames: AtomicU64::new(0),
                frame_id: AtomicU64::new(0),
                stop: AtomicBool::new(false),
                force: AtomicBool::new(false),
                slot_starved: AtomicBool::new(false),
                backend_label: Mutex::new("initializing".into()),
            });

            let handle = Arc::new(Handle(h));
            let mpv = Arc::new(Mpv {
                h: handle.clone(),
                render: render.clone(),
                threads: Mutex::new(Vec::new()),
            });

            let ev_handle = handle.clone();
            let ev_cb = events.clone();
            let t1 = std::thread::Builder::new().name("mpv-events".into()).spawn(move || {
                let (_, f) = lib().unwrap();
                loop {
                    let e = (f.wait_event)(ev_handle.0, -1.0);
                    if e.is_null() {
                        continue;
                    }
                    let e = &*e;
                    match e.event_id {
                        0 => {}
                        EV_SHUTDOWN => {
                            ev_cb(MpvEvent::Shutdown);
                            break;
                        }
                        EV_FILE_LOADED => ev_cb(MpvEvent::FileLoaded),
                        EV_PLAYBACK_RESTART => ev_cb(MpvEvent::PlaybackRestart),
                        EV_END_FILE => {
                            let d = &*(e.data as *const mpv_event_end_file);
                            ev_cb(MpvEvent::EndFile {
                                eof: d.reason == 0,
                                error: (d.reason == 4).then(|| err_str(d.error)),
                            });
                        }
                        EV_PROPERTY_CHANGE => {
                            let p = &*(e.data as *const mpv_event_property);
                            let idx = e.reply_userdata as usize;
                            if idx < OBSERVED.len() {
                                let name = OBSERVED[idx].0;
                                let val = if p.data.is_null() {
                                    None
                                } else {
                                    match p.format {
                                        MPV_FORMAT_DOUBLE => Some(PropValue::Double(*(p.data as *const f64))),
                                        MPV_FORMAT_FLAG => Some(PropValue::Flag(*(p.data as *const c_int) != 0)),
                                        MPV_FORMAT_NODE => (&*p.data.cast::<Node>()).cache_state(),
                                        MPV_FORMAT_STRING => {
                                            let s = *(p.data as *const *const c_char);
                                            (!s.is_null())
                                                .then(|| PropValue::Str(CStr::from_ptr(s).to_string_lossy().into_owned()))
                                        }
                                        _ => None,
                                    }
                                };
                                if let Some(v) = val {
                                    ev_cb(MpvEvent::Prop(name, v));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            })?;
            mpv.threads.lock().push(t1);

            let r = render.clone();
            let r_handle = handle.clone();
            let frame_cb = events.clone();
            let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<()>>();
            let t2 = std::thread::Builder::new().name("mpv-render".into()).spawn(move || {
                let (_, f) = lib().unwrap();
                let mut pipeline = Some(match create_render_pipeline(f, r_handle.0, &r) {
                    Ok(p) => {
                        let _ = ready_tx.send(Ok(()));
                        p
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                });
                let mut last_sample: Option<Instant> = None;
                loop {
                    {
                        let mut w = r.wake.lock();
                        while !*w && !r.stop.load(Ordering::Relaxed) {
                            r.cv.wait(&mut w);
                        }
                        *w = false;
                    }
                    if r.stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let need_sw_fallback = matches!(
                        pipeline.as_ref(),
                        Some(RenderPipeline::Gpu { import_failed, .. }) if import_failed.load(Ordering::Acquire)
                    );
                    if need_sw_fallback {
                        pipeline = None;
                        match create_sw_pipeline(f, r_handle.0, &r) {
                            Ok(sw) => {
                                pipeline = Some(sw);
                                r.force.store(true, Ordering::Release);
                            }
                            Err(_) => break,
                        }
                    }
                    let Some(active) = pipeline.as_mut() else {
                        break;
                    };
                    let rctx = match active {
                        RenderPipeline::Gpu { rctx, .. } | RenderPipeline::Sw { rctx, .. } => rctx.rctx,
                    };
                    let flags = (f.rc_update)(rctx);
                    let forced = r.force.swap(false, Ordering::AcqRel);
                    if flags & RENDER_UPDATE_FRAME == 0 && !forced {
                        continue;
                    }
                    let (tw, th) = *r.target.lock();
                    let w = ((tw.max(16) + 15) / 16) * 16;
                    let h = th.max(16);
                    let mut info = RenderFrameInfo::default();
                    let info_param = mpv_render_param {
                        kind: RP_NEXT_FRAME_INFO,
                        data: (&mut info as *mut RenderFrameInfo).cast(),
                    };
                    let info_result = (f.rc_get_info)(rctx, info_param);
                    let t0 = Instant::now();
                    let new_picture = if info_result >= 0 {
                        info.flags & (FRAME_PRESENT | FRAME_REDRAW | FRAME_REPEAT) == FRAME_PRESENT
                    } else {
                        flags & RENDER_UPDATE_FRAME != 0
                    };
                    if new_picture {
                        r.presented_frames.fetch_add(1, Ordering::Relaxed);
                    }
                    let frame_id = r.frame_id.fetch_add(1, Ordering::Relaxed) + 1;
                    let want_sample = r.sample_enabled.load(Ordering::Relaxed)
                        && last_sample.is_none_or(|t| t.elapsed() >= SAMPLE_INTERVAL);

                    let mut gpu_failed = false;
                    match active {
                        RenderPipeline::Gpu {
                            rctx,
                            ring,
                            import_failed,
                        } => {
                            if ring.ensure_size(w, h).is_err() {
                                gpu_failed = true;
                            } else if let Some((slot_idx, fbo_id)) = ring.acquire_slot() {
                                let mut fbo = mpv_opengl_fbo {
                                    fbo: fbo_id,
                                    w: w as c_int,
                                    h: h as c_int,
                                    internal_format: 0,
                                };
                                let mut flip_y: c_int = 0;
                                let mut no_block: c_int = 0;
                                let mut params = [
                                    mpv_render_param {
                                        kind: RP_OPENGL_FBO,
                                        data: (&mut fbo as *mut mpv_opengl_fbo).cast(),
                                    },
                                    mpv_render_param {
                                        kind: RP_FLIP_Y,
                                        data: (&mut flip_y as *mut c_int).cast(),
                                    },
                                    mpv_render_param {
                                        kind: RP_BLOCK_FOR_TARGET_TIME,
                                        data: (&mut no_block as *mut c_int).cast(),
                                    },
                                    mpv_render_param {
                                        kind: 0,
                                        data: std::ptr::null_mut(),
                                    },
                                ];
                                let rc = (f.rc_render)(rctx.rctx, params.as_mut_ptr());
                                crate::perf::add(&crate::perf::MPV_RENDER_US, t0.elapsed().as_micros() as u64);
                                crate::perf::add(&crate::perf::MPV_FRAMES, 1);
                                if rc < 0 {
                                    continue;
                                }
                                let sample = if want_sample {
                                    last_sample = Some(Instant::now());
                                    ring.sample_small(slot_idx).map(|rgba| {
                                        let ambient = average_ambient_rgba(&rgba);
                                        FrameSample {
                                            width: SAMPLE_W,
                                            height: SAMPLE_H,
                                            rgba,
                                            ambient,
                                        }
                                    })
                                } else {
                                    None
                                };
                                let r_rel = r.clone();
                                let on_release: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                                    if r_rel.slot_starved.swap(false, Ordering::AcqRel) {
                                        r_rel.wake(true);
                                    }
                                });
                                let r_imp = r.clone();
                                let on_import_failed: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                                    r_imp.wake(true);
                                });
                                let dmabuf = ring.finish_slot(
                                    slot_idx,
                                    import_failed.clone(),
                                    on_release,
                                    on_import_failed,
                                );
                                if surface.push_dmabuf(dmabuf, frame_id).is_err() {
                                    gpu_failed = true;
                                } else if sample.is_some() {
                                    frame_cb(MpvEvent::Frame { sample });
                                }
                            } else {
                                r.force.store(true, Ordering::Release);
                                r.slot_starved.store(true, Ordering::SeqCst);
                                if ring.has_free_slot() && r.slot_starved.swap(false, Ordering::AcqRel) {
                                    r.wake(true);
                                }
                            }
                        }
                        RenderPipeline::Sw {
                            rctx,
                            buf,
                            last_size,
                            fmt,
                        } => {
                            let stride = w as usize * 4;
                            let bytes = stride * h as usize;
                            let blocks = bytes.div_ceil(64);
                            if (w, h) != *last_size {
                                *last_size = (w, h);
                                buf.clear();
                                buf.resize(blocks, Block([0; 64]));
                            }
                            let mut size = [w as c_int, h as c_int];
                            let mut stride_v: usize = stride;
                            let mut no_block: c_int = 0;
                            let mut params = [
                                mpv_render_param {
                                    kind: RP_SW_SIZE,
                                    data: size.as_mut_ptr() as *mut c_void,
                                },
                                mpv_render_param {
                                    kind: RP_SW_FORMAT,
                                    data: fmt.as_ptr() as *mut c_void,
                                },
                                mpv_render_param {
                                    kind: RP_SW_STRIDE,
                                    data: &mut stride_v as *mut usize as *mut c_void,
                                },
                                mpv_render_param {
                                    kind: RP_SW_POINTER,
                                    data: buf.as_mut_ptr() as *mut c_void,
                                },
                                mpv_render_param {
                                    kind: RP_BLOCK_FOR_TARGET_TIME,
                                    data: &mut no_block as *mut c_int as *mut c_void,
                                },
                                mpv_render_param {
                                    kind: 0,
                                    data: std::ptr::null_mut(),
                                },
                            ];
                            let rc = (f.rc_render)(rctx.rctx, params.as_mut_ptr());
                            crate::perf::add(&crate::perf::MPV_RENDER_US, t0.elapsed().as_micros() as u64);
                            crate::perf::add(&crate::perf::MPV_FRAMES, 1);
                            if rc < 0 {
                                continue;
                            }
                            let src = std::slice::from_raw_parts(buf.as_ptr() as *const u32, bytes / 4);
                            let opaque = u32::from_ne_bytes([0, 0, 0, 0xFF]);
                            let mut data = vec![0u8; bytes];
                            for (dst, &s) in data.chunks_exact_mut(4).zip(src) {
                                dst.copy_from_slice(&(s | opaque).to_ne_bytes());
                            }
                            let sample = if want_sample {
                                last_sample = Some(Instant::now());
                                Some(sample_from_bgra(&data, w, h))
                            } else {
                                None
                            };
                            let frame = ByteFrame {
                                width: w,
                                height: h,
                                format: Format::Bgra,
                                color: ColorInfo::default(),
                                planes: [data, Vec::new()],
                            };
                            let _ = surface.push_bytes(frame, frame_id);
                            if sample.is_some() {
                                frame_cb(MpvEvent::Frame { sample });
                            }
                        }
                    }

                    if gpu_failed {
                        pipeline = None;
                        match create_sw_pipeline(f, r_handle.0, &r) {
                            Ok(sw) => {
                                pipeline = Some(sw);
                                r.wake(true);
                            }
                            Err(_) => break,
                        }
                    }
                }
                drop(pipeline);
            })?;
            mpv.threads.lock().push(t2);
            match ready_rx.recv() {
                Ok(Ok(())) => Ok(mpv),
                Ok(Err(e)) => Err(e),
                Err(_) => Err(anyhow!("mpv render thread exited during startup")),
            }
        }
    }

    pub fn backend_label(&self) -> String {
        self.render.backend_label.lock().clone()
    }

    pub fn set_sample_enabled(&self, enabled: bool) {
        self.render.sample_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn set_render_size(&self, w: u32, h: u32) {
        let mut t = self.render.target.lock();
        let (w, h) = (w.clamp(16, 3840), h.clamp(16, 2160));
        if *t != (w, h) {
            *t = (w, h);
            drop(t);
            self.redraw();
        }
    }

    pub fn redraw(&self) {
        self.render.wake(true);
    }

    pub fn presented_frames(&self) -> u64 {
        self.render.presented_frames.load(Ordering::Relaxed)
    }

    pub fn command(&self, args: &[&str]) -> Result<()> {
        let (_, f) = lib()?;
        let cs: Vec<CString> = args.iter().map(|a| CString::new(*a).unwrap_or_default()).collect();
        let mut ptrs: Vec<*const c_char> = cs.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let rc = unsafe { (f.command_async)(self.h.0, 0, ptrs.as_mut_ptr()) };
        if rc < 0 {
            Err(anyhow!("mpv command {:?}: {}", args.first(), err_str(rc)))
        } else {
            Ok(())
        }
    }

    pub fn command_sync(&self, args: &[&str]) -> Result<()> {
        let (_, f) = lib()?;
        let cs: Vec<CString> = args.iter().map(|a| CString::new(*a).unwrap_or_default()).collect();
        let mut ptrs: Vec<*const c_char> = cs.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let rc = unsafe { (f.command)(self.h.0, ptrs.as_mut_ptr()) };
        if rc < 0 {
            Err(anyhow!("mpv command {:?}: {}", args.first(), err_str(rc)))
        } else {
            Ok(())
        }
    }

    pub fn set(&self, name: &str, value: &str) {
        if let Ok((_, f)) = lib() {
            let n = CString::new(name).unwrap_or_default();
            let v = CString::new(value).unwrap_or_default();
            let mut p: *const c_char = v.as_ptr();
            unsafe {
                (f.set_property_async)(
                    self.h.0,
                    0,
                    n.as_ptr(),
                    MPV_FORMAT_STRING,
                    &mut p as *mut *const c_char as *mut c_void,
                );
            }
        }
    }

    pub fn set_f64(&self, name: &str, mut value: f64) {
        if let Ok((_, f)) = lib() {
            let n = CString::new(name).unwrap_or_default();
            unsafe {
                (f.set_property_async)(
                    self.h.0,
                    0,
                    n.as_ptr(),
                    MPV_FORMAT_DOUBLE,
                    &mut value as *mut f64 as *mut c_void,
                );
            }
        }
    }

    pub fn set_flag(&self, name: &str, value: bool) {
        if let Ok((_, f)) = lib() {
            let n = CString::new(name).unwrap_or_default();
            let mut v: c_int = value as c_int;
            unsafe {
                (f.set_property_async)(
                    self.h.0,
                    0,
                    n.as_ptr(),
                    MPV_FORMAT_FLAG,
                    &mut v as *mut c_int as *mut c_void,
                );
            }
        }
    }

    pub fn get_f64(&self, name: &str) -> Option<f64> {
        let (_, f) = lib().ok()?;
        let n = CString::new(name).ok()?;
        let mut v: f64 = 0.0;
        let t = Instant::now();
        let rc = unsafe {
            (f.get_property)(
                self.h.0,
                n.as_ptr(),
                MPV_FORMAT_DOUBLE,
                &mut v as *mut f64 as *mut c_void,
            )
        };
        if crate::perf::on() && t.elapsed() > Duration::from_millis(30) {
            eprintln!(
                "[mpv] slow get {name}: {:?} on {:?}",
                t.elapsed(),
                std::thread::current().name()
            );
        }
        (rc >= 0).then_some(v)
    }

    pub fn get_string(&self, name: &str) -> Option<String> {
        let (_, f) = lib().ok()?;
        let n = CString::new(name).ok()?;
        let mut p: *mut c_char = std::ptr::null_mut();
        let t = Instant::now();
        let rc = unsafe {
            (f.get_property)(
                self.h.0,
                n.as_ptr(),
                MPV_FORMAT_STRING,
                &mut p as *mut *mut c_char as *mut c_void,
            )
        };
        if crate::perf::on() && t.elapsed() > Duration::from_millis(30) {
            eprintln!(
                "[mpv] slow get {name}: {:?} on {:?}",
                t.elapsed(),
                std::thread::current().name()
            );
        }
        if rc < 0 || p.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(p).to_string_lossy().into_owned() };
        unsafe { (f.free)(p as *mut c_void) };
        Some(s)
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        self.render.stop.store(true, Ordering::Relaxed);
        {
            let mut w = self.render.wake.lock();
            *w = true;
            self.render.cv.notify_all();
        }
        let threads: Vec<_> = self.threads.lock().drain(..).collect();
        let mut it = threads.into_iter();
        let ev = it.next();
        for t in it {
            let _ = t.join();
        }
        let _ = self.command_sync(&["quit"]);
        if let Some(t) = ev {
            let _ = t.join();
        }
        if let Ok((_, f)) = lib() {
            unsafe {
                (f.terminate_destroy)(self.h.0);
            }
        }
    }
}

fn err_str(rc: c_int) -> String {
    lib()
        .ok()
        .map(|(_, f)| unsafe { CStr::from_ptr((f.error_string)(rc)).to_string_lossy().into_owned() })
        .unwrap_or_else(|| rc.to_string())
}

#[cfg(test)]
mod linux_loader_tests {
    use super::linux_candidates;
    use std::path::{Path, PathBuf};

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("streamtube-mpv-{name}"));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("bin")).unwrap();
        std::fs::create_dir_all(d.join("lib")).unwrap();
        d
    }

    fn bundled(dir: &Path, name: &str) {
        std::fs::write(dir.join("lib").join(name), b"").unwrap();
    }

    fn pos(candidates: &[PathBuf], name: &str) -> usize {
        candidates
            .iter()
            .position(|p| p.file_name().is_some_and(|n| n.to_str() == Some(name)))
            .unwrap_or_else(|| panic!("{name} missing: {candidates:?}"))
    }

    #[test]
    fn system_libmpv2_beats_a_bundled_libmpv1() {
        let d = scratch("bundled1");
        bundled(&d, "libmpv.so.1");
        let c = linux_candidates(Some(&d.join("bin")));
        assert!(pos(&c, "libmpv.so.2") < pos(&c, "libmpv.so.1"), "{c:?}");
        assert!(c.iter().any(|p| p.ends_with("lib/libmpv.so.1")), "{c:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_bundled_libmpv2_still_wins_over_the_system_one() {
        let d = scratch("bundled2");
        bundled(&d, "libmpv.so.2");
        bundled(&d, "libmpv.so.1");
        let c = linux_candidates(Some(&d.join("bin")));
        assert!(c[0].ends_with("lib/libmpv.so.2"), "{c:?}");
        assert!(pos(&c, "libmpv.so.2") < pos(&c, "libmpv.so.1"), "{c:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn without_a_bundled_library_the_plain_names_keep_their_order() {
        assert_eq!(
            linux_candidates(None),
            ["libmpv.so.2", "libmpv.so.1", "libmpv.so"]
                .iter()
                .map(PathBuf::from)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn render_param_abi_constants_match_libmpv() {
        use super::{
            RP_API_TYPE, RP_BLOCK_FOR_TARGET_TIME, RP_DRM_DISPLAY_V2, RP_FLIP_Y,
            RP_NEXT_FRAME_INFO, RP_OPENGL_FBO, RP_OPENGL_INIT_PARAMS, RP_SW_FORMAT,
            RP_SW_POINTER, RP_SW_SIZE, RP_SW_STRIDE,
        };
        assert_eq!(RP_API_TYPE, 1);
        assert_eq!(RP_OPENGL_INIT_PARAMS, 2);
        assert_eq!(RP_OPENGL_FBO, 3);
        assert_eq!(RP_FLIP_Y, 4);
        assert_eq!(RP_NEXT_FRAME_INFO, 11);
        assert_eq!(RP_BLOCK_FOR_TARGET_TIME, 12);
        assert_eq!(RP_DRM_DISPLAY_V2, 16);
        assert_eq!(RP_SW_SIZE, 17);
        assert_eq!(RP_SW_FORMAT, 18);
        assert_eq!(RP_SW_STRIDE, 19);
        assert_eq!(RP_SW_POINTER, 20);
    }

    #[test]
    fn render_shared_wake_sets_force_and_wake_flags() {
        use super::RenderShared;
        use parking_lot::{Condvar, Mutex};
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

        let shared = RenderShared {
            wake: Mutex::new(false),
            cv: Condvar::new(),
            target: Mutex::new((640, 360)),
            sample_enabled: AtomicBool::new(false),
            presented_frames: AtomicU64::new(0),
            frame_id: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            force: AtomicBool::new(false),
            slot_starved: AtomicBool::new(true),
            backend_label: Mutex::new("test".into()),
        };

        if shared.slot_starved.swap(false, Ordering::AcqRel) {
            shared.wake(true);
        }
        assert!(!shared.slot_starved.load(Ordering::Acquire));
        assert!(shared.force.load(Ordering::Acquire));
        assert!(*shared.wake.lock());
    }
}
