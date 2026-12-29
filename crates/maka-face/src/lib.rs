//! پیدا کردن چهره‌ها در تصویر و سنجیدن این که دو چهره مال یک نفرند یا نه، بدون اینترنت.
//!
//! هر دو مدل از OpenCV Zoo هستند: YuNet با مجوز MIT و SFace با مجوز Apache 2.0. این بخش نام
//! کسی را نمی‌داند؛ فقط می‌گوید یک چهره به کدام یک از تصویرهایی که دارد شبیه است.

mod find;
mod know;
mod layers;

pub use find::{Face, Finder};
pub use know::{Knower, Model, Print, likeness, model};

/// تصویری با چهار بایت برای هر پیکسل؛ چهارمی به کار نمی‌آید.
#[derive(Debug, Clone, Copy)]
pub struct Picture<'a> {
    width: usize,
    height: usize,
    rgba: &'a [u8],
}

impl<'a> Picture<'a> {
    /// `None` یعنی اندازه با تعداد بایت‌ها جور نیست.
    pub fn new(width: usize, height: usize, rgba: &'a [u8]) -> Option<Self> {
        (width * height * 4 == rgba.len()).then_some(Self {
            width,
            height,
            rgba,
        })
    }

    fn pixel(&self, x: isize, y: isize) -> [f32; 3] {
        let inside = |v: isize, size: usize| usize::try_from(v).ok().filter(|v| *v < size);
        let (Some(x), Some(y)) = (inside(x, self.width), inside(y, self.height)) else {
            return [0.0; 3];
        };
        let at = (y * self.width + x) * 4;
        [0, 1, 2].map(|c| f32::from(self.rgba[at + c]))
    }

    fn between(&self, x: f32, y: f32) -> [f32; 3] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (u, v) = (x - left, y - top);
        let (left, top) = (left as isize, top as isize);
        let mut sum = [0.0; 3];
        for (dx, dy, part) in [
            (0, 0, (1.0 - u) * (1.0 - v)),
            (1, 0, u * (1.0 - v)),
            (0, 1, (1.0 - u) * v),
            (1, 1, u * v),
        ] {
            let color = self.pixel(left + dx, top + dy);
            for (sum, c) in sum.iter_mut().zip(color) {
                *sum += c * part;
            }
        }
        sum
    }

    /// میانگین رنگ خانه‌ای به ضلع `size` دور یک نقطه
    fn around(&self, x: f32, y: f32, size: f32) -> [f32; 3] {
        let count = (size.round() as usize).clamp(1, 8);
        if count == 1 {
            return self.between(x, y);
        }
        let place = |i: usize| ((i as f32 + 0.5) / count as f32 - 0.5) * size;
        let mut sum = [0.0; 3];
        for i in 0..count * count {
            let color = self.between(x + place(i % count), y + place(i / count));
            for (sum, c) in sum.iter_mut().zip(color) {
                *sum += c / (count * count) as f32;
            }
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_picture_has_no_face() {
        let grey = vec![128; 64 * 48 * 4];
        let picture = Picture::new(64, 48, &grey).unwrap();
        assert_eq!(Finder::default().find(&picture), []);
        assert!(Picture::new(64, 49, &grey).is_none());
        assert_eq!(picture.around(32.0, 24.0, 4.0), [128.0; 3]);
        assert_eq!(picture.around(-9.0, 24.0, 4.0), [0.0; 3]);
    }
}
