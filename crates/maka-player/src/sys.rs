//! اعلان‌های خام libmpv.
//!
//! کتابخانه هنگام اجرا بارگذاری می‌شود، نه هنگام لینک؛ پس ساخت پروژه به فایل‌های
//! توسعهٔ mpv نیاز ندارد و نبود آن به یک پیام خطای روشن تبدیل می‌شود.
//! ساختارها و عددها از `mpv/client.h` و `mpv/render_gl.h` نسخهٔ ۲ آمده‌اند.

use std::ffi::{c_char, c_int, c_ulong, c_void};
use std::mem::ManuallyDrop;
use std::path::PathBuf;

use libloading::Library;

#[repr(C)]
pub struct MpvHandle {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct MpvRenderContext {
    _opaque: [u8; 0],
}

pub const FORMAT_STRING: c_int = 1;
pub const FORMAT_FLAG: c_int = 3;
pub const FORMAT_INT64: c_int = 4;
pub const FORMAT_DOUBLE: c_int = 5;
pub const FORMAT_NODE: c_int = 6;
pub const FORMAT_NODE_ARRAY: c_int = 7;
pub const FORMAT_NODE_MAP: c_int = 8;
pub const FORMAT_BYTE_ARRAY: c_int = 9;

/// مقدار یک گره؛ `format` می‌گوید کدام عضو معتبر است.
#[repr(C)]
pub union MpvNodeValue {
    pub string: *const c_char,
    pub flag: c_int,
    pub int64: i64,
    pub double: f64,
    pub list: *const MpvNodeList,
    pub bytes: *const MpvByteArray,
}

#[repr(C)]
pub struct MpvByteArray {
    pub data: *const c_void,
    pub size: usize,
}

#[repr(C)]
pub struct MpvNode {
    pub value: MpvNodeValue,
    pub format: c_int,
}

#[repr(C)]
pub struct MpvNodeList {
    pub num: c_int,
    pub values: *const MpvNode,
    /// فقط در نگاشت؛ در آرایه خالی است.
    pub keys: *const *const c_char,
}

pub const EVENT_NONE: c_int = 0;
pub const EVENT_LOG_MESSAGE: c_int = 2;
pub const EVENT_COMMAND_REPLY: c_int = 5;
pub const EVENT_START_FILE: c_int = 6;
pub const EVENT_END_FILE: c_int = 7;
pub const EVENT_FILE_LOADED: c_int = 8;
pub const EVENT_PLAYBACK_RESTART: c_int = 21;
pub const EVENT_PROPERTY_CHANGE: c_int = 22;

pub const END_FILE_ERROR: c_int = 4;

#[repr(C)]
pub struct MpvEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvEventProperty {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvEventLogMessage {
    pub prefix: *const c_char,
    pub level: *const c_char,
    /// یک خط، همراه با `\n`
    pub text: *const c_char,
    pub log_level: c_int,
}

/// فقط دو فیلد اول ساختار اصلی؛ فقط از راه اشاره‌گر خوانده می‌شود.
#[repr(C)]
pub struct MpvEventEndFile {
    pub reason: c_int,
    pub error: c_int,
}

pub const RENDER_PARAM_INVALID: c_int = 0;
pub const RENDER_PARAM_API_TYPE: c_int = 1;
pub const RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
pub const RENDER_PARAM_OPENGL_FBO: c_int = 3;
pub const RENDER_PARAM_FLIP_Y: c_int = 4;
pub const RENDER_PARAM_NEXT_FRAME_INFO: c_int = 11;
pub const RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
pub const RENDER_PARAM_SW_SIZE: c_int = 17;
pub const RENDER_PARAM_SW_FORMAT: c_int = 18;
pub const RENDER_PARAM_SW_STRIDE: c_int = 19;
pub const RENDER_PARAM_SW_POINTER: c_int = 20;

#[repr(C)]
pub struct MpvRenderParam {
    pub kind: c_int,
    pub data: *mut c_void,
}

pub type GetProcAddress = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;
pub type Callback = unsafe extern "C" fn(*mut c_void);

#[repr(C)]
pub struct MpvOpenGLInitParams {
    pub get_proc_address: GetProcAddress,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct MpvOpenGLFbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

#[repr(C)]
#[derive(Default)]
pub struct MpvRenderFrameInfo {
    pub flags: u64,
    /// زمان نمایش، با ساعت [`Api::get_time_us`]
    pub target_time: i64,
}

/// صدایی که برنامه خودش به mpv می‌دهد؛ `mpv_stream_cb_info` در `mpv/stream_cb.h`
#[repr(C)]
pub struct MpvStreamInfo {
    pub cookie: *mut c_void,
    pub read: Option<unsafe extern "C" fn(*mut c_void, *mut c_char, u64) -> i64>,
    pub seek: Option<unsafe extern "C" fn(*mut c_void, i64) -> i64>,
    pub size: Option<unsafe extern "C" fn(*mut c_void) -> i64>,
    pub close: Option<Callback>,
    pub cancel: Option<Callback>,
}

pub type OpenStream = unsafe extern "C" fn(*mut c_void, *mut c_char, *mut MpvStreamInfo) -> c_int;

macro_rules! api {
    ($($field:ident = $symbol:literal: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        /// جدول تابع‌های libmpv.
        pub struct Api {
            $(pub $field: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            // اشاره‌گرهای بالا فقط تا وقتی کتابخانه باز است معتبرند.
            // نخ‌های داخلی libmpv گاهی کمی بعد از بستن پخش‌کننده تمام می‌شوند؛ اگر کتابخانه
            // زیر پایشان از حافظه برداشته شود، برنامه از کار می‌افتد. پس تا آخر می‌ماند.
            _library: ManuallyDrop<Library>,
        }

        impl Api {
            fn from_library(library: Library) -> Result<Self, libloading::Error> {
                // امضاها با سرآیندهای نسخهٔ ۲ یکی است و load() نسخه را بررسی می‌کند.
                unsafe {
                    Ok(Self {
                        $($field: *library.get($symbol)?,)*
                        _library: ManuallyDrop::new(library),
                    })
                }
            }
        }
    };
}

api! {
    client_api_version = b"mpv_client_api_version\0": fn() -> c_ulong;
    error_string = b"mpv_error_string\0": fn(c_int) -> *const c_char;
    create = b"mpv_create\0": fn() -> *mut MpvHandle;
    initialize = b"mpv_initialize\0": fn(*mut MpvHandle) -> c_int;
    terminate_destroy = b"mpv_terminate_destroy\0": fn(*mut MpvHandle);
    set_option_string = b"mpv_set_option_string\0":
        fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int;
    command_async = b"mpv_command_async\0":
        fn(*mut MpvHandle, u64, *const *const c_char) -> c_int;
    set_property_async = b"mpv_set_property_async\0":
        fn(*mut MpvHandle, u64, *const c_char, c_int, *mut c_void) -> c_int;
    get_property = b"mpv_get_property\0":
        fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int;
    observe_property = b"mpv_observe_property\0":
        fn(*mut MpvHandle, u64, *const c_char, c_int) -> c_int;
    stream_cb_add_ro = b"mpv_stream_cb_add_ro\0":
        fn(*mut MpvHandle, *const c_char, *mut c_void, OpenStream) -> c_int;
    request_log_messages = b"mpv_request_log_messages\0":
        fn(*mut MpvHandle, *const c_char) -> c_int;
    wait_event = b"mpv_wait_event\0": fn(*mut MpvHandle, f64) -> *mut MpvEvent;
    set_wakeup_callback = b"mpv_set_wakeup_callback\0":
        fn(*mut MpvHandle, Option<Callback>, *mut c_void);
    render_context_create = b"mpv_render_context_create\0":
        fn(*mut *mut MpvRenderContext, *mut MpvHandle, *mut MpvRenderParam) -> c_int;
    render_context_set_update_callback = b"mpv_render_context_set_update_callback\0":
        fn(*mut MpvRenderContext, Option<Callback>, *mut c_void);
    render_context_update = b"mpv_render_context_update\0": fn(*mut MpvRenderContext) -> u64;
    render_context_render = b"mpv_render_context_render\0":
        fn(*mut MpvRenderContext, *mut MpvRenderParam) -> c_int;
    render_context_get_info = b"mpv_render_context_get_info\0":
        fn(*mut MpvRenderContext, MpvRenderParam) -> c_int;
    get_time_us = b"mpv_get_time_us\0": fn(*mut MpvHandle) -> i64;
    render_context_report_swap = b"mpv_render_context_report_swap\0": fn(*mut MpvRenderContext);
    render_context_free = b"mpv_render_context_free\0": fn(*mut MpvRenderContext);
}

const LIBRARY_NAMES: &[&str] = if cfg!(windows) {
    &["libmpv-2.dll", "mpv-2.dll"]
} else if cfg!(target_os = "macos") {
    &["libmpv.2.dylib", "libmpv.dylib"]
} else {
    &["libmpv.so.2", "libmpv.so"]
};

/// کنار فایل اجرایی مقدم است تا نسخهٔ همراه برنامه استفاده شود.
fn candidates() -> Vec<PathBuf> {
    let beside_exe = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from));
    let local = LIBRARY_NAMES
        .iter()
        .filter_map(|name| beside_exe.as_ref().map(|dir| dir.join(name)))
        .filter(|path| path.is_file());
    local
        .chain(LIBRARY_NAMES.iter().map(PathBuf::from))
        .collect()
}

impl Api {
    pub fn load() -> Result<Self, String> {
        let mut last_error = String::new();
        for path in candidates() {
            // بارگذاری کتابخانه کد آغازین آن را اجرا می‌کند؛ نام‌ها ثابت‌اند.
            match unsafe { Library::new(&path) } {
                Ok(library) => {
                    let api = Self::from_library(library).map_err(|e| e.to_string())?;
                    let version = unsafe { (api.client_api_version)() };
                    if version >> 16 != 2 {
                        return Err(format!("libmpv API {} is not 2.x", version >> 16));
                    }
                    return Ok(api);
                }
                Err(e) => last_error = format!("{}: {e}", path.display()),
            }
        }
        Err(last_error)
    }
}
