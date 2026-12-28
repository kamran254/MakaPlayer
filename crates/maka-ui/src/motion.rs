//! ساختن فریم‌های میانی روی کارت گرافیک، بین دو فریم آخر فیلم.

use glow::HasContext;
use maka_video::VERTEX;
use maka_video::motion::{
    BETWEEN, BETWEEN_VERTEX, DOUBT, DOUBT_SIZE, Fineness, SEARCH, SETTLE, SHRINK, levels, part,
};

use crate::video::{Program, Target, fit};

/// آنچه بیننده خواسته است.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Smooth {
    pub gentle: bool,
    pub fineness: Fineness,
}

pub struct Motion {
    shrink: Program,
    search: Program,
    settle: Program,
    doubt: Program,
    between: Program,
    films: [Option<Target>; 2],
    /// روشنی و رنگ کوچک‌شدهٔ همان دو فریم، از ریز به درشت
    small: [Vec<Target>; 2],
    /// جابه‌جایی‌ها در هر سطح، پیش و پس از حذف پاسخ‌های پرت
    found: Vec<[Target; 2]>,
    unsure: Target,
    /// زمان نمایش هر فریم
    times: [i64; 2],
    latest: usize,
    /// حرکت بین دو فریم پیدا شده است.
    ready: bool,
    layout: Option<((u32, u32), Fineness)>,
}

impl Motion {
    /// زمینهٔ OpenGL باید فعال باشد؛ در همهٔ تابع‌های این نوع همین‌طور است.
    pub unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            Ok(Self {
                shrink: Program::new(gl, VERTEX, SHRINK)?,
                search: Program::new(gl, VERTEX, SEARCH)?,
                settle: Program::new(gl, VERTEX, SETTLE)?,
                doubt: Program::new(gl, VERTEX, DOUBT)?,
                between: Program::new(gl, BETWEEN_VERTEX, BETWEEN)?,
                films: [None, None],
                small: [Vec::new(), Vec::new()],
                found: Vec::new(),
                unsure: Target::new(gl, DOUBT_SIZE, true)?,
                times: [0; 2],
                latest: 0,
                ready: false,
                layout: None,
            })
        }
    }

    /// جایی که فریم تازه باید کشیده شود. `time` زمان نمایش آن است و `None` یعنی همان فریم قبلی،
    /// با اندازه یا زیرنویسی دیگر.
    pub unsafe fn receive(
        &mut self,
        gl: &glow::Context,
        size: (u32, u32),
        time: Option<i64>,
    ) -> Result<&Target, String> {
        self.ready = false;
        if let Some(time) = time {
            self.latest = 1 - self.latest;
            self.times[self.latest] = time;
        }
        unsafe { fit(gl, &mut self.films[self.latest], size) }
    }

    /// پیدا کردن حرکت، بعد از کشیده شدن فریم تازه
    pub unsafe fn follow(&mut self, gl: &glow::Context, fineness: Fineness) -> Result<(), String> {
        let (new, old) = (self.latest, 1 - self.latest);
        let Some(film) = &self.films[new] else {
            return Ok(());
        };
        let size = film.size;
        unsafe {
            let fresh = self.layout != Some((size, fineness));
            if fresh {
                self.clear_levels(gl);
                for size in levels(size, fineness) {
                    for small in &mut self.small {
                        small.push(Target::new(gl, size, false)?);
                    }
                    let pair = [Target::new(gl, size, true)?, Target::new(gl, size, true)?];
                    self.found.push(pair);
                }
                self.layout = Some((size, fineness));
            }
            for which in [new, old] {
                // کوچک‌شدهٔ فریم قبلی از دفعهٔ پیش مانده است.
                if which == old && !fresh {
                    continue;
                }
                let Some(mut from) = self.films[which].as_ref() else {
                    continue;
                };
                for small in &self.small[which] {
                    self.shrink.start(gl, small);
                    self.shrink.texture(gl, "film", 0, from);
                    self.shrink.dot(gl, "texel", small.size);
                    self.shrink.draw(gl);
                    from = small;
                }
            }
            let same_size = self.films[old].as_ref().is_some_and(|f| f.size == size);
            let now = self.times[old];
            if !same_size || part(self.times[old], self.times[new], now, false).is_none() {
                return Ok(());
            }
            let mut wider: Option<&Target> = None;
            for (level, [raw, calm]) in self.found.iter().enumerate().rev() {
                let search = &self.search;
                search.start(gl, raw);
                search.texture(gl, "before", 0, &self.small[old][level]);
                search.texture(gl, "after", 1, &self.small[new][level]);
                search.texture(gl, "coarse", 2, wider.unwrap_or(&self.unsure));
                search.dot(gl, "texel", raw.size);
                search.dot(gl, "wide", wider.map_or(raw.size, |w| w.size));
                search.number(gl, "first", i32::from(wider.is_none()));
                search.draw(gl);
                self.settle.start(gl, calm);
                self.settle.texture(gl, "motion", 0, raw);
                self.settle.dot(gl, "texel", raw.size);
                self.settle.draw(gl);
                wider = Some(calm);
            }
            let Some(motion) = wider else { return Ok(()) };
            self.doubt.start(gl, &self.unsure);
            self.doubt.texture(gl, "motion", 0, motion);
            self.doubt.dot(gl, "texel", self.unsure.size);
            self.doubt.draw(gl);
        }
        self.ready = true;
        Ok(())
    }

    /// آخرین فریمی که از فیلم رسیده است
    pub fn latest(&self) -> Option<&Target> {
        self.films[self.latest].as_ref()
    }

    /// چه اندازه از راه تا فریم تازه مانده است؛ یک یعنی خود فریم تازه.
    pub fn part(&self, now: i64, gentle: bool) -> f32 {
        let (new, old) = (self.latest, 1 - self.latest);
        if !self.ready {
            return 1.0;
        }
        part(self.times[old], self.times[new], now, gentle).unwrap_or(1.0)
    }

    /// تصویر این لحظه؛ یا یکی از دو فریم است یا در `slot` ساخته می‌شود.
    pub unsafe fn picture<'a>(
        &'a self,
        gl: &glow::Context,
        slot: &'a mut Option<Target>,
        part: f32,
    ) -> Result<&'a Target, String> {
        let (new, old) = (self.latest, 1 - self.latest);
        let missing = || "no frame yet".to_owned();
        let after = self.films[new].as_ref().ok_or_else(missing)?;
        if part >= 1.0 {
            return Ok(after);
        }
        let before = self.films[old].as_ref().ok_or_else(missing)?;
        let motion = &self.found.first().ok_or_else(missing)?[1];
        if part <= 0.0 {
            return Ok(before);
        }
        unsafe {
            let made = fit(gl, slot, after.size)?;
            self.between.start(gl, made);
            self.between.texture(gl, "before", 0, before);
            self.between.texture(gl, "after", 1, after);
            self.between.texture(gl, "motion", 2, motion);
            self.between.texture(gl, "doubt", 3, &self.unsure);
            self.between.float(gl, "part", part);
            self.between.draw(gl);
            Ok(made)
        }
    }

    unsafe fn clear_levels(&mut self, gl: &glow::Context) {
        self.layout = None;
        let small = self.small.iter_mut().flat_map(std::mem::take);
        for target in small.chain(self.found.drain(..).flatten()) {
            unsafe { target.delete(gl) };
        }
    }

    pub unsafe fn delete(mut self, gl: &glow::Context) {
        unsafe {
            self.clear_levels(gl);
            self.unsure.delete(gl);
            for film in self.films.into_iter().flatten() {
                film.delete(gl);
            }
            for program in [
                self.shrink,
                self.search,
                self.settle,
                self.doubt,
                self.between,
            ] {
                program.delete(gl);
            }
        }
    }
}

/// نمونهٔ کوچکی از فیلم که بدون معطل کردن کارت گرافیک، کمی بعد خوانده می‌شود.
pub struct Glance {
    small: Target,
    buffer: glow::Buffer,
    asked: bool,
}

impl Glance {
    const SIZE: (u32, u32) = (
        maka_video::scene::SAMPLE.0 as u32,
        maka_video::scene::SAMPLE.1 as u32,
    );
    const BYTES: usize = (Self::SIZE.0 * Self::SIZE.1 * 4) as usize;

    pub unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let buffer = gl.create_buffer()?;
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(buffer));
            gl.buffer_data_size(
                glow::PIXEL_PACK_BUFFER,
                Self::BYTES as i32,
                glow::STREAM_READ,
            );
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
            Ok(Self {
                small: Target::new(gl, Self::SIZE, false)?,
                buffer,
                asked: false,
            })
        }
    }

    /// `frame` جای خود فیلم در تصویر است.
    pub unsafe fn ask(&mut self, gl: &glow::Context, film: &Target, frame: [f32; 4]) {
        unsafe {
            film.shrink_into(gl, &self.small, frame);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.small.fbo));
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(self.buffer));
            gl.read_pixels(
                0,
                0,
                Self::SIZE.0 as i32,
                Self::SIZE.1 as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::BufferOffset(0),
            );
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
        }
        self.asked = true;
    }

    pub unsafe fn answer(&mut self, gl: &glow::Context) -> Option<Vec<u8>> {
        if !std::mem::take(&mut self.asked) {
            return None;
        }
        let mut pixels = vec![0; Self::BYTES];
        unsafe {
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(self.buffer));
            gl.get_buffer_sub_data(glow::PIXEL_PACK_BUFFER, 0, &mut pixels);
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
        }
        Some(pixels)
    }

    pub fn is_asked(&self) -> bool {
        self.asked
    }

    pub unsafe fn delete(self, gl: &glow::Context) {
        unsafe {
            self.small.delete(gl);
            gl.delete_buffer(self.buffer);
        }
    }
}
