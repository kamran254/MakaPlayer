//! کشیدن فریم‌های mpv در بافت OpenGL و دادن آن به صحنهٔ Slint.

use std::collections::VecDeque;
use std::ffi::{CStr, c_void};
use std::num::NonZeroU32;

use glow::HasContext;
use maka_player::{Player, PlayerError, VideoRenderer};
use maka_video::motion::Strain;
use maka_video::scene::Scenes;
use maka_video::{FRAGMENT, Look, VERTEX};
use slint::GraphicsAPI;

use crate::motion::{Glance, Motion, Smooth};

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
    /// فریم‌های میانی ساخته شود.
    pub smooth: Option<Smooth>,
    /// نور و رنگ هر صحنه، جدا
    pub scenes: bool,
}

pub struct Target {
    texture: glow::Texture,
    pub fbo: glow::Framebuffer,
    pub size: (u32, u32),
}

impl Target {
    /// زمینهٔ OpenGL باید فعال باشد؛ bindingهای قبلی برگردانده می‌شوند.
    ///
    /// `exact` برای نگه داشتن عددهاست، نه رنگ.
    pub unsafe fn new(gl: &glow::Context, size: (u32, u32), exact: bool) -> Result<Self, String> {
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
                (if exact { glow::RGBA16F } else { glow::RGBA }) as i32,
                size.0 as i32,
                size.1 as i32,
                0,
                glow::RGBA,
                if exact {
                    glow::FLOAT
                } else {
                    glow::UNSIGNED_BYTE
                },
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
            let whole = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::FRAMEBUFFER, old_fbo);
            gl.bind_texture(glow::TEXTURE_2D, old_texture);
            let target = Self { texture, fbo, size };
            if whole != glow::FRAMEBUFFER_COMPLETE {
                target.delete(gl);
                return Err(format!("framebuffer: {whole:#x}"));
            }
            Ok(target)
        }
    }

    /// کوچک‌شدهٔ بخش `frame` این تصویر در `small`
    pub unsafe fn shrink_into(&self, gl: &glow::Context, small: &Self, frame: [f32; 4]) {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let [left, top, right, bottom] = frame;
        unsafe {
            gl.disable(glow::SCISSOR_TEST);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.fbo));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(small.fbo));
            gl.blit_framebuffer(
                (left * w) as i32,
                (top * h) as i32,
                (right * w) as i32,
                (bottom * h) as i32,
                0,
                0,
                small.size.0 as i32,
                small.size.1 as i32,
                glow::COLOR_BUFFER_BIT,
                glow::LINEAR,
            );
        }
    }

    pub unsafe fn delete(self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_texture(self.texture);
        }
    }
}

/// یک برنامهٔ سایه‌زن که کل تصویر را می‌کشد.
pub struct Program {
    program: glow::Program,
    corners: glow::VertexArray,
    buffer: glow::Buffer,
}

/// بین [`Program::start`] و [`Program::draw`] ورودی‌ها داده می‌شوند.
impl Program {
    pub unsafe fn new(gl: &glow::Context, vertex: &str, fragment: &str) -> Result<Self, String> {
        unsafe {
            let program = gl.create_program()?;
            for (kind, source) in [
                (glow::VERTEX_SHADER, vertex),
                (glow::FRAGMENT_SHADER, fragment),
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

    pub unsafe fn start(&self, gl: &glow::Context, to: &Target) {
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(to.fbo));
            gl.viewport(0, 0, to.size.0 as i32, to.size.1 as i32);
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
        }
    }

    fn place(&self, gl: &glow::Context, name: &str) -> Option<glow::UniformLocation> {
        unsafe { gl.get_uniform_location(self.program, name) }
    }

    pub unsafe fn texture(&self, gl: &glow::Context, name: &str, slot: u32, from: &Target) {
        unsafe {
            gl.active_texture(glow::TEXTURE0 + slot);
            gl.bind_texture(glow::TEXTURE_2D, Some(from.texture));
            gl.uniform_1_i32(self.place(gl, name).as_ref(), slot as i32);
        }
    }

    pub unsafe fn number(&self, gl: &glow::Context, name: &str, value: i32) {
        unsafe { gl.uniform_1_i32(self.place(gl, name).as_ref(), value) }
    }

    pub unsafe fn float(&self, gl: &glow::Context, name: &str, value: f32) {
        unsafe { gl.uniform_1_f32(self.place(gl, name).as_ref(), value) }
    }

    /// اندازهٔ یک نقطه از تصویری به اندازهٔ `size`
    pub unsafe fn dot(&self, gl: &glow::Context, name: &str, size: (u32, u32)) {
        let (x, y) = (1.0 / size.0 as f32, 1.0 / size.1 as f32);
        unsafe { gl.uniform_2_f32(self.place(gl, name).as_ref(), x, y) }
    }

    pub unsafe fn draw(&self, gl: &glow::Context) {
        unsafe {
            gl.bind_vertex_array(Some(self.corners));
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            gl.bind_vertex_array(None);
            // Slint فقط اولین جا را پیش از هر کشیدن تنظیم می‌کند.
            for slot in (0..4).rev() {
                gl.active_texture(glow::TEXTURE0 + slot);
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
            gl.use_program(None);
        }
    }

    pub unsafe fn delete(self, gl: &glow::Context) {
        unsafe {
            gl.delete_program(self.program);
            gl.delete_vertex_array(self.corners);
            gl.delete_buffer(self.buffer);
        }
    }
}

/// اصلاح نور و رنگ `from` در `to`
unsafe fn correct(
    pass: &Program,
    gl: &glow::Context,
    from: &Target,
    to: &Target,
    view: &View,
    look: Look,
) {
    unsafe {
        pass.start(gl, to);
        pass.texture(gl, "film", 0, from);
        let place = |name| pass.place(gl, name);
        let (w, h) = (to.size.0 as f32, to.size.1 as f32);
        gl.uniform_2_f32(place("texel").as_ref(), view.dot / w, view.dot / h);
        gl.uniform_2_f32(place("focus").as_ref(), view.focus.0, view.focus.1);
        let [left, top, right, bottom] = view.frame;
        gl.uniform_4_f32(place("frame").as_ref(), left, top, right, bottom);
        pass.float(gl, "split", view.split);
        pass.float(gl, "zoom", view.zoom);
        for (name, value) in look.uniforms() {
            pass.float(gl, name, value);
        }
        pass.draw(gl);
    }
}

/// آماده کردن بافتی با همین اندازه.
pub unsafe fn fit<'a>(
    gl: &glow::Context,
    slot: &'a mut Option<Target>,
    size: (u32, u32),
) -> Result<&'a Target, String> {
    unsafe {
        if slot.as_ref().is_none_or(|t| t.size != size) {
            if let Some(old) = slot.take() {
                old.delete(gl);
            }
            *slot = Some(Target::new(gl, size, false)?);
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
    raw_is_latest: bool,
    sample: Option<Target>,
    /// ساختن سایه‌زن اگر شکست بخورد، دوباره امتحان نمی‌شود.
    pass: Option<Result<Program, String>>,
    drawn: Option<Drawn>,
    clock: Clock,
    motion: Option<Result<Motion, String>>,
    /// فریم میانی، پیش از اصلاح
    middle: Option<Target>,
    glance: Option<Result<Glance, String>>,
    scenes: Scenes,
    /// اصلاح صحنهٔ قبلی، تا وقتی فریم اول صحنهٔ تازه دیده شود
    previous: Option<Look>,
    strain: Strain,
    strained: bool,
    /// فریم‌های خود فیلم و فریم‌های میانی که تا کنون نشان داده شده‌اند
    shown: [u32; 2],
}

/// آخرین تصویری که داده شد
#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    size: (u32, u32),
    view: View,
    look: Look,
    part: f32,
}

/// زمان واقعی کار کارت گرافیک. جواب هر سنجش یکی دو فریم بعد می‌رسد و منتظر آن نمی‌مانیم.
struct Clock {
    /// `None` اگر کارت گرافیک زمان‌سنج نداشته باشد.
    free: Option<Vec<[glow::Query; 2]>>,
    /// همراه با این‌که فریم تازه‌ای از فیلم هم در آن کشیده شده است
    running: VecDeque<([glow::Query; 2], bool)>,
    /// فقط برای آزمایش: ضریبی که کارت کندتر یا تندتر را شبیه‌سازی می‌کند.
    factor: f64,
}

impl Clock {
    unsafe fn new(gl: &glow::Context) -> Self {
        let version = gl.version();
        let able = (version.major, version.minor) >= (3, 3) && !version.is_embedded;
        let pairs = (0..6).map(|_| unsafe { Ok([gl.create_query()?, gl.create_query()?]) });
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

    unsafe fn stop(&mut self, gl: &glow::Context, pair: Option<[glow::Query; 2]>, new: bool) {
        if let Some(pair) = pair {
            unsafe { gl.query_counter(pair[1], glow::TIMESTAMP) };
            self.running.push_back((pair, new));
        }
    }

    /// سنجش‌هایی که جوابشان رسیده، بر حسب ثانیه
    unsafe fn read(&mut self, gl: &glow::Context) -> Vec<(f64, bool)> {
        let mut times = Vec::new();
        while let Some(&([start, end], new)) = self.running.front() {
            unsafe {
                if gl.get_query_parameter_u32(end, glow::QUERY_RESULT_AVAILABLE) == 0 {
                    break;
                }
                let start = gl.get_query_parameter_u64(start, glow::QUERY_RESULT);
                let end = gl.get_query_parameter_u64(end, glow::QUERY_RESULT);
                let time = end.saturating_sub(start) as f64 / 1e9;
                times.push((time * self.factor, new));
            }
            let pair = self.running.pop_front();
            self.free.get_or_insert_default().extend(pair.map(|p| p.0));
        }
        times
    }

    unsafe fn delete(self, gl: &glow::Context) {
        let running = self.running.into_iter().map(|r| r.0);
        let pairs = self.free.into_iter().flatten().chain(running);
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
                raw_is_latest: false,
                sample: None,
                pass: None,
                drawn: None,
                motion: None,
                middle: None,
                glance: None,
                scenes: Scenes::default(),
                previous: None,
                strain: Strain::default(),
                strained: false,
                shown: [0; 2],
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
        let all = unsafe { self.clock.read(&self.gl) };
        if self.is_smoothing() {
            let now = self.renderer.now() as f64 / 1e6;
            self.strained |= self.strain.feed(all.iter().map(|t| t.0), now);
        }
        all.into_iter().filter(|t| t.1).map(|t| t.0).collect()
    }

    /// کارت گرافیک به ساختن فریم‌های میانی نمی‌رسد؛ هر بار فقط یک بار گفته می‌شود.
    pub fn is_strained(&mut self) -> bool {
        std::mem::take(&mut self.strained)
    }

    fn is_smoothing(&self) -> bool {
        self.drawn.is_some_and(|d| d.view.smooth.is_some())
    }

    /// تصویر بعدی از فیلم آماده نیست ولی چیزی برای کشیدن مانده است: فریم میانی یا اصلاح صحنهٔ تازه.
    pub fn is_unfinished(&self) -> bool {
        let looking = matches!(&self.glance, Some(Ok(g)) if g.is_asked());
        looking
            || self
                .drawn
                .is_some_and(|d| d.view.smooth.is_some() && d.part < 1.0)
    }

    /// خلاصه برای `MAKA_STATS`
    pub fn describe(&self) -> String {
        let [film, made] = self.shown;
        let look = self.drawn.map(|d| d.look).unwrap_or_default();
        format!("{film}+{made} look={:?}", look.uniforms().map(|u| u.1))
    }

    /// خطای ساختن فریم‌های میانی، اگر این کارت گرافیک از پسش برنمی‌آید
    pub fn smooth_problem(&self) -> Option<&str> {
        self.motion.as_ref()?.as_ref().err().map(String::as_str)
    }

    /// اگر فریم تازه‌ای رسیده یا اندازه و تنظیم تصویر عوض شده باشد، تصویر تازه می‌دهد.
    ///
    /// بازترسیم‌های دیگر (حرکت موس، نوار زمان) همان تصویر قبلی را نگه می‌دارند تا
    /// پردازندهٔ گرافیک بیهوده کار نکند.
    pub fn draw(&mut self, size: (u32, u32), view: View) -> Result<Option<slint::Image>, String> {
        // has_new_frame وضعیت را هم مصرف می‌کند، پس همیشه صدا زده می‌شود.
        let new_frame = self.renderer.has_new_frame();
        if size.0 == 0 || size.1 == 0 {
            return Ok(None);
        }
        // زمینهٔ OpenGL در RenderingState::BeforeRendering فعال است.
        unsafe {
            let gl = &self.gl;
            let old_fbo = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let mut viewport = [0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            let drawn = self.compose(size, view, new_frame);
            let gl = &self.gl;
            gl.bind_framebuffer(glow::FRAMEBUFFER, old_fbo);
            gl.viewport(viewport[0], viewport[1], viewport[2], viewport[3]);
            drawn
        }
    }

    /// اصلاح این لحظه: خواستهٔ بیننده و آنچه صحنه لازم دارد
    unsafe fn look(&mut self, view: &View, part: f32) -> Look {
        if !view.scenes {
            self.scenes.forget();
            self.previous = None;
            return view.look;
        }
        if let Some(Ok(glance)) = &mut self.glance
            && let Some(pixels) = unsafe { glance.answer(&self.gl) }
        {
            let before = self.scenes.look();
            let now = self.renderer.now() as f64 / 1e6;
            if self.scenes.see(&pixels, now) {
                self.previous = Some(before);
            }
        }
        // فریم میانی تا نیمهٔ راه هنوز از صحنهٔ قبلی است.
        let old = self.previous.filter(|_| part < 0.5);
        if old.is_none() {
            self.previous = None;
        }
        view.look.with(old.unwrap_or(self.scenes.look()))
    }

    unsafe fn compose(
        &mut self,
        size: (u32, u32),
        view: View,
        new_frame: bool,
    ) -> Result<Option<slint::Image>, String> {
        unsafe {
            if view.smooth.is_some() && self.motion.is_none() {
                let made = Motion::new(&self.gl);
                self.motion = Some(made.inspect_err(|e| eprintln!("motion shader: {e}")));
            }
            let smooth = view.smooth.filter(|_| matches!(self.motion, Some(Ok(_))));
            let resized = self
                .drawn
                .is_none_or(|d| d.size != size || d.view.smooth.is_some() != view.smooth.is_some());
            let split = view.split <= 1.0;
            let plain = view.zoom == 1.0 && !view.scenes && (view.look.is_plain() || !split);
            // فریمی که یکراست روی تصویر کشیده شده، برای اصلاح باید دوباره گرفته شود.
            let missing = !plain && smooth.is_none() && !self.raw_is_latest;
            let fresh = new_frame || resized || missing;
            let time = if new_frame {
                self.renderer.next_frame_time()
            } else {
                None
            };
            let now = self.renderer.now();
            let part = match (&self.motion, smooth) {
                (Some(Ok(motion)), Some(smooth)) if !fresh => motion.part(now, smooth.gentle),
                _ => 1.0,
            };
            let look = self.look(&view, part);
            let mut wanted = Drawn {
                size,
                view,
                look,
                part,
            };
            if !fresh && self.drawn == Some(wanted) {
                return Ok(None);
            }
            let gl = &self.gl;
            let timing = if fresh || smooth.is_some() {
                self.clock.start(gl)
            } else {
                None
            };
            let pass = if plain {
                None
            } else {
                let pass = self.pass.get_or_insert_with(|| {
                    Program::new(gl, VERTEX, FRAGMENT)
                        .inspect_err(|e| eprintln!("picture shader: {e}"))
                });
                // بدون سایه‌زن، فیلم همان‌طور که هست دیده می‌شود.
                pass.as_ref().ok()
            };
            let target = fit(gl, &mut self.targets[self.next], size)?;
            let mut rendered = Ok(());
            let film = match (&mut self.motion, smooth) {
                (Some(Ok(motion)), Some(smooth)) => {
                    if fresh {
                        self.raw_is_latest = false;
                        let place = motion.receive(gl, size, time)?;
                        rendered = self.renderer.render(place.fbo.0.get(), size.0, size.1);
                        motion.follow(gl, smooth.fineness)?;
                        wanted.part = motion.part(now, smooth.gentle);
                    }
                    Some(motion.picture(gl, &mut self.middle, wanted.part)?)
                }
                _ if pass.is_none() => {
                    rendered = self.renderer.render(target.fbo.0.get(), size.0, size.1);
                    self.raw_is_latest = false;
                    None
                }
                _ => {
                    let raw = fit(gl, &mut self.raw, size)?;
                    if fresh {
                        rendered = self.renderer.render(raw.fbo.0.get(), size.0, size.1);
                        self.raw_is_latest = true;
                    }
                    Some(raw)
                }
            };
            if let Some(film) = film {
                match pass {
                    Some(pass) => correct(pass, gl, film, target, &view, look),
                    None => film.shrink_into(gl, target, [0.0, 0.0, 1.0, 1.0]),
                }
            }
            if view.scenes && fresh {
                let glance = self.glance.get_or_insert_with(|| {
                    Glance::new(gl).inspect_err(|e| eprintln!("scene sample: {e}"))
                });
                let latest = match (&self.motion, smooth) {
                    (Some(Ok(motion)), Some(_)) => motion.latest(),
                    _ => self.raw.as_ref(),
                };
                if let (Ok(glance), Some(film)) = (glance, latest) {
                    glance.ask(gl, film, view.frame);
                }
            }
            self.clock.stop(gl, timing, new_frame);
            rendered.map_err(|e| e.to_string())?;

            self.shown[usize::from(!new_frame && wanted.part < 1.0)] += 1;
            let id: NonZeroU32 = target.texture.0;
            self.next = 1 - self.next;
            self.drawn = Some(wanted);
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
        let view = self.drawn?.view;
        let mut pixels = vec![0; (SAMPLE.0 * SAMPLE.1 * 4) as usize];
        // مثل draw فقط در RenderingState::BeforeRendering صدا زده می‌شود.
        unsafe {
            let old_draw = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let old_read = gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING);
            let small = fit(gl, &mut self.sample, (SAMPLE.0 as u32, SAMPLE.1 as u32)).ok()?;
            shown.shrink_into(gl, small, view.frame);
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
        let targets = [first, second, self.raw, self.sample, self.middle];
        for target in targets.into_iter().flatten() {
            unsafe { target.delete(&self.gl) };
        }
        if let Some(Ok(motion)) = self.motion {
            unsafe { motion.delete(&self.gl) };
        }
        if let Some(Ok(glance)) = self.glance {
            unsafe { glance.delete(&self.gl) };
        }
        unsafe { self.clock.delete(&self.gl) };
        if let Some(Ok(pass)) = self.pass {
            unsafe { pass.delete(&self.gl) };
        }
    }
}
