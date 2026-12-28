//! گوشی به‌جای هدفون و پرده: صدا را گوشی پخش می‌کند و کامپیوتر ساکت می‌ماند، و تصویر
//! کوچک‌شدهٔ فیلم هم اگر بیننده بخواهد به گوشی می‌رود.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use maka_audio::ride::Ride;
use maka_core::WindowId;
use maka_player::{Earphones, Player, Reels, SOUND_RATE, Scene, SoundClock, TrackKind, Voice};
use maka_remote::{Server, Sound};
use serde_json::json;

use crate::app;
use crate::labels::is_picture;
use crate::web::is_web;
use crate::window::PlayerWindow;

/// گوشی‌ای که وسط پخش این‌قدر بی‌خبر بماند، قطع شده است.
const LOST: Duration = Duration::from_secs(7);
/// بلندترین تکه‌ای که یک درخواست می‌تواند بگیرد
const LONGEST: f64 = 4.0;

/// فیلم جاری از دید نخ‌های سرور
struct Playing {
    film: String,
    clock: SoundClock,
    /// شمارهٔ هر صدا و جایی که از آن خوانده می‌شود
    voices: Vec<(i64, String, i64)>,
    selected: i64,
    ride: Option<Arc<Ride>>,
    address: String,
    /// زیرنویسی که عکس است و گوشی نمی‌تواند خودش بنویسدش
    drawn: Option<i64>,
}

#[derive(Clone, Default)]
pub struct Speaker(Arc<Shared>);

#[derive(Default)]
struct Shared {
    playing: Mutex<Option<Playing>>,
    ears: Earphones,
    reels: Reels,
}

impl Speaker {
    pub fn close(&self) {
        self.0.ears.close();
        self.0.reels.close();
    }

    pub fn follow(&self, window: Option<&Rc<PlayerWindow>>) {
        let playing = window.and_then(|w| w.sound_for_phone());
        let playing = playing.map(|(film, clock, address)| {
            let tracks = window.map(|w| w.tracks_of(TrackKind::Audio));
            let tracks = tracks.unwrap_or_default();
            let subtitles = window.map(|w| w.tracks_of(TrackKind::Subtitle));
            let drawn = subtitles.unwrap_or_default().into_iter();
            let drawn = drawn
                .filter(|t| t.selected && t.external_file.is_none() && is_picture(t))
                .map(|t| t.id)
                .next();
            Playing {
                film,
                drawn,
                clock,
                ride: window.and_then(|w| w.ride_for_phone()),
                selected: tracks.iter().find(|t| t.selected).map_or(0, |t| t.id),
                voices: tracks
                    .into_iter()
                    .map(|t| match t.external_file {
                        Some(file) => (t.id, file, 1),
                        None => (t.id, address.clone(), t.id),
                    })
                    .collect(),
                address,
            }
        });
        *self
            .0
            .playing
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = playing;
    }
}

impl Sound for Speaker {
    fn clock(&self) -> String {
        let playing = self.0.playing.lock();
        let playing = playing.unwrap_or_else(PoisonError::into_inner);
        let Some((film, track, clock, clear, drawn)) = playing.as_ref().map(|p| {
            (
                p.film.clone(),
                p.selected,
                p.clock.clone(),
                p.ride.is_some(),
                p.drawn,
            )
        }) else {
            return "{}".to_owned();
        };
        // پرسیدن از mpv ممکن است لحظه‌ای طول بکشد؛ نخ رابط نباید پشت قفل بماند.
        drop(playing);
        let (at, pace) = clock.now().unzip();
        json!({ "film": film, "track": track, "at": at, "pace": pace.unwrap_or(0.0), "clear": clear, "drawn": drawn }).to_string()
    }

    fn piece(&self, query: &HashMap<&str, &str>) -> Option<Vec<u8>> {
        let number = |name| number(query, name);
        let (at, seconds, speed) = (number("at")?, number("for")?, number("speed")?);
        let film = *query.get("film")?;
        let track: i64 = query.get("track")?.parse().ok()?;
        if at < 0.0 || !(0.05..=LONGEST).contains(&seconds) || !(0.1..=8.0).contains(&speed) {
            return None;
        }
        let (voice, ride) = {
            let playing = self.0.playing.lock();
            let playing = playing.unwrap_or_else(PoisonError::into_inner);
            let playing = playing.as_ref().filter(|p| p.film == film)?;
            let (_, file, track) = playing.voices.iter().find(|(id, ..)| *id == track)?;
            let voice = Voice {
                file: file.clone(),
                track: *track,
                speed,
            };
            (voice, playing.ride.clone())
        };
        let mut sound = self.0.ears.read(&voice, at, seconds)?;
        if let Some(ride) = ride {
            follow_ride(&mut sound, &ride, at, speed);
        }
        Some(sound)
    }

    fn watch(&self, query: &HashMap<&str, &str>) -> Option<String> {
        let (at, height) = (number(query, "at")?, query.get("height")?.parse().ok()?);
        let (film, who) = (*query.get("film")?, *query.get("who")?);
        if at < 0.0 || who.is_empty() || !HEIGHTS.contains(&height) {
            return None;
        }
        let scene = {
            let playing = self.0.playing.lock();
            let playing = playing.unwrap_or_else(PoisonError::into_inner);
            let playing = playing.as_ref().filter(|p| p.film == film)?;
            Scene {
                file: playing.address.clone(),
                subtitle: playing.drawn,
                height,
            }
        };
        let id = self.0.reels.start(who, scene, at);
        Some(json!({ "id": id }).to_string())
    }

    fn reel(&self, query: &HashMap<&str, &str>) -> Option<Vec<u8>> {
        let id = query.get("id")?.parse().ok()?;
        let from = query.get("from")?.parse().ok()?;
        self.0.reels.read(id, from, number(query, "at")?)
    }
}

/// ارتفاع‌هایی که گوشی می‌تواند بخواهد
const HEIGHTS: [u32; 3] = [480, 720, 1080];

fn number(query: &HashMap<&str, &str>, name: &str) -> Option<f64> {
    let number = query.get(name)?.parse::<f64>().ok();
    number.filter(|n| n.is_finite())
}

/// بلندی گفت‌وگو در گوشی هم مثل کامپیوتر ثابت می‌ماند.
fn follow_ride(sound: &mut [u8], ride: &Ride, at: f64, speed: f64) {
    for (i, frame) in sound.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let decibels = ride.at(at + i as f64 / f64::from(SOUND_RATE) * speed);
        let gain = 10f32.powf(decibels / 20.0);
        for sample in frame.as_chunks_mut::<2>().0 {
            // تبدیل عدد بیرون از بازه، خودش در مرز می‌ماند.
            *sample = ((f32::from(i16::from_le_bytes(*sample)) * gain) as i16).to_le_bytes();
        }
    }
}

/// ساکت نگه داشتن کامپیوتر تا وقتی گوشی هدفون است.
#[derive(Default)]
pub struct Quiet {
    listening: bool,
    /// پنجره‌ای که صدایش را ما قطع کرده‌ایم
    muted: Option<WindowId>,
    playing_since: Option<Instant>,
}

/// کاری که با تغییر شنونده‌ها لازم می‌شود.
#[derive(Debug, PartialEq, Eq)]
enum Turn {
    Nothing,
    Began,
    Finished,
    Lost,
}

/// `silences` مدت بی‌خبری از هر شنونده است.
fn turn(listening: bool, silences: &[Duration], playing_for: Option<Duration>) -> Turn {
    if silences.is_empty() {
        return if listening {
            Turn::Finished
        } else {
            Turn::Nothing
        };
    }
    if !listening {
        return Turn::Began;
    }
    // گوشی خاموش‌صفحه وقتی فیلم ایستاده است حق دارد بخوابد.
    let awake = playing_for.is_some_and(|t| t > LOST);
    if awake && silences.iter().all(|s| *s > LOST) {
        Turn::Lost
    } else {
        Turn::Nothing
    }
}

impl Quiet {
    pub fn is_on(&self) -> bool {
        self.listening
    }

    pub fn watch(&mut self, server: &Server, window: Option<&Rc<PlayerWindow>>) {
        let playing = window.is_some_and(|w| w.model().get_playing());
        self.playing_since = playing.then(|| self.playing_since.unwrap_or_else(Instant::now));
        let playing_for = self.playing_since.map(|t| t.elapsed());
        match turn(self.listening, &server.listeners(), playing_for) {
            Turn::Nothing => {
                // یکی از چند شنونده رفته است.
                if playing_for.is_some_and(|t| t > LOST) {
                    server.forget_silent(LOST);
                }
            }
            Turn::Began => {
                self.listening = true;
                if let Some(window) = window
                    && !window.model().get_muted()
                {
                    window.run(|p| p.set_muted(true));
                    window.notify("صدای فیلم از گوشی می‌آید و کامپیوتر ساکت شد.");
                    self.muted = Some(window.id());
                }
            }
            Turn::Finished => {
                self.release();
            }
            Turn::Lost => {
                // صدای ناگهانی بلندگو در شب بدتر از ایستادن فیلم است.
                if let Some(window) = window {
                    window.run(Player::toggle_pause);
                    window.notify("گوشی‌ای که صدا را پخش می‌کرد قطع شد. فیلم را نگه داشتم.");
                }
                server.forget_silent(Duration::ZERO);
                self.release();
            }
        }
    }

    /// صدا فقط اگر خودمان قطعش کرده باشیم وصل می‌شود.
    pub fn release(&mut self) {
        self.listening = false;
        if let Some(window) = self.muted.take().and_then(app::window) {
            window.run(|p| p.set_muted(false));
        }
    }
}

/// فیلم وب دوباره دانلود نمی‌شود، پس صدایش هم فقط از کامپیوتر می‌آید.
pub fn can_be_heard(address: &str) -> bool {
    !address.is_empty() && !is_web(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_computer_speaks_again_only_after_a_goodbye() {
        let s = Duration::from_secs;
        assert_eq!(turn(false, &[], Some(s(60))), Turn::Nothing);
        assert_eq!(turn(false, &[s(0)], None), Turn::Began);
        assert_eq!(turn(true, &[s(1), s(90)], Some(s(60))), Turn::Nothing);
        assert_eq!(turn(true, &[], Some(s(60))), Turn::Finished);
        assert_eq!(turn(true, &[s(8)], Some(s(60))), Turn::Lost);
    }

    #[test]
    fn a_paused_film_lets_the_phone_sleep() {
        let s = Duration::from_secs;
        assert_eq!(turn(true, &[s(600)], None), Turn::Nothing);
        // بعد از ادامهٔ پخش هم به گوشی فرصت بیدار شدن داده می‌شود.
        assert_eq!(turn(true, &[s(600)], Some(s(3))), Turn::Nothing);
        assert_eq!(turn(true, &[s(600)], Some(s(8))), Turn::Lost);
    }
}
