//! رساندن هر ورودی موس و صفحه‌کلید به کاری که بیننده برای آن خواسته است.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use maka_input::{Action, Bindings, input_label};
use slint::language::PointerEventButton;
use slint::winit_030::EventResult;
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta};
use slint::winit_030::winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use slint::{ComponentHandle, Timer, TimerMode};

use crate::app::{change_settings, settings};
use crate::window::{FieldMenu, Panel, PlayerUi, PlayerWindow};

/// شمارهٔ دکمهٔ وسط حلقه
const MIDDLE: i32 = 8;
/// حرکت کمتر از این، راست‌کلیک ساده است نه پرتاب به یک سمت.
const FLICK: f32 = 34.0;
/// صبر برای کلیک دوم، تا دوبار کلیک پخش را قطع و وصل نکند.
const DOUBLE_CLICK: Duration = Duration::from_millis(230);

#[derive(Default)]
pub struct Input {
    modifiers: Cell<ModifiersState>,
    pub pointer: Cell<(f32, f32)>,
    /// جای شروع راست‌کلیکی که هنوز رها نشده است.
    right: Cell<Option<(f32, f32)>>,
    /// در همین راست‌کلیک، چرخ چرخیده و حلقه دیگر لازم نیست.
    wheeled: Cell<bool>,
    wheel: Cell<f32>,
    click: Timer,
    ignore_clicks: Cell<Option<Instant>>,
    recording: Cell<Option<(Action, usize)>>,
    /// لحظهٔ شروع ثبت؛ کلیکِ دومِ همان دوبار کلیک، ورودی تازه نیست.
    recording_since: Cell<Option<Instant>>,
    /// کلیک چپ روی منو که هنوز معلوم نیست روی خانهٔ در حال ثبت بوده یا انصراف است.
    doubt: Timer,
    pub bindings: RefCell<Bindings>,
}

impl PlayerWindow {
    pub fn show_keys(&self) {
        let bindings = Bindings::with_changes(&settings().keys);
        self.show_key_entries(&bindings);
        self.input.bindings.replace(bindings);
    }

    fn act_on(self: &Rc<Self>, input: &str) -> bool {
        let action = self.input.bindings.borrow().action(input);
        if let Some(action) = action {
            self.act(action);
        }
        action.is_some()
    }

    fn modifiers(&self) -> String {
        let state = self.input.modifiers.get();
        [
            (state.control_key(), "Ctrl+"),
            (state.alt_key(), "Alt+"),
            (state.shift_key(), "Shift+"),
        ]
        .iter()
        .filter_map(|(on, name)| on.then_some(*name))
        .collect()
    }

    pub fn window_event(self: &Rc<Self>, event: &WindowEvent) -> EventResult {
        match event {
            WindowEvent::ModifiersChanged(modifiers) => self.input.modifiers.set(modifiers.state()),
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed && self.key_pressed(event) {
                    return EventResult::PreventDefault;
                }
            }
            WindowEvent::MouseWheel { delta, .. } => return self.wheel_turned(*delta),
            WindowEvent::MouseInput { state, button, .. } => {
                self.pointer_moved();
                return self.mouse_button(*state == ElementState::Pressed, *button);
            }
            WindowEvent::CursorMoved { position, .. } => {
                let position = position.to_logical::<f32>(self.scale().into());
                self.input.pointer.set((position.x, position.y));
                self.aim();
                self.pointer_moved();
            }
            WindowEvent::Focused(false) => {
                self.input.wheeled.set(false);
                self.input.right.set(None);
                self.input.modifiers.set(ModifiersState::empty());
            }
            _ => {}
        }
        EventResult::Propagate
    }

    fn scale(&self) -> f32 {
        self.ui.window().scale_factor()
    }

    fn key_pressed(self: &Rc<Self>, event: &KeyEvent) -> bool {
        let PhysicalKey::Code(code) = event.physical_key else {
            return false;
        };
        let name = format!("{code:?}");
        if ["Control", "Shift", "Alt", "Super", "Meta"]
            .iter()
            .any(|m| name.starts_with(m))
        {
            return false;
        }
        if self.input.recording.get().is_some() {
            if !event.repeat {
                let input = (code != KeyCode::Escape).then(|| self.modifiers() + &name);
                self.record(input.as_deref());
            }
            return true;
        }
        if self.ui.global::<FieldMenu>().get_open() {
            return code != KeyCode::Escape;
        }
        if code == KeyCode::Escape {
            if !event.repeat {
                self.step_back();
            }
            return true;
        }
        // در کادر متن، همهٔ کلیدها مال نوشتن است.
        if self.ui.get_typing() {
            return self.edit_text(code);
        }
        let action = self
            .input
            .bindings
            .borrow()
            .action(&(self.modifiers() + &name))
            // عادت همهٔ برنامه‌های ویندوز
            .or((code == KeyCode::F11).then_some(Action::Fullscreen));
        let Some(action) = action else {
            let digit = name
                .strip_prefix("Digit")
                .or_else(|| name.strip_prefix("Numpad"))
                .and_then(|d| d.parse::<u8>().ok())
                .filter(|_| self.modifiers().is_empty());
            if let Some(digit) = digit {
                self.jump_to_part(f64::from(digit) / 10.0);
                self.pointer_moved();
            }
            return digit.is_some();
        };
        if !event.repeat || action.repeats() {
            self.act(action);
            self.pointer_moved();
        }
        true
    }

    /// با صفحه‌کلید فارسی، حرفِ کلید V در ویندوز «ر» است و Slint آن را چسباندن نمی‌فهمد.
    fn edit_text(&self, code: KeyCode) -> bool {
        let letter = match code {
            KeyCode::KeyA => "a",
            KeyCode::KeyC => "c",
            KeyCode::KeyV => "v",
            KeyCode::KeyX => "x",
            KeyCode::KeyZ => "z",
            _ => return false,
        };
        if self.modifiers() != "Ctrl+" {
            return false;
        }
        for event in [
            slint::platform::WindowEvent::KeyPressed {
                text: letter.into(),
            },
            slint::platform::WindowEvent::KeyReleased {
                text: letter.into(),
            },
        ] {
            let _ = self.ui.window().dispatch_event_with_result(event);
        }
        true
    }

    /// Escape همیشه یک قدم به عقب برمی‌گردد.
    fn step_back(self: &Rc<Self>) {
        let panel = self.ui.get_panel();
        if self.ui.get_ring() {
            self.close_ring();
        } else if self.model().get_offering() {
            self.answer_offer(false);
        } else if self.ui.get_more() {
            self.ui.set_more(false);
        } else if panel != Panel::None {
            self.ui.invoke_show_panel(panel);
        } else if self.is_naming_faces() {
            self.leave_faces(true);
        } else if self.ui.get_fullscreen() {
            self.set_fullscreen(false);
        }
    }

    fn over_panel(&self) -> bool {
        let width = self.ui.window().size().width as f32 / self.scale();
        self.input.pointer.get().0 > width - self.ui.get_panel_width() || self.ui.get_more()
    }

    fn wheel_turned(self: &Rc<Self>, delta: MouseScrollDelta) -> EventResult {
        if self.over_panel() && self.input.recording.get().is_none() {
            return EventResult::Propagate;
        }
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
        };
        // صفحهٔ لمسی تکه‌های کوچک می‌فرستد؛ هر دندانه یک گام است.
        let total = self.input.wheel.get();
        let total = if total * lines < 0.0 {
            lines
        } else {
            total + lines
        };
        if total.abs() < 0.95 {
            self.input.wheel.set(total);
            return EventResult::PreventDefault;
        }
        self.input.wheel.set(0.0);
        let turned = if total > 0.0 { "WheelUp" } else { "WheelDown" };
        let held = self.input.right.get().is_some();
        let input = if held {
            format!("Right+{turned}")
        } else {
            self.modifiers() + turned
        };
        if held {
            self.input.wheeled.set(true);
        }
        if self.input.recording.get().is_some() {
            self.record(Some(&input));
        } else {
            if held {
                self.close_ring();
            }
            self.act_on(&input);
            self.pointer_moved();
        }
        EventResult::PreventDefault
    }

    fn mouse_button(self: &Rc<Self>, pressed: bool, button: MouseButton) -> EventResult {
        let name = match button {
            MouseButton::Middle => "MouseMiddle",
            MouseButton::Back => "MouseBack",
            MouseButton::Forward => "MouseForward",
            MouseButton::Right => {
                if self.input.recording.get().is_some() {
                    // با رها شدن دکمه معلوم می‌شود راست‌کلیک تنهاست یا همراه چرخ.
                    if pressed {
                        self.input.right.set(Some(self.input.pointer.get()));
                        self.input.wheeled.set(false);
                    } else if self.input.right.get().is_some() {
                        self.record(Some(&(self.modifiers() + "RightClick")));
                    }
                    return EventResult::PreventDefault;
                }
                if !pressed {
                    self.right_released();
                }
                return EventResult::Propagate;
            }
            MouseButton::Left if self.input.recording.get().is_some() => {
                match (self.over_panel(), pressed) {
                    (false, true) => {
                        self.input.ignore_clicks.set(Some(Instant::now()));
                        self.record_left_click();
                    }
                    // منو کمی بعد از این، کلیک روی خانه را خبر می‌دهد.
                    (true, false) => self.cancel_soon(),
                    _ => {}
                }
                return EventResult::Propagate;
            }
            _ => return EventResult::Propagate,
        };
        if pressed {
            if self.input.recording.get().is_some() {
                self.record(Some(&(self.modifiers() + name)));
            } else if !self.over_panel() {
                self.act_on(name);
            }
        }
        EventResult::PreventDefault
    }

    pub fn stage_pressed(self: &Rc<Self>, button: PointerEventButton) {
        if button != PointerEventButton::Right || self.input.recording.get().is_some() {
            return;
        }
        let at = self.input.pointer.get();
        self.input.right.set(Some(at));
        self.input.wheeled.set(false);
        let input = self.modifiers() + "RightClick";
        if self.input.bindings.borrow().action(&input) == Some(Action::Ring) {
            self.open_ring();
        }
    }

    pub fn open_ring(&self) {
        let at = self.input.pointer.get();
        // حلقه نزدیک لبه هم کامل دیده شود.
        let scale = self.scale();
        let size = self.ui.window().size();
        let radius = 172.0 * self.zoom_of_ui();
        let inside =
            |v: f32, room: f32| v.clamp(radius.min(room / 2.0), (room - radius).max(room / 2.0));
        self.ui.set_ring_x(inside(at.0, self.ui.get_stage_width()));
        self.ui.set_ring_y(inside(at.1, size.height as f32 / scale));
        self.ui.set_ring_hot(-1);
        self.ui.set_ring(true);
    }

    fn close_ring(&self) {
        self.ui.set_ring(false);
    }

    /// گزینه‌ای که موس به سمت آن رفته است؛ لازم نیست دقیقاً روی آن باشد.
    fn aim(&self) {
        if !self.ui.get_ring() {
            return;
        }
        let held = self.input.right.get();
        let center = held.unwrap_or((self.ui.get_ring_x(), self.ui.get_ring_y()));
        let at = self.input.pointer.get();
        let (x, y) = (at.0 - center.0, at.1 - center.1);
        let hot = if x.hypot(y) < FLICK * self.zoom_of_ui() {
            if held.is_some() { -1 } else { MIDDLE }
        } else {
            let eighth = x.atan2(-y) / std::f32::consts::FRAC_PI_4;
            (eighth.round() as i32).rem_euclid(8)
        };
        self.ui.set_ring_hot(hot);
    }

    fn right_released(self: &Rc<Self>) {
        let Some(from) = self.input.right.take() else {
            return;
        };
        if !self.ui.get_ring() {
            if !self.input.wheeled.get() {
                self.act_on(&(self.modifiers() + "RightClick"));
                self.pointer_moved();
            }
            return;
        }
        let at = self.input.pointer.get();
        if (at.0 - from.0).hypot(at.1 - from.1) >= FLICK * self.zoom_of_ui() {
            self.ring_chosen();
        } else {
            self.ui.set_ring_hot(MIDDLE);
        }
    }

    pub fn ring_chosen(self: &Rc<Self>) {
        let hot = self.ui.get_ring_hot();
        // کلیک بیرون از حلقه فقط آن را می‌بندد.
        let at = self.input.pointer.get();
        let away = (at.0 - self.ui.get_ring_x()).hypot(at.1 - self.ui.get_ring_y());
        self.close_ring();
        if hot >= 0
            && away < 260.0 * self.zoom_of_ui()
            && let Some(action) = Action::from_key(&self.ui.invoke_ring_action(hot))
        {
            self.act(action);
        }
    }

    /// کلیک در جای دیگری از منو یعنی انصراف.
    fn cancel_soon(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let wait = Duration::from_millis(30);
        self.input
            .doubt
            .start(TimerMode::SingleShot, wait, move || {
                if let Some(this) = weak.upgrade() {
                    this.record(None);
                }
            });
    }

    /// کلیک چپ روی فیلم یا روی خودِ خانهٔ در حال ثبت.
    fn record_left_click(self: &Rc<Self>) {
        let modifiers = self.modifiers();
        if !modifiers.is_empty() {
            self.record(Some(&(modifiers + "Click")));
            return;
        }
        if self.input.click.running() {
            self.input.click.stop();
            self.record(Some("DoubleClick"));
            return;
        }
        let weak = Rc::downgrade(self);
        self.input
            .click
            .start(TimerMode::SingleShot, DOUBLE_CLICK, move || {
                if let Some(this) = weak.upgrade() {
                    this.input.ignore_clicks.set(Some(Instant::now()));
                    this.record(Some("Click"));
                }
            });
    }

    pub fn stage_clicked(self: &Rc<Self>) {
        if self.input.recording.get().is_some() {
            return;
        }
        if self
            .input
            .ignore_clicks
            .get()
            .is_some_and(|t| t.elapsed() < DOUBLE_CLICK)
        {
            return;
        }
        // کلیک همراه با کلید دیگر دوبار کلیک ندارد و معطل نمی‌ماند.
        let modifiers = self.modifiers();
        if !modifiers.is_empty() {
            self.act_on(&(modifiers + "Click"));
            return;
        }
        let weak = Rc::downgrade(self);
        self.input
            .click
            .start(TimerMode::SingleShot, DOUBLE_CLICK, move || {
                if let Some(this) = weak.upgrade() {
                    this.act_on("Click");
                }
            });
    }

    pub fn stage_double_clicked(self: &Rc<Self>) {
        self.input.click.stop();
        let recorded = self
            .input
            .ignore_clicks
            .replace(Some(Instant::now()))
            .is_some_and(|t| t.elapsed() < DOUBLE_CLICK);
        if !recorded {
            self.act_on("DoubleClick");
        }
    }

    pub fn start_recording(self: &Rc<Self>, action: i32, slot: i32) {
        let action = usize::try_from(action)
            .ok()
            .and_then(|i| Action::ALL.get(i).copied());
        let (Some(action), Ok(slot)) = (action, usize::try_from(slot)) else {
            return;
        };
        self.input.doubt.stop();
        if self.input.recording.get() == Some((action, slot)) {
            let since = self.input.recording_since.get();
            if since.is_none_or(|t| t.elapsed() > DOUBLE_CLICK * 2) {
                self.record_left_click();
            }
            return;
        }
        self.input.click.stop();
        self.input.recording_since.set(Some(Instant::now()));
        self.input.recording.set(Some((action, slot)));
        let player = self.ui.global::<PlayerUi>();
        player.set_recording(
            Action::ALL
                .iter()
                .position(|a| *a == action)
                .map_or(-1, |i| i as i32),
        );
        player.set_recording_slot(slot as i32);
    }

    /// ورودی تازه برای کار در حال تغییر؛ `None` یعنی انصراف.
    fn record(self: &Rc<Self>, input: Option<&str>) {
        let Some((action, slot)) = self.input.recording.take() else {
            return;
        };
        self.input.right.set(None);
        let player = self.ui.global::<PlayerUi>();
        player.set_recording(-1);
        let Some(input) = input else { return };
        let mut bindings = self.input.bindings.borrow().clone();
        let moved = bindings.assign(action, slot, input);
        let note = moved.map(|from| {
            format!(
                "«{}» از «{}» برداشته شد و به «{}» رسید.",
                input_label(input),
                from.title(),
                action.title()
            )
        });
        player.set_keys_note(note.unwrap_or_default().into());
        change_settings(|s| s.keys = bindings.changes());
    }

    pub fn stop_recording(self: &Rc<Self>) {
        self.record(None);
    }
}
