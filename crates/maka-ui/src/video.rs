//! کشیدن فریم‌های mpv در بافت OpenGL و دادن آن به صحنهٔ Slint.

use std::collections::VecDeque;
use std::ffi::{CStr, c_void};
use std::num::NonZeroU32;

use glow::HasContext;
use maka_player::{Player, PlayerError, VideoRenderer};
use maka_video::{FRAGMENT, Look, VERTEX};
use slint::GraphicsAPI;

/// اندازهٔ نمونهٔ کوچکی که نمودار نور و رنگ از آن ساخته می‌شود.
const SAMPLE: (i32, i32) = (96, 54);

/// آنچه روی تصویر نشان داده می‌شود.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub look: Look,
    /// سمت چپ این مرز (۰ تا ۱) تصویر اصلی می‌ماند؛ بیشتر از ۱ یعنی همه‌جا.
    pub split: f32,
    pub zoom: f32,
    pub focus: (f32, f32),
    /// جای خود فیلم در تصویر: چپ، بالا، راست، پایین، بین ۰ و ۱
    pub frame: [f32; 4],
    /// اندازهٔ یک نقطهٔ فیلم روی نمایشگر
    pub dot: f32,
}

impl View {
    fn is_plain(&self) -> bool {
        self.zoom == 1.0 && (self.look.is_plain() || self.split > 1.0)
    }
}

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

/// برنامهٔ سایه‌زن اصلاح تصویر.
struct Pass {
    program: glow::Program,
    corners: glow::VertexArray,
    buffer: glow::Buffer,
}

impl Pass {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let program = gl.create_program()?;
            for (kind, source) in [
                (glow::VERTEX_SHADER, VERTEX),
                (glow::FRAGMENT_SHADER, FRAGMENT),
            ] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, source);
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    return Err(gl.get_shader_info_log(shader));
                }
                gl.attach_shader(program, shader);
                gl.delete_shader(shader);
            }
            gl.bind_attrib_location(program, 0, "corner");
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            let corners = gl.create_vertex_array()?;
            let buffer = gl.create_buffer()?;
            gl.bind_vertex_array(Some(corners));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
            let square: Vec<u8> = [-1f32, -1., 1., -1., -1., 1., 1., 1.]
                .iter()
                .flat_map(|n| n.to_ne_bytes())
                .collect();
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &square, glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            Ok(Self {
                program,
                corners,
                buffer,
            })
        }
    }

    unsafe fn run(&self, gl: &glow::Context, from: &Target, to: &Target, view: &View) {
        unsafe {
            let (w, h) = to.size;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(to.fbo));
            gl.viewport(0, 0, w as i32, h as i32);
            for feature in [
                glow::BLEND,
                glow::SCISSOR_TEST,
                glow::DEPTH_TEST,
                glow::STENCIL_TEST,
                glow::CULL_FACE,
            ] {
                gl.disable(feature);
            }
            gl.color_mask(true, true, true, true);
            gl.use_program(Some(self.program));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(from.texture));
            let place = |name| gl.get_uniform_location(self.program, name);
            gl.uniform_1_i32(place("film").as_ref(), 0);
            gl.uniform_2_f32(
                place("texel").as_ref(),
                view.dot / w as f32,
                view.dot / h as f32,
            );
            gl.uniform_1_f32(place("split").as_ref(), view.split);
            gl.uniform_1_f32(place("zoom").as_ref(), view.zoom);
            gl.uniform_2_f32(place("focus").as_ref(), view.focus.0, view.focus.1);
            let [left, top, right, bottom] = view.frame;
            gl.uniform_4_f32(place("frame").as_ref(), left, top, right, bottom);
            for (name, value) in view.look.uniforms() {
                gl.uniform_1_f32(place(name).as_ref(), value);
            }
            gl.bind_vertex_array(Some(self.corners));
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            gl.bind_vertex_array(None);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.use_program(None);
        }
    }

    unsafe fn delete(self, gl: &glow::Context) {
        unsafe {
            gl.delete_program(self.program);
            gl.delete_vertex_array(self.corners);
            gl.delete_buffer(self.buffer);
        }
    }
}

/// آماده کردن بافتی با همین اندازه.
unsafe fn fit<'a>(
    gl: &glow::Context,
    slot: &'a mut Option<Target>,
    size: (u32, u32),
) -> Result<&'a Target, String> {
    unsafe {
        if slot.as_ref().is_none_or(|t| t.size != size) {
            if let Some(old) = slot.take() {
                old.delete(gl);
            }
            *slot = Some(Target::new(gl, size)?);
        }
    }
    slot.as_ref().ok_or_else(String::new)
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
    /// فریم mpv پیش از اصلاح
    raw: Option<Target>,
    sample: Option<Target>,
    /// ساختن سایه‌زن اگر شکست بخورد، دوباره امتحان نمی‌شود.
    pass: Option<Result<Pass, String>>,
    drawn: Option<((u32, u32), View)>,
    clock: Clock,
}

/// زمان واقعی کار کارت گرافیک. جواب هر سنجش یکی دو فریم بعد می‌رسد و منتظر آن نمی‌مانیم.
struct Clock {
    /// `None` اگر کارت گرافیک زمان‌سنج نداشته باشد.
    free: Option<Vec<[glow::Query; 2]>>,
    running: VecDeque<[glow::Query; 2]>,
    /// فقط برای آزمایش: ضریبی که کارت کندتر یا تندتر را شبیه‌سازی می‌کند.
    factor: f64,
}

impl Clock {
    unsafe fn new(gl: &glow::Context) -> Self {
        let version = gl.version();
        let able = (version.major, version.minor) >= (3, 3) && !version.is_embedded;
        let pairs = (0..4).map(|_| unsafe { Ok([gl.create_query()?, gl.create_query()?]) });
        Self {
            free: able
                .then(|| pairs.collect::<Result<_, String>>().ok())
                .flatten(),
            running: VecDeque::new(),
            factor: std::env::var("MAKA_GPU_TIME")
                .ok()
                .and_then(|f| f.parse().ok())
                .unwrap_or(1.0),
        }
    }

    unsafe fn start(&mut self, gl: &glow::Context) -> Option<[glow::Query; 2]> {
        let pair = self.free.as_mut()?.pop()?;
        unsafe { gl.query_counter(pair[0], glow::TIMESTAMP) };
        Some(pair)
    }

    unsafe fn stop(&mut self, gl: &glow::Context, pair: Option<[glow::Query; 2]>) {
        if let Some(pair) = pair {
            unsafe { gl.query_counter(pair[1], glow::TIMESTAMP) };
            self.running.push_back(pair);
        }
    }

    /// سنجش‌هایی که جوابشان رسیده، بر حسب ثانیه
    unsafe fn read(&mut self, gl: &glow::Context) -> Vec<f64> {
        let mut times = Vec::new();
        while let Some(&[start, end]) = self.running.front() {
            unsafe {
                if gl.get_query_parameter_u32(end, glow::QUERY_RESULT_AVAILABLE) == 0 {
                    break;
                }
                let start = gl.get_query_parameter_u64(start, glow::QUERY_RESULT);
                let end = gl.get_query_parameter_u64(end, glow::QUERY_RESULT);
                times.push(end.saturating_sub(start) as f64 / 1e9 * self.factor);
            }
            let pair = self.running.pop_front();
            self.free.get_or_insert_default().extend(pair);
        }
        times
    }

    unsafe fn delete(self, gl: &glow::Context) {
        let pairs = self.free.into_iter().flatten().chain(self.running);
        for query in pairs.flatten() {
            unsafe { gl.delete_query(query) };
        }
    }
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
                clock: Clock::new(&gl),
                renderer: VideoRenderer::new(player, get_proc_address, on_frame)?,
                gl,
                targets: [None, None],
                next: 0,
                raw: None,
                sample: None,
                pass: None,
                drawn: None,
            })
        }
    }

    /// نام کارت گرافیک، و اینکه بازسازی با هوش مصنوعی روی آن اجرا می‌شود یا نه
    pub fn card(&self) -> (String, bool) {
        // زمینهٔ OpenGL مثل `new` فعال است.
        let name = unsafe { self.gl.get_parameter_string(glow::RENDERER) };
        let version = self.gl.version();
        // داشتن افزونهٔ GL_ARB_compute_shader کافی نیست: mpv زبان سایه‌زن را از نسخهٔ زمینه
        // می‌گیرد و شبکه‌ها در زبان پیش از ۴٫۳ ساخته نمی‌شوند.
        let able = !version.is_embedded && (version.major, version.minor) >= (4, 3);
        // نام‌ها دنباله‌هایی مثل «/PCIe/SSE2» و «(LLVM …)» دارند.
        let short = name.split(['/', '(']).next().unwrap_or_default().trim();
        (short.to_owned(), able)
    }

    /// زمان کشیدن فریم‌های تازهٔ فیلم که تا کنون معلوم شده، بر حسب ثانیه
    pub fn times(&mut self) -> Vec<f64> {
        // مثل draw فقط در RenderingState::BeforeRendering صدا زده می‌شود.
        unsafe { self.clock.read(&self.gl) }
    }

    /// اگر فریم تازه‌ای رسیده یا اندازه و تنظیم تصویر عوض شده باشد، تصویر تازه می‌دهد.
    ///
    /// بازترسیم‌های دیگر (حرکت موس، نوار زمان) همان تصویر قبلی را نگه می‌دارند تا
    /// پردازندهٔ گرافیک بیهوده کار نکند.
    pub fn draw(&mut self, size: (u32, u32), view: View) -> Result<Option<slint::Image>, String> {
        // has_new_frame وضعیت را هم مصرف می‌کند، پس همیشه صدا زده می‌شود.
        let new_frame = self.renderer.has_new_frame();
        if size.0 == 0 || size.1 == 0 || (!new_frame && self.drawn == Some((size, view))) {
            return Ok(None);
        }
        let gl = &self.gl;
        // زمینهٔ OpenGL در RenderingState::BeforeRendering فعال است.
        unsafe {
            let old_fbo = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let mut viewport = [0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            let target = fit(gl, &mut self.targets[self.next], size)?;
            let timing = if new_frame {
                self.clock.start(gl)
            } else {
                None
            };
            let pass = if view.is_plain() {
                None
            } else {
                let pass = self.pass.get_or_insert_with(|| {
                    Pass::new(gl).inspect_err(|e| eprintln!("picture shader: {e}"))
                });
                // بدون سایه‌زن، فیلم همان‌طور که هست دیده می‌شود.
                pass.as_ref().ok()
            };
            let rendered = match pass {
                None => self.renderer.render(target.fbo.0.get(), size.0, size.1),
                Some(pass) => {
                    let raw = fit(gl, &mut self.raw, size)?;
                    let rendered = self.renderer.render(raw.fbo.0.get(), size.0, size.1);
                    pass.run(gl, raw, target, &view);
                    rendered
                }
            };
            self.clock.stop(gl, timing);
            gl.bind_framebuffer(glow::FRAMEBUFFER, old_fbo);
            gl.viewport(viewport[0], viewport[1], viewport[2], viewport[3]);
            rendered.map_err(|e| e.to_string())?;

            self.next = 1 - self.next;
            self.drawn = Some((size, view));
            let id: NonZeroU32 = target.texture.0;
            Ok(Some(
                slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(id, size.into())
                    .build(),
            ))
        }
    }

    /// نقطه‌های RGBA نمونهٔ کوچکی از آخرین تصویر نمایش‌داده‌شده.
    pub fn sample(&mut self) -> Option<Vec<u8>> {
        let gl = &self.gl;
        let shown = self.targets[1 - self.next].as_ref()?;
        let (_, view) = self.drawn?;
        let (w, h) = (shown.size.0 as f32, shown.size.1 as f32);
        let [left, top, right, bottom] = view.frame;
        let mut pixels = vec![0; (SAMPLE.0 * SAMPLE.1 * 4) as usize];
        // مثل draw فقط در RenderingState::BeforeRendering صدا زده می‌شود.
        unsafe {
            let old_draw = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let old_read = gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING);
            let small = fit(gl, &mut self.sample, (SAMPLE.0 as u32, SAMPLE.1 as u32)).ok()?;
            gl.disable(glow::SCISSOR_TEST);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(shown.fbo));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(small.fbo));
            gl.blit_framebuffer(
                (left * w) as i32,
                (top * h) as i32,
                (right * w) as i32,
                (bottom * h) as i32,
                0,
                0,
                SAMPLE.0,
                SAMPLE.1,
                glow::COLOR_BUFFER_BIT,
                glow::LINEAR,
            );
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(small.fbo));
            gl.read_pixels(
                0,
                0,
                SAMPLE.0,
                SAMPLE.1,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            );
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, old_read);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, old_draw);
        }
        Some(pixels)
    }

    pub fn report_swap(&self) {
        self.renderer.report_swap();
    }

    /// باید از `RenderingState::RenderingTeardown` صدا زده شود.
    pub fn delete(self) {
        let [first, second] = self.targets;
        for target in [first, second, self.raw, self.sample].into_iter().flatten() {
            unsafe { target.delete(&self.gl) };
        }
        unsafe { self.clock.delete(&self.gl) };
        if let Some(Ok(pass)) = self.pass {
            unsafe { pass.delete(&self.gl) };
        }
    }
}
