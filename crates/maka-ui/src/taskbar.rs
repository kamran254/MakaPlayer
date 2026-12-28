//! دکمه‌های «قبلی»، «پخش و توقف» و «بعدی» در پیش‌نمایش پنجره روی نوار وظیفهٔ ویندوز.
//!
//! ویندوز خودش آن‌ها را زیر پیش‌نمایش می‌کشد و زده شدنشان را با یک پیام به پنجره می‌گوید؛
//! پس با پنجرهٔ کوچک‌شده و بدون آوردن برنامه جلوی چشم هم کار می‌کنند.
#![cfg_attr(not(windows), allow(dead_code))]

use maka_input::Action;

use crate::window::PlayerWindow;

/// آنچه دکمه‌ها نشان می‌دهند
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Shown {
    playing: bool,
    /// فیلمی باز است.
    any: bool,
    previous: bool,
    next: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    Previous,
    Play,
    Pause,
    Next,
}

/// به ترتیب شمارهٔ دکمه؛ همان چپ به راستِ همهٔ برنامه‌های پخش.
const ACTIONS: [Action; 3] = [Action::PreviousVideo, Action::PlayPause, Action::NextVideo];

impl Shown {
    /// نشانه، نام و فعال بودن هر دکمه
    fn buttons(self) -> [(Sign, &'static str, bool); 3] {
        let middle = if self.playing {
            (Sign::Pause, "توقف", self.any)
        } else {
            (Sign::Play, "پخش", self.any)
        };
        [
            (Sign::Previous, "ویدئوی قبلی", self.previous),
            middle,
            (Sign::Next, "ویدئوی بعدی", self.next),
        ]
    }
}

impl Sign {
    /// نقطهٔ (x, y) در مربع واحد، درون نشانه است یا نه.
    fn covers(self, x: f32, y: f32) -> bool {
        // مثلثی که از `from` تا `to` باریک می‌شود
        let wedge = |from: f32, to: f32, half: f32| {
            let along = (x - from) / (to - from);
            (0.0..=1.0).contains(&along) && (y - 0.5).abs() <= half * (1.0 - along)
        };
        let bar =
            |from: f32, to: f32, half: f32| (from..=to).contains(&x) && (y - 0.5).abs() <= half;
        match self {
            Self::Play => wedge(0.22, 0.9, 0.4),
            Self::Pause => bar(0.2, 0.41, 0.36) || bar(0.59, 0.8, 0.36),
            Self::Next => wedge(0.14, 0.72, 0.35) || bar(0.72, 0.86, 0.35),
            Self::Previous => wedge(0.86, 0.28, 0.35) || bar(0.14, 0.28, 0.35),
        }
    }

    /// پیکسل‌های BGRA از بالا به پایین، با لبهٔ نرم
    fn draw(self, size: usize, ink: u8) -> Vec<u8> {
        const FINE: usize = 6;
        let mut pixels = Vec::with_capacity(size * size * 4);
        let whole = (size * FINE) as f32;
        for row in 0..size {
            for column in 0..size {
                let inside = (0..FINE * FINE).filter(|i| {
                    let x = (column * FINE + i % FINE) as f32 + 0.5;
                    let y = (row * FINE + i / FINE) as f32 + 0.5;
                    self.covers(x / whole, y / whole)
                });
                let alpha = inside.count() * 255 / (FINE * FINE);
                pixels.extend([ink, ink, ink, alpha as u8]);
            }
        }
        pixels
    }
}

impl PlayerWindow {
    /// در هر تیک؛ ویندوز فقط وقتی چیزی عوض شده باشد خبر می‌شود.
    pub fn show_taskbar(&self) {
        let shown = {
            let playlist = self.playlist.borrow();
            Shown {
                playing: self.model().get_playing(),
                any: !self.is_empty(),
                previous: playlist.has_previous(),
                next: playlist.has_next(),
            }
        };
        #[cfg(windows)]
        self.taskbar.show(self, shown);
        #[cfg(not(windows))]
        let _ = shown;
    }
}

#[cfg(windows)]
pub use real::Taskbar;

#[cfg(windows)]
mod real {
    use std::cell::{Cell, RefCell};

    use slint::ComponentHandle;
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::Win32::UI::Shell::{
        DefSubclassProc, ITaskbarList3, RemoveWindowSubclass, SetWindowSubclass, THB_FLAGS,
        THB_ICON, THB_TOOLTIP, THBF_DISABLED, THBF_ENABLED, THUMBBUTTON, TaskbarList,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, DestroyIcon, GetSystemMetrics, HICON, LR_DEFAULTCOLOR,
        RegisterWindowMessageW, SM_CXSMICON, WM_COMMAND, WM_NCDESTROY,
    };
    use windows::core::w;

    use super::{ACTIONS, Shown, Sign};
    use crate::app;
    use crate::window::PlayerWindow;

    const CLICKED: usize = 0x1800;
    /// شمارهٔ دکمه‌ها از این‌جا شروع می‌شود تا با فرمان دیگری اشتباه نشود.
    const FIRST: u32 = 0x4D10;
    const SUBCLASS: usize = 0x4D41;

    thread_local! {
        /// پنجره‌هایی که ویندوز دکمهٔ نوار وظیفه‌شان را تازه ساخته است
        static BORN: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    }

    #[derive(Default)]
    pub struct Taskbar {
        list: RefCell<Option<ITaskbarList3>>,
        icons: RefCell<Vec<(Sign, HICON)>>,
        window: Cell<Option<HWND>>,
        shown: Cell<Option<Shown>>,
        failed: Cell<bool>,
    }

    impl Taskbar {
        pub(super) fn show(&self, owner: &PlayerWindow, shown: Shown) {
            if self.failed.get() {
                return;
            }
            if self.window.get().is_none() {
                let Some(window) = handle(owner) else { return };
                if let Err(e) = self.join(window, owner.id()) {
                    eprintln!("taskbar: {e}");
                    self.failed.set(true);
                    return;
                }
                self.window.set(Some(window));
            }
            // با از نو ساخته شدن نوار وظیفه، دکمه‌ها هم باید دوباره داده شوند.
            let born = BORN.with_borrow_mut(|born| {
                let before = born.len();
                born.retain(|id| *id != owner.id());
                born.len() != before
            });
            if born {
                self.shown.set(None);
            }
            if self.shown.get() != Some(shown)
                && let Err(e) = self.tell(shown, self.shown.get().is_none())
            {
                eprintln!("taskbar: {e}");
            }
            self.shown.set(Some(shown));
        }

        fn join(&self, window: HWND, id: u64) -> windows::core::Result<()> {
            // winit پیش از ساختن پنجره COM را روی همین نخ راه انداخته است.
            let list: ITaskbarList3 =
                unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)? };
            unsafe { list.HrInit()? };
            unsafe { SetWindowSubclass(window, Some(hear), SUBCLASS, id as usize) }.ok()?;
            self.list.replace(Some(list));
            let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as usize;
            let ink = if is_light() { 0x1A } else { 0xFF };
            for sign in [Sign::Previous, Sign::Play, Sign::Pause, Sign::Next] {
                let icon = icon(&sign.draw(size, ink), size)?;
                self.icons.borrow_mut().push((sign, icon));
            }
            Ok(())
        }

        fn tell(&self, shown: Shown, first: bool) -> windows::core::Result<()> {
            let list = self.list.borrow();
            let (Some(list), Some(window)) = (list.as_ref(), self.window.get()) else {
                return Ok(());
            };
            let icons = self.icons.borrow();
            let mut id = FIRST;
            let buttons = shown.buttons().map(|(sign, name, enabled)| {
                let mut button = THUMBBUTTON {
                    dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
                    iId: id,
                    dwFlags: if enabled { THBF_ENABLED } else { THBF_DISABLED },
                    ..THUMBBUTTON::default()
                };
                id += 1;
                if let Some((_, icon)) = icons.iter().find(|(s, _)| *s == sign) {
                    button.hIcon = *icon;
                }
                // آخرین خانه همیشه صفر می‌ماند.
                let last = button.szTip.len() - 1;
                for (place, letter) in button.szTip[..last].iter_mut().zip(name.encode_utf16()) {
                    *place = letter;
                }
                button
            });
            if first {
                // اگر دکمه‌ها از قبل باشند این کار رد می‌شود و به‌روز کردن کافی است.
                let added = unsafe { list.ThumbBarAddButtons(window, &buttons) };
                if added.is_ok() {
                    return Ok(());
                }
            }
            unsafe { list.ThumbBarUpdateButtons(window, &buttons) }
        }
    }

    impl Drop for Taskbar {
        fn drop(&mut self) {
            if let Some(window) = self.window.get() {
                let _ = unsafe { RemoveWindowSubclass(window, Some(hear), SUBCLASS) };
            }
            for (_, icon) in self.icons.borrow_mut().drain(..) {
                let _ = unsafe { DestroyIcon(icon) };
            }
        }
    }

    fn handle(owner: &PlayerWindow) -> Option<HWND> {
        let window = owner.ui.window();
        window
            .with_winit_window(|w| match w.window_handle().ok()?.as_raw() {
                RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
                _ => None,
            })
            .flatten()
    }

    fn is_light() -> bool {
        let mut light = 0u32;
        let mut size = size_of::<u32>() as u32;
        let read = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                w!("SystemUsesLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut light).cast()),
                Some(&raw mut size),
            )
        };
        read.is_ok() && light != 0
    }

    /// آیکن ۳۲ بیتی از پیکسل‌های بالا به پایین
    fn icon(pixels: &[u8], size: usize) -> windows::core::Result<HICON> {
        let mut data = Vec::new();
        let side = size as u32;
        // BITMAPINFOHEADER؛ ارتفاع دو برابر است چون نقاب هم پشت سر رنگ می‌آید.
        for number in [40, side, side * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            data.extend(number.to_le_bytes());
        }
        for row in pixels.rchunks_exact(size * 4) {
            data.extend(row);
        }
        data.resize(data.len() + size.div_ceil(32) * 4 * size, 0);
        let side = size as i32;
        unsafe { CreateIconFromResourceEx(&data, true, 0x0003_0000, side, side, LR_DEFAULTCOLOR) }
    }

    unsafe extern "system" fn hear(
        window: HWND,
        message: u32,
        wide: WPARAM,
        long: LPARAM,
        subclass: usize,
        id: usize,
    ) -> LRESULT {
        thread_local! {
            static CREATED: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
        }
        let id = id as u64;
        if message == WM_COMMAND && wide.0 >> 16 & 0xFFFF == CLICKED {
            let button = (wide.0 as u32 & 0xFFFF).wrapping_sub(FIRST) as usize;
            if let Some(action) = ACTIONS.get(button).copied() {
                // این‌جا وسط رسیدگی به پیام ویندوز است؛ کار به نوبت بعدی حلقه می‌ماند.
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(window) = app::window(id) {
                        window.act(action);
                    }
                });
                return LRESULT(0);
            }
        }
        if message == CREATED.with(|c| *c) {
            BORN.with_borrow_mut(|born| born.push(id));
        }
        if message == WM_NCDESTROY {
            let _ = unsafe { RemoveWindowSubclass(window, Some(hear), subclass) };
        }
        unsafe { DefSubclassProc(window, message, wide, long) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_middle_button_says_what_it_will_do() {
        let playing = Shown {
            playing: true,
            any: true,
            next: true,
            ..Shown::default()
        };
        let [previous, middle, next] = playing.buttons();
        assert!(!previous.2 && next.2);
        assert_eq!(middle, (Sign::Pause, "توقف", true));
        assert_eq!(Shown::default().buttons()[1], (Sign::Play, "پخش", false));
    }

    #[test]
    fn signs_point_the_right_way() {
        let ink_left = |sign: Sign| {
            let pixels = sign.draw(16, 255);
            let column = |x: usize| -> u32 {
                (0..16)
                    .map(|y| u32::from(pixels[(y * 16 + x) * 4 + 3]))
                    .sum()
            };
            (column(4), column(9))
        };
        let (near, far) = ink_left(Sign::Play);
        assert!(near > far);
        // «قبلی» آینهٔ «بعدی» است.
        for x in 0..50 {
            for y in 0..50 {
                let (x, y) = (x as f32 / 50.0 + 0.003, y as f32 / 50.0);
                assert_eq!(Sign::Next.covers(x, y), Sign::Previous.covers(1.0 - x, y));
            }
        }
    }
}
