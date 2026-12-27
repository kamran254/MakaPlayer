//! کشیدن فریم‌های mpv در بافت OpenGL و دادن آن به صحنهٔ Slint.

use std::ffi::{CStr, c_void};
use std::num::NonZeroU32;

use glow::HasContext;
use maka_player::{Player, PlayerError, VideoRenderer};
use slint::GraphicsAPI;

struct Target {
    texture: glow::Texture,
    fbo: glow::Framebuffer,
    size: (u32, u32),
}

impl Target {
    /// زمینهٔ OpenGL باید فعال باشد؛ bindingهای قبلی برگردانده می‌شوند.
    unsafe fn new(gl: &glow::Context, size: (u32, u32)) -> Result<Self, String> {
        unsafe {
            let old_texture = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
            let old_fbo = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let texture = gl.create_texture()?;
            let fbo = gl.create_framebuffer()?;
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
            Ok(Self { texture, fbo, size })
        }
    }

    unsafe fn delete(self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_texture(self.texture);
        }
    }
}

/// نشان دادن فریم بدون معطل کردن نخ رابط تا نوبت بعدی نمایشگر.
///
/// # Safety
/// زمینهٔ OpenGL پنجره باید فعال باشد.
#[cfg(windows)]
unsafe fn present_without_waiting(loader: &dyn Fn(&CStr) -> *const c_void) {
    type SwapInterval = unsafe extern "system" fn(i32) -> i32;
    let address = loader(c"wglSwapIntervalEXT");
    // wglGetProcAddress برای تابع ناموجود یکی از این مقدارها را می‌دهد.
    if !matches!(address as isize, -1..=3) {
        let set = unsafe { std::mem::transmute::<*const c_void, SwapInterval>(address) };
        println!("swap interval 0: {}", unsafe { set(0) });
    }
}

#[cfg(not(windows))]
unsafe fn present_without_waiting(_: &dyn Fn(&CStr) -> *const c_void) {}

pub struct Video {
    gl: glow::Context,
    renderer: VideoRenderer,
    // دو بافت، تا Slint هیچ‌وقت بافتی را که mpv در حال کشیدن آن است نخواند.
    targets: [Option<Target>; 2],
    next: usize,
    drawn_size: Option<(u32, u32)>,
}

impl Video {
    /// باید از `RenderingState::RenderingSetup` صدا زده شود که زمینهٔ OpenGL فعال است.
    pub fn new(
        player: &Player,
        api: &GraphicsAPI,
        on_frame: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, PlayerError> {
        let GraphicsAPI::NativeOpenGL { get_proc_address } = api else {
            return Err(PlayerError::Mpv("OpenGL لازم است".into()));
        };
        unsafe {
            let gl = glow::Context::from_loader_function_cstr(get_proc_address);
            if std::env::var_os("MAKA_STATS").is_some() {
                println!("OpenGL: {}", gl.get_parameter_string(glow::VERSION));
            }
            if std::env::var_os("MAKA_NO_VSYNC").is_some() {
                present_without_waiting(get_proc_address);
            }
            Ok(Self {
                renderer: VideoRenderer::new(player, get_proc_address, on_frame)?,
                gl,
                targets: [None, None],
                next: 0,
                drawn_size: None,
            })
        }
    }

    /// اگر فریم تازه‌ای رسیده یا اندازهٔ پنجره عوض شده باشد، تصویر تازه می‌دهد.
    ///
    /// بازترسیم‌های دیگر (حرکت موس، نوار زمان) همان تصویر قبلی را نگه می‌دارند تا
    /// پردازندهٔ گرافیک بیهوده کار نکند.
    pub fn draw(&mut self, size: (u32, u32)) -> Result<Option<slint::Image>, String> {
        // has_new_frame وضعیت را هم مصرف می‌کند، پس همیشه صدا زده می‌شود.
        let new_frame = self.renderer.has_new_frame();
        if size.0 == 0 || size.1 == 0 || (!new_frame && self.drawn_size == Some(size)) {
            return Ok(None);
        }
        let gl = &self.gl;
        let slot = &mut self.targets[self.next];
        // زمینهٔ OpenGL در RenderingState::BeforeRendering فعال است.
        unsafe {
            if slot.as_ref().is_none_or(|t| t.size != size) {
                if let Some(old) = slot.take() {
                    old.delete(gl);
                }
                *slot = Some(Target::new(gl, size)?);
            }
            let Some(target) = slot else {
                return Ok(None);
            };
            let old_fbo = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let mut viewport = [0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            let rendered = self.renderer.render(target.fbo.0.get(), size.0, size.1);
            gl.bind_framebuffer(glow::FRAMEBUFFER, old_fbo);
            gl.viewport(viewport[0], viewport[1], viewport[2], viewport[3]);
            rendered.map_err(|e| e.to_string())?;

            self.next = 1 - self.next;
            self.drawn_size = Some(size);
            let id: NonZeroU32 = target.texture.0;
            Ok(Some(
                slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(id, size.into())
                    .build(),
            ))
        }
    }

    pub fn report_swap(&self) {
        self.renderer.report_swap();
    }

    /// باید از `RenderingState::RenderingTeardown` صدا زده شود.
    pub fn delete(mut self) {
        for target in self.targets.iter_mut().filter_map(Option::take) {
            unsafe { target.delete(&self.gl) };
        }
    }
}
