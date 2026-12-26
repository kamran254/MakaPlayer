//! نمونهٔ آزمایشی: نمایش خروجی libmpv داخل یک صحنهٔ Slint.
//!
//! mpv هر فریم را در یک بافت OpenGL می‌کشد و Slint همان بافت را مثل یک تصویر
//! معمولی نشان می‌دهد؛ پس کنترل‌ها می‌توانند روی ویدئو شناور باشند.

use std::cell::RefCell;
use std::error::Error;
use std::ffi::{CString, c_void};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::Duration;

use glow::HasContext;
use libmpv2::Mpv;
use libmpv2::render::{OpenGLInitParams, RenderContext, RenderParam, RenderParamApiType};
use slint::{ComponentHandle, GraphicsAPI, RenderingState, Timer, TimerMode};

slint::include_modules!();

struct Target {
    texture: glow::Texture,
    fbo: glow::Framebuffer,
    size: (u32, u32),
}

impl Target {
    fn new(gl: &glow::Context, size: (u32, u32)) -> Self {
        unsafe {
            let old_texture = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
            let old_fbo = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let texture = gl.create_texture().expect("texture");
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            for (name, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
            }
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA as i32,
                size.0 as i32,
                size.1 as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            let fbo = gl.create_framebuffer().expect("framebuffer");
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, old_fbo);
            gl.bind_texture(glow::TEXTURE_2D, old_texture);
            Self { texture, fbo, size }
        }
    }

    fn delete(self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_texture(self.texture);
        }
    }

    fn image(&self) -> slint::Image {
        let id: NonZeroU32 = self.texture.0;
        unsafe { slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(id, self.size.into()) }
            .build()
    }
}

struct Video {
    gl: glow::Context,
    mpv: RenderContext<'static>,
    // دو بافت، تا Slint هیچ‌وقت بافتی را که mpv در حال کشیدن آن است نخواند.
    targets: [Option<Target>; 2],
    next: usize,
}

impl Video {
    fn render(&mut self, size: (u32, u32)) -> slint::Image {
        let gl = &self.gl;
        let slot = &mut self.targets[self.next];
        if slot.as_ref().is_none_or(|t| t.size != size) {
            if let Some(old) = slot.take() {
                old.delete(gl);
            }
            *slot = Some(Target::new(gl, size));
        }
        let target = slot.as_ref().expect("target was just created");
        unsafe {
            let old_fbo = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let mut viewport = [0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            if let Err(e) = self.mpv.render::<()>(
                target.fbo.0.get() as i32,
                size.0 as i32,
                size.1 as i32,
                false,
            ) {
                eprintln!("mpv render: {e}");
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, old_fbo);
            gl.viewport(viewport[0], viewport[1], viewport[2], viewport[3]);
        }
        self.next = 1 - self.next;
        target.image()
    }
}

/// نشانی تابع‌های OpenGL پیش از ساخت زمینهٔ mpv از Slint گرفته می‌شود.
type Loader<'a> = &'a dyn Fn(&std::ffi::CStr) -> *const c_void;

thread_local! {
    static LOADER: RefCell<Option<*const Loader<'static>>> = const { RefCell::new(None) };
}

fn proc_address(_: &(), name: &str) -> *mut c_void {
    let name = CString::new(name).expect("GL function name");
    LOADER.with_borrow(|loader| match loader {
        // این اشاره‌گر فقط در طول create_render_context برقرار است.
        Some(loader) => unsafe { (**loader)(&name) as *mut c_void },
        None => std::ptr::null_mut(),
    })
}

fn create_video(mpv: &'static Mpv, api: &GraphicsAPI, window: slint::Weak<Main>) -> Video {
    let GraphicsAPI::NativeOpenGL { get_proc_address } = api else {
        panic!("this prototype needs Slint's OpenGL renderer");
    };
    let gl = unsafe { glow::Context::from_loader_function_cstr(|name| get_proc_address(name)) };
    let version = unsafe { gl.get_parameter_string(glow::VERSION) };
    println!("OpenGL: {version}");

    let loader: Loader = get_proc_address;
    let loader_ptr = (&raw const loader).cast::<Loader<'static>>();
    LOADER.set(Some(loader_ptr));
    let context = mpv.create_render_context([
        RenderParam::ApiType(RenderParamApiType::OpenGl),
        RenderParam::InitParams(OpenGLInitParams {
            get_proc_address: proc_address,
            ctx: (),
        }),
    ]);
    LOADER.set(None);
    let mut context = context.expect("create mpv render context");
    context.set_update_callback(move || {
        // از نخ mpv صدا زده می‌شود؛ فقط درخواست بازترسیم می‌فرستیم.
        let _ = window.upgrade_in_event_loop(|w| w.window().request_redraw());
    });
    Video {
        gl,
        mpv: context,
        targets: [None, None],
        next: 0,
    }
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn main() -> Result<(), Box<dyn Error>> {
    let file = std::env::args().nth(1).ok_or("usage: slint-mpv <video>")?;

    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("femtovg".into())
        .require_opengl()
        .select()?;
    let app = Main::new()?;

    // برای سادگی نمونه، mpv تا پایان برنامه زنده می‌ماند.
    let mpv: &'static Mpv = Box::leak(Box::new(Mpv::with_initializer(|init| {
        init.set_option("vo", "libmpv")?;
        init.set_option("hwdec", "auto-safe")?;
        init.set_option("sub-auto", "fuzzy")?;
        init.set_option("keep-open", "yes")?;
        // Slint خودش زمان نمایش را تعیین می‌کند؛ mpv نباید نخ رابط را معطل کند.
        init.set_option("video-timing-offset", 0i64)?;
        Ok(())
    })?));

    let video = Rc::new(RefCell::new(None::<Video>));
    let weak = app.as_weak();
    let path = file.clone();
    app.window().set_rendering_notifier({
        let video = video.clone();
        move |state, api| match state {
            RenderingState::RenderingSetup => {
                *video.borrow_mut() = Some(create_video(mpv, api, weak.clone()));
                if let Err(e) = mpv.command("loadfile", &[&path]) {
                    eprintln!("loadfile: {e}");
                }
            }
            RenderingState::BeforeRendering => {
                let (Some(app), Some(video)) = (weak.upgrade(), &mut *video.borrow_mut()) else {
                    return;
                };
                let size = (app.get_video_width(), app.get_video_height());
                if size.0 > 0 && size.1 > 0 {
                    app.set_frame(video.render((size.0 as u32, size.1 as u32)));
                }
            }
            RenderingState::AfterRendering => {
                if let Some(video) = &*video.borrow() {
                    video.mpv.report_swap();
                }
            }
            RenderingState::RenderingTeardown => {
                if let Some(mut video) = video.borrow_mut().take() {
                    for target in video.targets.iter_mut().filter_map(Option::take) {
                        target.delete(&video.gl);
                    }
                }
            }
            _ => {}
        }
    })?;

    app.set_file_name(
        std::path::Path::new(&file)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .as_ref()
            .into(),
    );
    app.on_toggle_pause(move || {
        if let Err(e) = mpv.command("cycle", &["pause"]) {
            eprintln!("pause: {e}");
        }
    });
    app.on_seek(move |to| {
        if let Err(e) = mpv.command("seek", &[&to.to_string(), "absolute"]) {
            eprintln!("seek: {e}");
        }
    });

    let timer = Timer::default();
    let weak = app.as_weak();
    timer.start(TimerMode::Repeated, Duration::from_millis(200), move || {
        let Some(app) = weak.upgrade() else { return };
        let position = mpv.get_property::<f64>("time-pos").unwrap_or(0.0);
        let duration = mpv.get_property::<f64>("duration").unwrap_or(0.0);
        app.set_position(position as f32);
        app.set_duration(duration as f32);
        app.set_paused(mpv.get_property::<bool>("pause").unwrap_or(false));
        app.set_time_text(format!("{} / {}", clock(position), clock(duration)).into());
        if std::env::var_os("MAKA_STATS").is_some() {
            let drops = mpv.get_property::<i64>("frame-drop-count").unwrap_or(-1);
            let delayed = mpv
                .get_property::<i64>("vo-delayed-frame-count")
                .unwrap_or(-1);
            println!("t={position:.2} dropped={drops} delayed={delayed}");
        }
    });

    app.run()?;
    Ok(())
}
