#![allow(non_camel_case_types, non_snake_case)]

use anyhow::{Result, anyhow};
use libloading::Library;
use rune::native_surface::linux::{
    DRM_FORMAT_ABGR8888, DRM_FORMAT_ARGB8888, DRM_FORMAT_MOD_INVALID, DRM_FORMAT_MOD_LINEAR,
    DRM_FORMAT_XBGR8888, DRM_FORMAT_XRGB8888, Dmabuf, DmabufBuffer, DmabufPlane, import_formats,
    import_target,
};
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::fs::OpenOptions;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

type EGLDisplay = *mut c_void;
type EGLContext = *mut c_void;
type EGLConfig = *mut c_void;
type EGLSurface = *mut c_void;
type EGLImageKHR = *mut c_void;
type EGLSyncKHR = *mut c_void;
type EGLint = i32;
type EGLenum = u32;
type EGLBoolean = u32;
type GLuint = u32;
type GLenum = u32;
type GLint = i32;
type GLsizei = i32;
type GLbitfield = u32;
type GLsizeiptr = isize;
type GLintptr = isize;
type GLboolean = u8;

const EGL_FALSE: EGLBoolean = 0;
const EGL_NONE: EGLint = 0x3038;
const EGL_EXTENSIONS: EGLint = 0x3055;
const EGL_SURFACE_TYPE: EGLint = 0x3033;
const EGL_RENDERABLE_TYPE: EGLint = 0x3040;
const EGL_OPENGL_BIT: EGLint = 0x0008;
const EGL_OPENGL_ES3_BIT: EGLint = 0x0040;
const EGL_OPENGL_API: EGLenum = 0x30A2;
const EGL_OPENGL_ES_API: EGLenum = 0x30A0;
const EGL_CONTEXT_MAJOR_VERSION: EGLint = 0x3098;
const EGL_CONTEXT_MINOR_VERSION: EGLint = 0x30FB;
const EGL_CONTEXT_OPENGL_PROFILE_MASK: EGLint = 0x30FD;
const EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT: EGLint = 0x0000_0001;
const EGL_PLATFORM_GBM_KHR: EGLenum = 0x31D7;
const EGL_LINUX_DMA_BUF_EXT: EGLenum = 0x3270;
const EGL_WIDTH: EGLint = 0x3057;
const EGL_HEIGHT: EGLint = 0x3056;
const EGL_LINUX_DRM_FOURCC_EXT: EGLint = 0x3271;
const EGL_DMA_BUF_PLANE0_FD_EXT: EGLint = 0x3272;
const EGL_DMA_BUF_PLANE0_OFFSET_EXT: EGLint = 0x3273;
const EGL_DMA_BUF_PLANE0_PITCH_EXT: EGLint = 0x3274;
const EGL_DMA_BUF_PLANE1_FD_EXT: EGLint = 0x3275;
const EGL_DMA_BUF_PLANE1_OFFSET_EXT: EGLint = 0x3276;
const EGL_DMA_BUF_PLANE1_PITCH_EXT: EGLint = 0x3277;
const EGL_DMA_BUF_PLANE2_FD_EXT: EGLint = 0x3278;
const EGL_DMA_BUF_PLANE2_OFFSET_EXT: EGLint = 0x3279;
const EGL_DMA_BUF_PLANE2_PITCH_EXT: EGLint = 0x327A;
const EGL_DMA_BUF_PLANE3_FD_EXT: EGLint = 0x3440;
const EGL_DMA_BUF_PLANE3_OFFSET_EXT: EGLint = 0x3441;
const EGL_DMA_BUF_PLANE3_PITCH_EXT: EGLint = 0x3442;
const EGL_DMA_BUF_PLANE0_MODIFIER_LO_EXT: EGLint = 0x3443;
const EGL_DMA_BUF_PLANE0_MODIFIER_HI_EXT: EGLint = 0x3444;
const EGL_DMA_BUF_PLANE1_MODIFIER_LO_EXT: EGLint = 0x3445;
const EGL_DMA_BUF_PLANE1_MODIFIER_HI_EXT: EGLint = 0x3446;
const EGL_DMA_BUF_PLANE2_MODIFIER_LO_EXT: EGLint = 0x3447;
const EGL_DMA_BUF_PLANE2_MODIFIER_HI_EXT: EGLint = 0x3448;
const EGL_DMA_BUF_PLANE3_MODIFIER_LO_EXT: EGLint = 0x3449;
const EGL_DMA_BUF_PLANE3_MODIFIER_HI_EXT: EGLint = 0x344A;
const EGL_SYNC_NATIVE_FENCE_ANDROID: EGLenum = 0x3144;

const GBM_BO_USE_RENDERING: u32 = 1 << 2;
const GBM_BO_USE_LINEAR: u32 = 1 << 4;

const GL_NO_ERROR: GLenum = 0;
const GL_TEXTURE_2D: GLenum = 0x0DE1;
const GL_TEXTURE_MIN_FILTER: GLenum = 0x2801;
const GL_TEXTURE_MAG_FILTER: GLenum = 0x2800;
const GL_TEXTURE_WRAP_S: GLenum = 0x2802;
const GL_TEXTURE_WRAP_T: GLenum = 0x2803;
const GL_LINEAR: GLint = 0x2601;
const GL_CLAMP_TO_EDGE: GLint = 0x812F;
const GL_FRAMEBUFFER: GLenum = 0x8D40;
const GL_READ_FRAMEBUFFER: GLenum = 0x8CA8;
const GL_DRAW_FRAMEBUFFER: GLenum = 0x8CA9;
const GL_COLOR_ATTACHMENT0: GLenum = 0x8CE0;
const GL_FRAMEBUFFER_COMPLETE: GLenum = 0x8CD5;
const GL_COLOR_BUFFER_BIT: GLbitfield = 0x0000_4000;
const GL_RGBA: GLenum = 0x1908;
const GL_RGBA8: GLint = 0x8058;
const GL_UNSIGNED_BYTE: GLenum = 0x1401;
const GL_PIXEL_PACK_BUFFER: GLenum = 0x88EB;
const GL_STREAM_READ: GLenum = 0x88E1;
const GL_MAP_READ_BIT: GLbitfield = 0x0001;
const GL_SCISSOR_TEST: GLenum = 0x0C11;
const GL_PACK_ROW_LENGTH: GLenum = 0x0D02;
const GL_PACK_SKIP_ROWS: GLenum = 0x0D03;
const GL_PACK_SKIP_PIXELS: GLenum = 0x0D04;
const GL_PACK_ALIGNMENT: GLenum = 0x0D05;
const GL_FRAMEBUFFER_SRGB: GLenum = 0x8DB9;

const RING_SLOTS: usize = 3;
const MAX_RING_SLOTS: usize = 4;
pub const SAMPLE_W: u32 = 160;
pub const SAMPLE_H: u32 = 90;

struct GbmFns {
    _lib: Library,
    create_device: unsafe extern "C" fn(c_int) -> *mut c_void,
    device_destroy: unsafe extern "C" fn(*mut c_void),
    bo_create_with_modifiers2: Option<
        unsafe extern "C" fn(*mut c_void, u32, u32, u32, *const u64, c_uint, u32) -> *mut c_void,
    >,
    bo_create_with_modifiers:
        Option<unsafe extern "C" fn(*mut c_void, u32, u32, u32, *const u64, c_uint) -> *mut c_void>,
    bo_create: unsafe extern "C" fn(*mut c_void, u32, u32, u32, u32) -> *mut c_void,
    bo_destroy: unsafe extern "C" fn(*mut c_void),
    bo_get_modifier: Option<unsafe extern "C" fn(*mut c_void) -> u64>,
    bo_get_plane_count: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
    bo_get_stride_for_plane: Option<unsafe extern "C" fn(*mut c_void, c_int) -> u32>,
    bo_get_stride: unsafe extern "C" fn(*mut c_void) -> u32,
    bo_get_offset: Option<unsafe extern "C" fn(*mut c_void, c_int) -> u32>,
    bo_get_fd_for_plane: Option<unsafe extern "C" fn(*mut c_void, c_int) -> c_int>,
    bo_get_fd: unsafe extern "C" fn(*mut c_void) -> c_int,
}

struct EglFns {
    _lib: Library,
    get_proc_address: unsafe extern "C" fn(*const c_char) -> *const c_void,
    initialize: unsafe extern "C" fn(EGLDisplay, *mut EGLint, *mut EGLint) -> EGLBoolean,
    terminate: unsafe extern "C" fn(EGLDisplay) -> EGLBoolean,
    query_string: unsafe extern "C" fn(EGLDisplay, EGLint) -> *const c_char,
    bind_api: unsafe extern "C" fn(EGLenum) -> EGLBoolean,
    choose_config: unsafe extern "C" fn(EGLDisplay, *const EGLint, *mut EGLConfig, EGLint, *mut EGLint) -> EGLBoolean,
    create_context: unsafe extern "C" fn(EGLDisplay, EGLConfig, EGLContext, *const EGLint) -> EGLContext,
    destroy_context: unsafe extern "C" fn(EGLDisplay, EGLContext) -> EGLBoolean,
    make_current: unsafe extern "C" fn(EGLDisplay, EGLSurface, EGLSurface, EGLContext) -> EGLBoolean,
    get_platform_display: Option<unsafe extern "C" fn(EGLenum, *mut c_void, *const isize) -> EGLDisplay>,
    get_platform_display_ext:
        Option<unsafe extern "C" fn(EGLenum, *mut c_void, *const EGLint) -> EGLDisplay>,
    create_image_khr:
        unsafe extern "C" fn(EGLDisplay, EGLContext, EGLenum, *mut c_void, *const EGLint) -> EGLImageKHR,
    destroy_image_khr: unsafe extern "C" fn(EGLDisplay, EGLImageKHR) -> EGLBoolean,
    create_sync_khr: Option<unsafe extern "C" fn(EGLDisplay, EGLenum, *const EGLint) -> EGLSyncKHR>,
    destroy_sync_khr: Option<unsafe extern "C" fn(EGLDisplay, EGLSyncKHR) -> EGLBoolean>,
    dup_native_fence_fd: Option<unsafe extern "C" fn(EGLDisplay, EGLSyncKHR) -> c_int>,
}

struct GlFns {
    get_error: unsafe extern "C" fn() -> GLenum,
    gen_textures: unsafe extern "C" fn(GLsizei, *mut GLuint),
    delete_textures: unsafe extern "C" fn(GLsizei, *const GLuint),
    bind_texture: unsafe extern "C" fn(GLenum, GLuint),
    tex_parameteri: unsafe extern "C" fn(GLenum, GLenum, GLint),
    tex_image_2d: unsafe extern "C" fn(GLenum, GLint, GLint, GLsizei, GLsizei, GLint, GLenum, GLenum, *const c_void),
    egl_image_target_texture_2d: unsafe extern "C" fn(GLenum, EGLImageKHR),
    gen_framebuffers: unsafe extern "C" fn(GLsizei, *mut GLuint),
    delete_framebuffers: unsafe extern "C" fn(GLsizei, *const GLuint),
    bind_framebuffer: unsafe extern "C" fn(GLenum, GLuint),
    framebuffer_texture_2d: unsafe extern "C" fn(GLenum, GLenum, GLenum, GLuint, GLint),
    check_framebuffer_status: unsafe extern "C" fn(GLenum) -> GLenum,
    blit_framebuffer:
        unsafe extern "C" fn(GLint, GLint, GLint, GLint, GLint, GLint, GLint, GLint, GLbitfield, GLenum),
    read_pixels: unsafe extern "C" fn(GLint, GLint, GLsizei, GLsizei, GLenum, GLenum, *mut c_void),
    disable: unsafe extern "C" fn(GLenum),
    pixel_storei: unsafe extern "C" fn(GLenum, GLint),
    gen_buffers: Option<unsafe extern "C" fn(GLsizei, *mut GLuint)>,
    delete_buffers: Option<unsafe extern "C" fn(GLsizei, *const GLuint)>,
    bind_buffer: Option<unsafe extern "C" fn(GLenum, GLuint)>,
    buffer_data: Option<unsafe extern "C" fn(GLenum, GLsizeiptr, *const c_void, GLenum)>,
    map_buffer_range: Option<unsafe extern "C" fn(GLenum, GLintptr, GLsizeiptr, GLbitfield) -> *mut c_void>,
    unmap_buffer: Option<unsafe extern "C" fn(GLenum) -> GLboolean>,
    flush: unsafe extern "C" fn(),
    finish: unsafe extern "C" fn(),
}

struct GpuLibs {
    gbm: GbmFns,
    egl: EglFns,
}

static GPU_LIBS: OnceLock<Result<GpuLibs, String>> = OnceLock::new();

fn load_libs() -> Result<&'static GpuLibs> {
    GPU_LIBS
        .get_or_init(|| unsafe {
            let gbm_lib = Library::new("libgbm.so.1")
                .or_else(|_| Library::new("libgbm.so"))
                .map_err(|e| format!("libgbm: {e}"))?;
            let egl_lib = Library::new("libEGL.so.1")
                .or_else(|_| Library::new("libEGL.so"))
                .map_err(|e| format!("libEGL: {e}"))?;
            macro_rules! sym {
                ($lib:expr, $name:literal) => {
                    *$lib
                        .get(concat!($name, "\0").as_bytes())
                        .map_err(|e| format!("{}: {e}", $name))?
                };
            }
            macro_rules! opt_sym {
                ($lib:expr, $name:literal) => {
                    $lib.get(concat!($name, "\0").as_bytes()).ok().map(|s| *s)
                };
            }
            let get_proc_address: unsafe extern "C" fn(*const c_char) -> *const c_void =
                sym!(egl_lib, "eglGetProcAddress");
            let egl_proc = |name: &str| -> *const c_void {
                let c = CString::new(name).unwrap();
                get_proc_address(c.as_ptr())
            };
            let create_image_ptr = egl_proc("eglCreateImageKHR");
            let destroy_image_ptr = egl_proc("eglDestroyImageKHR");
            if create_image_ptr.is_null() || destroy_image_ptr.is_null() {
                return Err("EGL_KHR_image_base unavailable".into());
            }
            let platform_ptr = egl_proc("eglGetPlatformDisplayEXT");
            let platform15_ptr = egl_proc("eglGetPlatformDisplay");
            let create_sync_ptr = egl_proc("eglCreateSyncKHR");
            let destroy_sync_ptr = egl_proc("eglDestroySyncKHR");
            let dup_fence_ptr = egl_proc("eglDupNativeFenceFDANDROID");
            let gbm = GbmFns {
                create_device: sym!(gbm_lib, "gbm_create_device"),
                device_destroy: sym!(gbm_lib, "gbm_device_destroy"),
                bo_create_with_modifiers2: opt_sym!(gbm_lib, "gbm_bo_create_with_modifiers2"),
                bo_create_with_modifiers: opt_sym!(gbm_lib, "gbm_bo_create_with_modifiers"),
                bo_create: sym!(gbm_lib, "gbm_bo_create"),
                bo_destroy: sym!(gbm_lib, "gbm_bo_destroy"),
                bo_get_modifier: opt_sym!(gbm_lib, "gbm_bo_get_modifier"),
                bo_get_plane_count: opt_sym!(gbm_lib, "gbm_bo_get_plane_count"),
                bo_get_stride_for_plane: opt_sym!(gbm_lib, "gbm_bo_get_stride_for_plane"),
                bo_get_stride: sym!(gbm_lib, "gbm_bo_get_stride"),
                bo_get_offset: opt_sym!(gbm_lib, "gbm_bo_get_offset"),
                bo_get_fd_for_plane: opt_sym!(gbm_lib, "gbm_bo_get_fd_for_plane"),
                bo_get_fd: sym!(gbm_lib, "gbm_bo_get_fd"),
                _lib: gbm_lib,
            };
            let egl = EglFns {
                get_proc_address,
                initialize: sym!(egl_lib, "eglInitialize"),
                terminate: sym!(egl_lib, "eglTerminate"),
                query_string: sym!(egl_lib, "eglQueryString"),
                bind_api: sym!(egl_lib, "eglBindAPI"),
                choose_config: sym!(egl_lib, "eglChooseConfig"),
                create_context: sym!(egl_lib, "eglCreateContext"),
                destroy_context: sym!(egl_lib, "eglDestroyContext"),
                make_current: sym!(egl_lib, "eglMakeCurrent"),
                get_platform_display: (!platform15_ptr.is_null())
                    .then(|| std::mem::transmute(platform15_ptr)),
                get_platform_display_ext: (!platform_ptr.is_null())
                    .then(|| std::mem::transmute(platform_ptr)),
                create_image_khr: std::mem::transmute(create_image_ptr),
                destroy_image_khr: std::mem::transmute(destroy_image_ptr),
                create_sync_khr: (!create_sync_ptr.is_null()).then(|| std::mem::transmute(create_sync_ptr)),
                destroy_sync_khr: (!destroy_sync_ptr.is_null()).then(|| std::mem::transmute(destroy_sync_ptr)),
                dup_native_fence_fd: (!dup_fence_ptr.is_null()).then(|| std::mem::transmute(dup_fence_ptr)),
                _lib: egl_lib,
            };
            Ok(GpuLibs { gbm, egl })
        })
        .as_ref()
        .map_err(|e| anyhow!("{e}"))
}

unsafe fn load_gl(egl: &EglFns) -> Result<GlFns> {
    unsafe fn proc_fn<T>(egl: &EglFns, name: &str) -> Result<T> {
        let c = CString::new(name)?;
        let p = unsafe { (egl.get_proc_address)(c.as_ptr()) };
        if p.is_null() {
            return Err(anyhow!("missing GL symbol {name}"));
        }
        Ok(unsafe { std::mem::transmute_copy(&p) })
    }
    unsafe fn opt_proc_fn<T>(egl: &EglFns, name: &str) -> Option<T> {
        let c = CString::new(name).ok()?;
        let p = unsafe { (egl.get_proc_address)(c.as_ptr()) };
        if p.is_null() {
            None
        } else {
            Some(unsafe { std::mem::transmute_copy(&p) })
        }
    }
    unsafe {
        Ok(GlFns {
            get_error: proc_fn(egl, "glGetError")?,
            gen_textures: proc_fn(egl, "glGenTextures")?,
            delete_textures: proc_fn(egl, "glDeleteTextures")?,
            bind_texture: proc_fn(egl, "glBindTexture")?,
            tex_parameteri: proc_fn(egl, "glTexParameteri")?,
            tex_image_2d: proc_fn(egl, "glTexImage2D")?,
            egl_image_target_texture_2d: proc_fn(egl, "glEGLImageTargetTexture2DOES")?,
            gen_framebuffers: proc_fn(egl, "glGenFramebuffers")?,
            delete_framebuffers: proc_fn(egl, "glDeleteFramebuffers")?,
            bind_framebuffer: proc_fn(egl, "glBindFramebuffer")?,
            framebuffer_texture_2d: proc_fn(egl, "glFramebufferTexture2D")?,
            check_framebuffer_status: proc_fn(egl, "glCheckFramebufferStatus")?,
            blit_framebuffer: proc_fn(egl, "glBlitFramebuffer")?,
            read_pixels: proc_fn(egl, "glReadPixels")?,
            disable: proc_fn(egl, "glDisable")?,
            pixel_storei: proc_fn(egl, "glPixelStorei")?,
            gen_buffers: opt_proc_fn(egl, "glGenBuffers"),
            delete_buffers: opt_proc_fn(egl, "glDeleteBuffers"),
            bind_buffer: opt_proc_fn(egl, "glBindBuffer"),
            buffer_data: opt_proc_fn(egl, "glBufferData"),
            map_buffer_range: opt_proc_fn(egl, "glMapBufferRange"),
            unmap_buffer: opt_proc_fn(egl, "glUnmapBuffer"),
            flush: proc_fn(egl, "glFlush")?,
            finish: proc_fn(egl, "glFinish")?,
        })
    }
}

struct InFlightGuard(Arc<AtomicBool>, Arc<dyn Fn() + Send + Sync>);

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
        (self.1)();
    }
}

struct RingSlot {
    bo: *mut c_void,
    image: EGLImageKHR,
    texture: GLuint,
    fbo: GLuint,
    buffer: Arc<DmabufBuffer>,
    in_flight: Arc<AtomicBool>,
}

pub struct GpuVideoRing {
    libs: &'static GpuLibs,
    gl: GlFns,
    drm_file: std::fs::File,
    gbm: *mut c_void,
    display: EGLDisplay,
    context: EGLContext,
    has_dmabuf_modifiers: bool,
    fourcc: u32,
    modifiers: Vec<u64>,
    size: (u32, u32),
    slots: Vec<RingSlot>,
    retired: Vec<RingSlot>,
    next_slot: usize,
    sample_fbo: GLuint,
    sample_tex: GLuint,
    sample_pbos: [GLuint; 2],
    pbo_idx: usize,
    pbo_primed: bool,
}

pub unsafe extern "C" fn egl_get_proc_address(_ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    let Ok(libs) = load_libs() else {
        return ptr::null_mut();
    };
    if name.is_null() {
        return ptr::null_mut();
    }
    unsafe { (libs.egl.get_proc_address)(name) as *mut c_void }
}

fn pick_format(formats: &[(u32, u64)]) -> Option<(u32, Vec<u64>)> {
    for preferred in [
        DRM_FORMAT_XBGR8888,
        DRM_FORMAT_ABGR8888,
        DRM_FORMAT_XRGB8888,
        DRM_FORMAT_ARGB8888,
    ] {
        let mut mods: Vec<u64> = formats
            .iter()
            .filter(|(f, m)| *f == preferred && *m != DRM_FORMAT_MOD_INVALID)
            .map(|(_, m)| *m)
            .collect();
        mods.sort_unstable();
        mods.dedup();
        if !mods.is_empty() {
            return Some((preferred, mods));
        }
    }
    None
}

impl GpuVideoRing {
    pub fn try_new() -> Result<Self> {
        let target = import_target().ok_or_else(|| anyhow!("Rune Vulkan dmabuf import target unavailable"))?;
        let render_node = target
            .render_node
            .ok_or_else(|| anyhow!("Rune Vulkan device did not expose a DRM render node"))?;
        let formats = import_formats();
        let (fourcc, modifiers) = pick_format(&formats)
            .ok_or_else(|| anyhow!("no compatible RGB dmabuf format on Rune Vulkan device"))?;
        let libs = load_libs()?;
        let drm_file = OpenOptions::new().read(true).write(true).open(&render_node)?;
        unsafe {
            let gbm = (libs.gbm.create_device)(drm_file.as_raw_fd());
            if gbm.is_null() {
                return Err(anyhow!("gbm_create_device failed for {render_node}"));
            }
            let display = match (libs.egl.get_platform_display_ext, libs.egl.get_platform_display) {
                (Some(f), _) => f(EGL_PLATFORM_GBM_KHR, gbm, ptr::null()),
                (None, Some(f)) => f(EGL_PLATFORM_GBM_KHR, gbm, ptr::null()),
                (None, None) => {
                    (libs.gbm.device_destroy)(gbm);
                    return Err(anyhow!("EGL platform GBM display extension unavailable"));
                }
            };
            if display.is_null() {
                (libs.gbm.device_destroy)(gbm);
                return Err(anyhow!("EGL display creation failed"));
            }
            let (mut major, mut minor) = (0, 0);
            if (libs.egl.initialize)(display, &mut major, &mut minor) == EGL_FALSE {
                (libs.gbm.device_destroy)(gbm);
                return Err(anyhow!("eglInitialize failed"));
            }
            let ext_ptr = (libs.egl.query_string)(display, EGL_EXTENSIONS);
            let ext_str = if ext_ptr.is_null() {
                ""
            } else {
                CStr::from_ptr(ext_ptr).to_str().unwrap_or("")
            };
            let has_dmabuf_modifiers = ext_str
                .split_whitespace()
                .any(|e| e == "EGL_EXT_image_dma_buf_import_modifiers");
            let context = match Self::create_context(libs, display) {
                Ok(ctx) => ctx,
                Err(e) => {
                    (libs.egl.terminate)(display);
                    (libs.gbm.device_destroy)(gbm);
                    return Err(e);
                }
            };
            if (libs.egl.make_current)(display, ptr::null_mut(), ptr::null_mut(), context) == EGL_FALSE {
                (libs.egl.destroy_context)(display, context);
                (libs.egl.terminate)(display);
                (libs.gbm.device_destroy)(gbm);
                return Err(anyhow!("eglMakeCurrent failed"));
            }
            let gl = match load_gl(&libs.egl) {
                Ok(gl) => gl,
                Err(e) => {
                    (libs.egl.make_current)(display, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
                    (libs.egl.destroy_context)(display, context);
                    (libs.egl.terminate)(display);
                    (libs.gbm.device_destroy)(gbm);
                    return Err(e);
                }
            };
            let (mut sample_tex, mut sample_fbo) = (0, 0);
            (gl.gen_textures)(1, &mut sample_tex);
            (gl.bind_texture)(GL_TEXTURE_2D, sample_tex);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
            (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
            (gl.tex_image_2d)(
                GL_TEXTURE_2D,
                0,
                GL_RGBA8,
                SAMPLE_W as GLsizei,
                SAMPLE_H as GLsizei,
                0,
                GL_RGBA,
                GL_UNSIGNED_BYTE,
                ptr::null(),
            );
            (gl.gen_framebuffers)(1, &mut sample_fbo);
            (gl.bind_framebuffer)(GL_FRAMEBUFFER, sample_fbo);
            (gl.framebuffer_texture_2d)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, sample_tex, 0);
            let sample_status = (gl.check_framebuffer_status)(GL_FRAMEBUFFER);
            (gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
            (gl.bind_texture)(GL_TEXTURE_2D, 0);
            if sample_status != GL_FRAMEBUFFER_COMPLETE {
                (gl.delete_framebuffers)(1, &sample_fbo);
                (gl.delete_textures)(1, &sample_tex);
                (libs.egl.make_current)(display, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
                (libs.egl.destroy_context)(display, context);
                (libs.egl.terminate)(display);
                (libs.gbm.device_destroy)(gbm);
                return Err(anyhow!("sample FBO incomplete: 0x{sample_status:x}"));
            }

            let mut sample_pbos = [0u32; 2];
            if let (Some(gen_bufs), Some(bind_buf), Some(buf_data)) = (gl.gen_buffers, gl.bind_buffer, gl.buffer_data) {
                if gl.map_buffer_range.is_some() && gl.unmap_buffer.is_some() && gl.delete_buffers.is_some() {
                    gen_bufs(2, sample_pbos.as_mut_ptr());
                    let bytes = (SAMPLE_W * SAMPLE_H * 4) as GLsizeiptr;
                    for &pbo in &sample_pbos {
                        bind_buf(GL_PIXEL_PACK_BUFFER, pbo);
                        buf_data(GL_PIXEL_PACK_BUFFER, bytes, ptr::null(), GL_STREAM_READ);
                    }
                    bind_buf(GL_PIXEL_PACK_BUFFER, 0);
                }
            }

            Ok(Self {
                libs,
                gl,
                drm_file,
                gbm,
                display,
                context,
                has_dmabuf_modifiers,
                fourcc,
                modifiers,
                size: (0, 0),
                slots: Vec::new(),
                retired: Vec::new(),
                next_slot: 0,
                sample_fbo,
                sample_tex,
                sample_pbos,
                pbo_idx: 0,
                pbo_primed: false,
            })
        }
    }

    pub fn drm_fd(&self) -> c_int {
        self.drm_file.as_raw_fd()
    }

    unsafe fn create_context(libs: &GpuLibs, display: EGLDisplay) -> Result<EGLContext> {
        let attempts: &[(EGLenum, &[EGLint], &[EGLint])] = &[
            (
                EGL_OPENGL_API,
                &[EGL_SURFACE_TYPE, 0, EGL_RENDERABLE_TYPE, EGL_OPENGL_BIT, EGL_NONE],
                &[
                    EGL_CONTEXT_MAJOR_VERSION,
                    3,
                    EGL_CONTEXT_MINOR_VERSION,
                    3,
                    EGL_CONTEXT_OPENGL_PROFILE_MASK,
                    EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT,
                    EGL_NONE,
                ],
            ),
            (
                EGL_OPENGL_ES_API,
                &[EGL_SURFACE_TYPE, 0, EGL_RENDERABLE_TYPE, EGL_OPENGL_ES3_BIT, EGL_NONE],
                &[EGL_CONTEXT_MAJOR_VERSION, 3, EGL_NONE],
            ),
        ];
        for (api, cfg_attribs, ctx_attribs) in attempts {
            if unsafe { (libs.egl.bind_api)(*api) } == EGL_FALSE {
                continue;
            }
            let mut config: EGLConfig = ptr::null_mut();
            let mut count: EGLint = 0;
            let _ = unsafe { (libs.egl.choose_config)(display, cfg_attribs.as_ptr(), &mut config, 1, &mut count) };
            let chosen = if count > 0 { config } else { ptr::null_mut() };
            let ctx = unsafe { (libs.egl.create_context)(display, chosen, ptr::null_mut(), ctx_attribs.as_ptr()) };
            if !ctx.is_null() {
                return Ok(ctx);
            }
        }
        Err(anyhow!("failed to create headless OpenGL/GLES3 EGL context"))
    }

    pub fn ensure_size(&mut self, width: u32, height: u32) -> Result<()> {
        self.reap_retired();
        if self.size == (width, height) && self.slots.len() >= RING_SLOTS {
            return Ok(());
        }
        let mut new_slots = Vec::with_capacity(RING_SLOTS);
        for _ in 0..RING_SLOTS {
            match self.alloc_slot(width, height) {
                Ok(slot) => new_slots.push(slot),
                Err(e) => {
                    for s in new_slots {
                        self.destroy_slot(s);
                    }
                    return Err(e);
                }
            }
        }
        self.retire_current_slots();
        self.slots = new_slots;
        self.size = (width, height);
        self.next_slot = 0;
        Ok(())
    }

    fn alloc_slot(&self, width: u32, height: u32) -> Result<RingSlot> {
        unsafe {
            let mut used_linear_fallback = false;
            let mut bo = ptr::null_mut();
            if self.has_dmabuf_modifiers {
                if let Some(create_mod2) = self.libs.gbm.bo_create_with_modifiers2 {
                    bo = create_mod2(
                        self.gbm,
                        width,
                        height,
                        self.fourcc,
                        self.modifiers.as_ptr(),
                        self.modifiers.len() as c_uint,
                        GBM_BO_USE_RENDERING,
                    );
                }
                if bo.is_null() {
                    if let Some(create_mod) = self.libs.gbm.bo_create_with_modifiers {
                        bo = create_mod(
                            self.gbm,
                            width,
                            height,
                            self.fourcc,
                            self.modifiers.as_ptr(),
                            self.modifiers.len() as c_uint,
                        );
                    }
                }
            }
            if bo.is_null() && self.modifiers.contains(&DRM_FORMAT_MOD_LINEAR) {
                used_linear_fallback = true;
                bo = (self.libs.gbm.bo_create)(
                    self.gbm,
                    width,
                    height,
                    self.fourcc,
                    GBM_BO_USE_RENDERING | GBM_BO_USE_LINEAR,
                );
            }
            if bo.is_null() {
                return Err(anyhow!("gbm_bo_create failed for {width}x{height}"));
            }
            let raw_modifier = self.libs.gbm.bo_get_modifier.map(|f| f(bo)).unwrap_or(DRM_FORMAT_MOD_INVALID);
            let modifier = if raw_modifier != DRM_FORMAT_MOD_INVALID {
                raw_modifier
            } else if used_linear_fallback {
                DRM_FORMAT_MOD_LINEAR
            } else {
                (self.libs.gbm.bo_destroy)(bo);
                return Err(anyhow!("gbm_bo_get_modifier returned invalid modifier"));
            };
            let plane_count = self
                .libs
                .gbm
                .bo_get_plane_count
                .map(|f| f(bo).clamp(1, 4))
                .unwrap_or(1) as usize;
            let mut planes = Vec::with_capacity(plane_count);
            let mut attribs: Vec<EGLint> = vec![
                EGL_WIDTH,
                width as EGLint,
                EGL_HEIGHT,
                height as EGLint,
                EGL_LINUX_DRM_FOURCC_EXT,
                self.fourcc as EGLint,
            ];
            let plane_keys = [
                (
                    EGL_DMA_BUF_PLANE0_FD_EXT,
                    EGL_DMA_BUF_PLANE0_OFFSET_EXT,
                    EGL_DMA_BUF_PLANE0_PITCH_EXT,
                    EGL_DMA_BUF_PLANE0_MODIFIER_LO_EXT,
                    EGL_DMA_BUF_PLANE0_MODIFIER_HI_EXT,
                ),
                (
                    EGL_DMA_BUF_PLANE1_FD_EXT,
                    EGL_DMA_BUF_PLANE1_OFFSET_EXT,
                    EGL_DMA_BUF_PLANE1_PITCH_EXT,
                    EGL_DMA_BUF_PLANE1_MODIFIER_LO_EXT,
                    EGL_DMA_BUF_PLANE1_MODIFIER_HI_EXT,
                ),
                (
                    EGL_DMA_BUF_PLANE2_FD_EXT,
                    EGL_DMA_BUF_PLANE2_OFFSET_EXT,
                    EGL_DMA_BUF_PLANE2_PITCH_EXT,
                    EGL_DMA_BUF_PLANE2_MODIFIER_LO_EXT,
                    EGL_DMA_BUF_PLANE2_MODIFIER_HI_EXT,
                ),
                (
                    EGL_DMA_BUF_PLANE3_FD_EXT,
                    EGL_DMA_BUF_PLANE3_OFFSET_EXT,
                    EGL_DMA_BUF_PLANE3_PITCH_EXT,
                    EGL_DMA_BUF_PLANE3_MODIFIER_LO_EXT,
                    EGL_DMA_BUF_PLANE3_MODIFIER_HI_EXT,
                ),
            ];
            for p in 0..plane_count {
                let raw_fd = if let Some(fd_for_plane) = self.libs.gbm.bo_get_fd_for_plane {
                    fd_for_plane(bo, p as c_int)
                } else {
                    (self.libs.gbm.bo_get_fd)(bo)
                };
                if raw_fd < 0 {
                    (self.libs.gbm.bo_destroy)(bo);
                    return Err(anyhow!("gbm_bo_get_fd failed"));
                }
                let fd = OwnedFd::from_raw_fd(raw_fd);
                let stride = self
                    .libs
                    .gbm
                    .bo_get_stride_for_plane
                    .map(|f| f(bo, p as c_int))
                    .unwrap_or_else(|| (self.libs.gbm.bo_get_stride)(bo));
                let offset = self.libs.gbm.bo_get_offset.map(|f| f(bo, p as c_int)).unwrap_or(0);
                let (k_fd, k_off, k_pitch, k_lo, k_hi) = plane_keys[p];
                attribs.extend_from_slice(&[k_fd, fd.as_raw_fd(), k_off, offset as EGLint, k_pitch, stride as EGLint]);
                if self.has_dmabuf_modifiers {
                    attribs.extend_from_slice(&[
                        k_lo,
                        (modifier & 0xFFFF_FFFF) as u32 as EGLint,
                        k_hi,
                        (modifier >> 32) as u32 as EGLint,
                    ]);
                }
                planes.push(DmabufPlane {
                    fd,
                    offset,
                    stride,
                    modifier,
                });
            }
            attribs.push(EGL_NONE);
            let image = (self.libs.egl.create_image_khr)(
                self.display,
                ptr::null_mut(),
                EGL_LINUX_DMA_BUF_EXT,
                ptr::null_mut(),
                attribs.as_ptr(),
            );
            if image.is_null() {
                (self.libs.gbm.bo_destroy)(bo);
                return Err(anyhow!("eglCreateImageKHR dmabuf import failed"));
            }
            let buffer = match DmabufBuffer::from_planes(planes, [width, height], self.fourcc) {
                Ok(b) => Arc::new(b),
                Err(e) => {
                    (self.libs.egl.destroy_image_khr)(self.display, image);
                    (self.libs.gbm.bo_destroy)(bo);
                    return Err(anyhow!("DmabufBuffer validation failed: {e}"));
                }
            };
            let (mut texture, mut fbo) = (0, 0);
            while (self.gl.get_error)() != GL_NO_ERROR {}
            (self.gl.gen_textures)(1, &mut texture);
            (self.gl.bind_texture)(GL_TEXTURE_2D, texture);
            (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
            (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
            (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
            (self.gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            (self.gl.egl_image_target_texture_2d)(GL_TEXTURE_2D, image);
            let tex_err = (self.gl.get_error)();
            (self.gl.gen_framebuffers)(1, &mut fbo);
            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, fbo);
            (self.gl.framebuffer_texture_2d)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, texture, 0);
            let status = (self.gl.check_framebuffer_status)(GL_FRAMEBUFFER);
            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
            (self.gl.bind_texture)(GL_TEXTURE_2D, 0);
            if tex_err != GL_NO_ERROR || status != GL_FRAMEBUFFER_COMPLETE {
                (self.gl.delete_framebuffers)(1, &fbo);
                (self.gl.delete_textures)(1, &texture);
                (self.libs.egl.destroy_image_khr)(self.display, image);
                (self.libs.gbm.bo_destroy)(bo);
                return Err(anyhow!("dmabuf FBO incomplete: err=0x{tex_err:x} status=0x{status:x}"));
            }
            Ok(RingSlot {
                bo,
                image,
                texture,
                fbo,
                buffer,
                in_flight: Arc::new(AtomicBool::new(false)),
            })
        }
    }

    pub fn acquire_slot(&mut self) -> Option<(usize, c_int)> {
        self.reap_retired();
        if self.slots.is_empty() {
            return None;
        }
        for offset in 0..self.slots.len() {
            let idx = (self.next_slot + offset) % self.slots.len();
            if !self.slots[idx].in_flight.load(Ordering::Acquire) {
                self.next_slot = (idx + 1) % self.slots.len();
                return Some((idx, self.slots[idx].fbo as c_int));
            }
        }
        if self.slots.len() < MAX_RING_SLOTS && self.size.0 > 0 && self.size.1 > 0 {
            if let Ok(slot) = self.alloc_slot(self.size.0, self.size.1) {
                let idx = self.slots.len();
                let fbo = slot.fbo as c_int;
                self.slots.push(slot);
                self.next_slot = (idx + 1) % self.slots.len();
                return Some((idx, fbo));
            }
        }
        None
    }

    pub fn has_free_slot(&self) -> bool {
        self.slots
            .iter()
            .any(|s| !s.in_flight.load(Ordering::Acquire))
    }

    unsafe fn sanitize_sample_state(&self) {
        unsafe {
            (self.gl.disable)(GL_SCISSOR_TEST);
            (self.gl.disable)(GL_FRAMEBUFFER_SRGB);
            let _ = (self.gl.get_error)();
            (self.gl.pixel_storei)(GL_PACK_ALIGNMENT, 4);
            (self.gl.pixel_storei)(GL_PACK_ROW_LENGTH, 0);
            (self.gl.pixel_storei)(GL_PACK_SKIP_PIXELS, 0);
            (self.gl.pixel_storei)(GL_PACK_SKIP_ROWS, 0);
            if let Some(bind_buf) = self.gl.bind_buffer {
                bind_buf(GL_PIXEL_PACK_BUFFER, 0);
            }
        }
    }

    pub fn sample_small(&mut self, slot_idx: usize) -> Option<Vec<u8>> {
        let len = (SAMPLE_W * SAMPLE_H * 4) as usize;
        let (w, h) = self.size;
        if w == 0 || h == 0 || slot_idx >= self.slots.len() {
            return None;
        }
        unsafe {
            self.sanitize_sample_state();
        }
        if self.sample_pbos[0] != 0 {
            if let (Some(bind_buf), Some(map_range), Some(unmap_buf)) =
                (self.gl.bind_buffer, self.gl.map_buffer_range, self.gl.unmap_buffer)
            {
                let mut prev_rgba = None;
                unsafe {
                    if self.pbo_primed {
                        bind_buf(GL_PIXEL_PACK_BUFFER, self.sample_pbos[self.pbo_idx]);
                        let ptr = map_range(GL_PIXEL_PACK_BUFFER, 0, len as GLsizeiptr, GL_MAP_READ_BIT);
                        if !ptr.is_null() {
                            let mut out = vec![0u8; len];
                            ptr::copy_nonoverlapping(ptr as *const u8, out.as_mut_ptr(), len);
                            unmap_buf(GL_PIXEL_PACK_BUFFER);
                            prev_rgba = Some(out);
                        }
                    }
                    let next = 1 - self.pbo_idx;
                    (self.gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, self.slots[slot_idx].fbo);
                    (self.gl.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, self.sample_fbo);
                    (self.gl.blit_framebuffer)(
                        0,
                        0,
                        w as GLint,
                        h as GLint,
                        0,
                        0,
                        SAMPLE_W as GLint,
                        SAMPLE_H as GLint,
                        GL_COLOR_BUFFER_BIT,
                        GL_LINEAR as GLenum,
                    );
                    (self.gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, self.sample_fbo);
                    bind_buf(GL_PIXEL_PACK_BUFFER, self.sample_pbos[next]);
                    (self.gl.read_pixels)(
                        0,
                        0,
                        SAMPLE_W as GLsizei,
                        SAMPLE_H as GLsizei,
                        GL_RGBA,
                        GL_UNSIGNED_BYTE,
                        ptr::null_mut(),
                    );
                    bind_buf(GL_PIXEL_PACK_BUFFER, 0);
                    (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
                    self.pbo_idx = next;
                    self.pbo_primed = true;
                }
                return prev_rgba;
            }
        }
        let mut rgba = vec![0u8; len];
        unsafe {
            (self.gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, self.slots[slot_idx].fbo);
            (self.gl.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, self.sample_fbo);
            (self.gl.blit_framebuffer)(
                0,
                0,
                w as GLint,
                h as GLint,
                0,
                0,
                SAMPLE_W as GLint,
                SAMPLE_H as GLint,
                GL_COLOR_BUFFER_BIT,
                GL_LINEAR as GLenum,
            );
            (self.gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, self.sample_fbo);
            (self.gl.read_pixels)(
                0,
                0,
                SAMPLE_W as GLsizei,
                SAMPLE_H as GLsizei,
                GL_RGBA,
                GL_UNSIGNED_BYTE,
                rgba.as_mut_ptr() as *mut c_void,
            );
            (self.gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
        }
        Some(rgba)
    }

    pub fn finish_slot(
        &self,
        slot_idx: usize,
        import_failed: Arc<AtomicBool>,
        on_release: Arc<dyn Fn() + Send + Sync>,
        on_import_failed: Arc<dyn Fn() + Send + Sync>,
    ) -> Dmabuf {
        let slot = &self.slots[slot_idx];
        let fence_fd = unsafe {
            if let (Some(create_sync), Some(destroy_sync), Some(dup_fd)) = (
                self.libs.egl.create_sync_khr,
                self.libs.egl.destroy_sync_khr,
                self.libs.egl.dup_native_fence_fd,
            ) {
                let sync = create_sync(self.display, EGL_SYNC_NATIVE_FENCE_ANDROID, ptr::null());
                (self.gl.flush)();
                if !sync.is_null() {
                    let fd = dup_fd(self.display, sync);
                    destroy_sync(self.display, sync);
                    if fd >= 0 {
                        Some(OwnedFd::from_raw_fd(fd))
                    } else {
                        (self.gl.finish)();
                        None
                    }
                } else {
                    (self.gl.finish)();
                    None
                }
            } else {
                (self.gl.finish)();
                None
            }
        };
        slot.in_flight.store(true, Ordering::Release);
        let guard = InFlightGuard(slot.in_flight.clone(), on_release);
        let mut dmabuf = Dmabuf::new(slot.buffer.clone()).on_read(move |res| {
            let _guard = guard;
            if res.is_err() {
                import_failed.store(true, Ordering::Release);
                on_import_failed();
            }
        });
        if let Some(fd) = fence_fd {
            dmabuf = dmabuf.acquire_fence(fd);
        }
        dmabuf
    }

    fn destroy_slot(&self, slot: RingSlot) {
        unsafe {
            (self.gl.delete_framebuffers)(1, &slot.fbo);
            (self.gl.delete_textures)(1, &slot.texture);
            (self.libs.egl.destroy_image_khr)(self.display, slot.image);
            (self.libs.gbm.bo_destroy)(slot.bo);
        }
    }

    fn reap_retired(&mut self) {
        if self.retired.is_empty() {
            return;
        }
        let mut keep = Vec::new();
        let mut free = Vec::new();
        for slot in self.retired.drain(..) {
            if slot.in_flight.load(Ordering::Acquire) {
                keep.push(slot);
            } else {
                free.push(slot);
            }
        }
        self.retired = keep;
        if !free.is_empty() {
            unsafe { (self.gl.finish)() };
            for slot in free {
                self.destroy_slot(slot);
            }
        }
    }

    fn retire_current_slots(&mut self) {
        let mut free = Vec::new();
        for slot in self.slots.drain(..) {
            if slot.in_flight.load(Ordering::Acquire) {
                self.retired.push(slot);
            } else {
                free.push(slot);
            }
        }
        if !free.is_empty() {
            unsafe { (self.gl.finish)() };
            for slot in free {
                self.destroy_slot(slot);
            }
        }
        self.size = (0, 0);
    }

    pub fn format_label(&self) -> String {
        let bytes = self.fourcc.to_le_bytes();
        let buf = [bytes[0], bytes[1], bytes[2], bytes[3], 0];
        let s = CStr::from_bytes_until_nul(&buf)
            .ok()
            .and_then(|c| c.to_str().ok())
            .unwrap_or("RGBX");
        format!("EGL/GBM dmabuf ({s})")
    }
}

impl Drop for GpuVideoRing {
    fn drop(&mut self) {
        unsafe { (self.gl.finish)() };
        for slot in std::mem::take(&mut self.slots) {
            self.destroy_slot(slot);
        }
        for slot in std::mem::take(&mut self.retired) {
            self.destroy_slot(slot);
        }
        unsafe {
            if self.sample_pbos[0] != 0 {
                if let Some(delete_buffers) = self.gl.delete_buffers {
                    delete_buffers(2, self.sample_pbos.as_ptr());
                }
            }
            (self.gl.delete_framebuffers)(1, &self.sample_fbo);
            (self.gl.delete_textures)(1, &self.sample_tex);
            (self.libs.egl.make_current)(self.display, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
            (self.libs.egl.destroy_context)(self.display, self.context);
            (self.libs.egl.terminate)(self.display);
            (self.libs.gbm.device_destroy)(self.gbm);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gl_state_constants_match_opengl_spec() {
        assert_eq!(GL_SCISSOR_TEST, 0x0C11);
        assert_eq!(GL_PACK_ROW_LENGTH, 0x0D02);
        assert_eq!(GL_PACK_SKIP_ROWS, 0x0D03);
        assert_eq!(GL_PACK_SKIP_PIXELS, 0x0D04);
        assert_eq!(GL_PACK_ALIGNMENT, 0x0D05);
        assert_eq!(GL_FRAMEBUFFER_SRGB, 0x8DB9);
        assert_eq!(GL_PIXEL_PACK_BUFFER, 0x88EB);
    }

    #[test]
    fn in_flight_guard_clears_flag_before_waking() {
        let in_flight = Arc::new(AtomicBool::new(true));
        let observed_free = Arc::new(AtomicBool::new(false));
        let flag_in_cb = in_flight.clone();
        let observed_in_cb = observed_free.clone();
        let guard = InFlightGuard(
            in_flight.clone(),
            Arc::new(move || {
                observed_in_cb.store(!flag_in_cb.load(Ordering::Acquire), Ordering::SeqCst);
            }),
        );
        drop(guard);
        assert!(!in_flight.load(Ordering::Acquire));
        assert!(observed_free.load(Ordering::Acquire));
    }
}
