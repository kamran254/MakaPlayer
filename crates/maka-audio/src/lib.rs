//! اصلاح صدا: از خواستهٔ بیننده تا فیلترهای FFmpeg.
//!
//! زنجیرهٔ فیلترها یک بار ساخته می‌شود ([`Sound::graph`]) و بعد فقط عددهای آن عوض می‌شوند
//! ([`Sound::commands`])، تا صدا هنگام کشیدن دستگیره‌ها قطع نشود.

pub mod echo;
pub mod ride;

pub const BANDS: [u32; 10] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
/// بیشترین کم یا زیاد کردن هر باند، بر حسب دسی‌بل.
pub const BAND_LIMIT: f32 = 12.0;

/// زنجیره در حالت خنثی. هر فیلتر با نام کاملش، مثل `lowshelf@bass`، فرمان می‌گیرد.
///
/// محدودکنندهٔ آخر نمی‌گذارد صدای تقویت‌شده بشکند.
const GRAPH: &str = "volume@ride=volume=1,\
volume@dub=volume=1,\
highpass@cut=f=20,\
lowshelf@mud=f=220:g=0,\
equalizer@speech1=f=1700:t=q:w=0.9:g=0,\
equalizer@speech2=f=3300:t=q:w=1.1:g=0,\
lowshelf@bass=f=95:g=0,\
equalizer@b0=f=31:t=o:w=1:g=0,\
equalizer@b1=f=62:t=o:w=1:g=0,\
equalizer@b2=f=125:t=o:w=1:g=0,\
equalizer@b3=f=250:t=o:w=1:g=0,\
equalizer@b4=f=500:t=o:w=1:g=0,\
equalizer@b5=f=1000:t=o:w=1:g=0,\
equalizer@b6=f=2000:t=o:w=1:g=0,\
equalizer@b7=f=4000:t=o:w=1:g=0,\
equalizer@b8=f=8000:t=o:w=1:g=0,\
equalizer@b9=f=16000:t=o:w=1:g=0,\
acompressor@level=threshold=1:ratio=1:knee=6:attack=6:release=220:makeup=1:detection=rms,\
alimiter@guard=limit=0.8:attack=3:release=60:level=0:latency=1";

/// تغییر یک عدد در یکی از فیلترهای [`GRAPH`].
#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub filter: String,
    pub name: &'static str,
    pub value: f32,
}

/// خواستهٔ بیننده؛ همه بین ۰ و ۱ و صفر یعنی دست‌نخورده.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sound {
    /// حرف‌ها روشن‌تر از موسیقی و سروصدا شنیده شود.
    pub voice: f32,
    /// فاصلهٔ صداهای آرام و بلند کم شود.
    pub level: f32,
    /// صداهای بم پرتر شود.
    pub bass: f32,
    /// دسی‌بل هر باند از [`BANDS`].
    pub bands: [f32; 10],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    Plain,
    Dialogue,
    Night,
    Cinema,
}

impl Mood {
    pub const ALL: [Self; 4] = [Self::Plain, Self::Dialogue, Self::Night, Self::Cinema];

    pub fn sound(self) -> Sound {
        let flat = [0.0; 10];
        let (voice, level, bass, bands) = match self {
            Self::Plain => (0.0, 0.0, 0.0, flat),
            Self::Dialogue => (0.8, 0.3, 0.0, flat),
            // صدای بم از دیوار رد می‌شود و همسایه را بیدار می‌کند.
            Self::Night => (
                0.6,
                0.9,
                0.0,
                [-8.0, -6.0, -3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ),
            Self::Cinema => (
                0.0,
                0.0,
                0.55,
                [2.0, 2.0, 1.0, 0.0, -1.0, 0.0, 1.0, 2.0, 2.5, 3.0],
            ),
        };
        Sound {
            voice,
            level,
            bass,
            bands,
        }
    }

    /// حالتی که دقیقاً با این تنظیم یکی است، اگر دست‌کاری نشده باشد.
    pub fn of(sound: &Sound) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.sound() == *sound)
    }

    pub fn next(sound: &Sound) -> Self {
        let now = Self::of(sound).map_or(0, |m| m as usize + 1);
        Self::ALL[now % Self::ALL.len()]
    }
}

impl Sound {
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    /// کل زنجیره با عددهای همین تنظیم.
    pub fn graph(&self) -> String {
        let commands = self.commands();
        let filters = GRAPH.split(',').map(|filter| {
            let (name, options) = filter.split_once('=').unwrap_or((filter, ""));
            let options = options.split(':').map(|option| {
                let key = option.split('=').next().unwrap_or_default();
                match commands.iter().find(|c| c.filter == name && c.name == key) {
                    Some(command) => format!("{key}={}", command.value),
                    None => option.to_owned(),
                }
            });
            format!("{name}={}", options.collect::<Vec<_>>().join(":"))
        });
        filters.collect::<Vec<_>>().join(",")
    }

    /// عددهای همهٔ فیلترها برای این تنظیم.
    pub fn commands(&self) -> Vec<Command> {
        let voice = self.voice.clamp(0.0, 1.0);
        // گفت‌وگو وقتی روشن شنیده می‌شود که انفجار بعدی هم آن را نپوشاند.
        let level = self.level.clamp(0.0, 1.0).max(voice * 0.45);
        let bass = self.bass.clamp(0.0, 1.0);
        let mut out = vec![
            command("highpass@cut", "f", 20.0 + 110.0 * voice),
            command("lowshelf@mud", "g", -9.0 * voice),
            command("equalizer@speech1", "g", 5.0 * voice),
            command("equalizer@speech2", "g", 7.5 * voice),
            command("lowshelf@bass", "g", 11.0 * bass),
            command(
                "acompressor@level",
                "threshold",
                from_decibels(-34.0 * level),
            ),
            command("acompressor@level", "ratio", 1.0 + 7.0 * level),
            command("acompressor@level", "makeup", from_decibels(13.0 * level)),
        ];
        out.extend(self.bands.iter().enumerate().map(|(i, gain)| Command {
            filter: format!("equalizer@b{i}"),
            name: "g",
            value: gain.clamp(-BAND_LIMIT, BAND_LIMIT),
        }));
        out
    }
}

fn command(filter: &str, name: &'static str, value: f32) -> Command {
    Command {
        filter: filter.to_owned(),
        name,
        // منفی صفر هم همان صفر است.
        value: value + 0.0,
    }
}

fn from_decibels(decibels: f32) -> f32 {
    10f32.powf(decibels / 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_graph_carries_every_value() {
        assert_eq!(Sound::default().graph(), GRAPH);
        let mut sound = Mood::Night.sound();
        sound.bass = 0.5;
        let graph = sound.graph();
        for c in sound.commands() {
            let filter = graph
                .split(',')
                .find(|f| f.starts_with(&format!("{}=", c.filter)))
                .expect("every command has a filter");
            assert!(filter.contains(&format!("{}={}", c.name, c.value)), "{c:?}");
        }
    }

    #[test]
    fn values_stay_in_the_range_ffmpeg_accepts() {
        let loudest = Sound {
            voice: 9.0,
            level: 9.0,
            bass: 9.0,
            bands: [99.0; 10],
        };
        for c in loudest.commands() {
            let range = match c.name {
                "threshold" => 0.001..=1.0,
                "ratio" => 1.0..=20.0,
                "makeup" => 1.0..=64.0,
                "g" => -12.0..=12.0,
                _ => 10.0..=200.0,
            };
            assert!(range.contains(&c.value), "{c:?}");
        }
    }

    #[test]
    fn moods_go_around_and_custom_sound_starts_over() {
        let mut sound = Sound::default();
        for expected in [Mood::Dialogue, Mood::Night, Mood::Cinema, Mood::Plain] {
            sound = Mood::next(&sound).sound();
            assert_eq!(Mood::of(&sound), Some(expected));
        }
        sound.bands[3] = 2.0;
        assert_eq!(Mood::of(&sound), None);
        assert_eq!(Mood::next(&sound), Mood::Plain);
    }
}
