//! برنامهٔ کناری که مدل را نگه می‌دارد؛ همان فایل برنامه با آرگومان [`FLAG`].
//!
//! درخواست: تعداد نمونه (u32)، زبان محتمل فیلم (۸ بایت، شاید خالی)، نمونه‌های ۱۶ بیتی.
//! پاسخ: یک خط JSON.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde::{Deserialize, Serialize};
use whisper_rs::{
    DtwMode, DtwModelPreset, DtwParameters, FullParams, SamplingStrategy, WhisperContext,
    WhisperContextParameters, WhisperError, WhisperSegment, get_lang_str,
};

use crate::Model;
use crate::split::{Word, split};

/// اولین آرگومان برنامه، وقتی باید فقط همین کار را بکند.
pub const FLAG: &str = "--maka-write-subtitles";
const LANGUAGE: usize = 8;
/// بیشتر از پنجرهٔ ۳۰ ثانیه‌ای مدل فرستاده نمی‌شود.
const MOST: usize = 31 * crate::RATE;

/// با کمتر از این، زبان شنیده‌شده شاید فقط یک آه یا اسم باشد.
pub const SURE: f32 = 0.7;

/// یک تکهٔ شنیده‌شده؛ زمان‌ها از اول همان تکه است.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Heard {
    pub language: String,
    /// اطمینان از زبان، ۰ تا ۱
    pub sure: f32,
    pub lines: Vec<(f64, f64, String)>,
}

pub struct Helper {
    child: Child,
    requests: ChildStdin,
    answers: BufReader<ChildStdout>,
}

impl Helper {
    pub fn start(program: &Path, model: &Path) -> io::Result<Self> {
        let mut command = Command::new(program);
        command
            .arg(FLAG)
            .arg(model)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(BELOW_NORMAL_PRIORITY_CLASS | CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        let pipes = child.stdin.take().zip(child.stdout.take());
        let (requests, answers) = pipes.ok_or_else(|| io::Error::other("no pipes"))?;
        Ok(Self {
            child,
            requests,
            answers: BufReader::new(answers),
        })
    }

    pub fn hear(&mut self, sound: &[i16], language: Option<&str>) -> io::Result<Heard> {
        self.requests.write_all(&request(sound, language))?;
        self.requests.flush()?;
        let mut answer = String::new();
        if self.answers.read_line(&mut answer)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(serde_json::from_str(&answer)?)
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn request(sound: &[i16], language: Option<&str>) -> Vec<u8> {
    let sound = &sound[..sound.len().min(MOST)];
    let mut name = [0; LANGUAGE];
    for (to, from) in name.iter_mut().zip(language.unwrap_or_default().bytes()) {
        *to = from;
    }
    let mut bytes = Vec::with_capacity(4 + LANGUAGE + sound.len() * 2);
    bytes.extend((sound.len() as u32).to_le_bytes());
    bytes.extend(name);
    bytes.extend(sound.iter().flat_map(|s| s.to_le_bytes()));
    bytes
}

fn read_request(from: &mut impl Read) -> io::Result<(Vec<f32>, Option<String>)> {
    let mut count = [0; 4];
    from.read_exact(&mut count)?;
    let count = u32::from_le_bytes(count) as usize;
    if count > MOST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut name = [0; LANGUAGE];
    from.read_exact(&mut name)?;
    let mut sound = vec![0; count * 2];
    from.read_exact(&mut sound)?;
    let sound = sound.as_chunks::<2>().0.iter();
    let sound = sound.map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0);
    let name: Vec<u8> = name.into_iter().take_while(|b| *b != 0).collect();
    let name = String::from_utf8(name).map_err(io::Error::other)?;
    Ok((sound.collect(), (!name.is_empty()).then_some(name)))
}

/// کار برنامهٔ کناری، تا وقتی برنامهٔ اصلی ورودی را ببندد.
pub fn serve(model: &Path) -> io::Result<()> {
    whisper_rs::install_logging_hooks();
    let path = model.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    let careful = path.ends_with(Model::Careful.file_name());
    let mut params = WhisperContextParameters::default();
    // زمان هر کلمه از توجه خود مدل؛ با flash attention در دسترس نیست.
    params.flash_attn(false).dtw_parameters(DtwParameters {
        mode: DtwMode::ModelPreset {
            model_preset: if careful {
                DtwModelPreset::LargeV3Turbo
            } else {
                DtwModelPreset::Small
            },
        },
        dtw_mem_size: 128 * 1024 * 1024,
    });
    let context = WhisperContext::new_with_params(path, params).map_err(io::Error::other)?;
    let (requests, inbox) = std::sync::mpsc::sync_channel(1);
    // با بسته شدن برنامهٔ اصلی، نوشتن نیمه‌کاره هم همان لحظه رها می‌شود.
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        while let Ok(request) = read_request(&mut input) {
            let _ = requests.send(request);
        }
        std::process::exit(0);
    });
    let mut output = io::stdout().lock();
    for (sound, language) in inbox {
        let heard = transcribe(&context, &sound, language).map_err(io::Error::other)?;
        writeln!(output, "{}", serde_json::to_string(&heard)?)?;
        output.flush()?;
    }
    Ok(())
}

/// هسته‌های واقعی، نه رشته‌های مجازی؛ یکی هم برای خود پخش می‌ماند.
fn threads() -> usize {
    let all = std::thread::available_parallelism().map_or(4, usize::from);
    if all <= 4 {
        (all - 1).max(1)
    } else {
        (all / 2).min(8)
    }
}

/// زبان شنیده‌شده، مگر این‌که مدل مطمئن نباشد و زبان محتمل فیلم معلوم باشد.
fn pick_language<'a>(found: &'a str, sure: f32, likely: Option<&'a str>) -> &'a str {
    likely.filter(|_| sure < SURE).unwrap_or(found)
}

fn transcribe(
    context: &WhisperContext,
    sound: &[f32],
    language: Option<String>,
) -> Result<Heard, WhisperError> {
    let threads = threads();
    let mut state = context.create_state()?;
    // هر تکه جدا شناخته می‌شود: با زبان اشتباه، مدل حرف انگلیسی را با خط فارسی می‌نویسد.
    state.pcm_to_mel(sound, threads)?;
    let (id, chances) = state.lang_detect(0, threads)?;
    let sure = usize::try_from(id).ok().and_then(|i| chances.get(i));
    let sure = sure.copied().unwrap_or(0.0);
    let found = get_lang_str(id).unwrap_or("en");
    let language = pick_language(found, sure, language.as_deref()).to_owned();
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_n_threads(threads as i32);
    params.set_language(Some(&language));
    params.set_no_context(true);
    params.set_suppress_nst(true);
    params.set_token_timestamps(true);
    if let Some(style) = style(&language) {
        params.set_initial_prompt(style);
    }
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_special(false);
    params.set_print_timestamps(false);
    state.full(params, sound)?;
    let lines = state.as_iter().flat_map(|part| split(&words(&part)));
    Ok(Heard {
        lines: lines.collect(),
        language: language.clone(),
        sure,
    })
}

/// کلمه‌های یک بخش؛ هر نشانهٔ مدل شاید فقط تکه‌ای از یک حرف باشد.
fn words(part: &WhisperSegment) -> Vec<Word> {
    let mut words: Vec<(f64, Vec<u8>)> = Vec::new();
    for token in (0..part.n_tokens()).filter_map(|i| part.get_token(i)) {
        let (data, Ok(bytes)) = (token.token_data(), token.to_bytes()) else {
            continue;
        };
        // نشانه‌های زمان و شروع
        if bytes.starts_with(b"[_") || bytes.starts_with(b"<|") {
            continue;
        }
        let at = if data.t_dtw >= 0 { data.t_dtw } else { data.t0 };
        match words.last_mut() {
            Some((_, word)) if !bytes.starts_with(b" ") && !is_whole(word) => {
                word.extend_from_slice(bytes);
            }
            _ => words.push((at as f64 / 100.0, bytes.to_vec())),
        }
    }
    let word = |(at, bytes): (f64, Vec<u8>)| Word {
        at,
        text: String::from_utf8_lossy(&bytes).into_owned(),
    };
    words.into_iter().map(word).collect()
}

/// در خط‌های بی‌فاصله مثل چینی و تایلندی هر حرف کامل جدا به حساب می‌آید.
fn is_whole(word: &[u8]) -> bool {
    let last = std::str::from_utf8(word)
        .ok()
        .and_then(|w| w.chars().last());
    last.is_some_and(|c| matches!(c, '\u{e00}'..='\u{eff}' | '\u{3040}'..='\u{9fff}'))
}

/// نمونه‌ای با نقطه و ویرگول، تا مدل هم با نشانه‌گذاری بنویسد.
fn style(language: &str) -> Option<&'static str> {
    Some(match language {
        "fa" => "سلام. بله، می‌دانم. منظورت چیست؟",
        "en" => "Hello. Yes, I know. What do you mean?",
        "ar" => "مرحبا. نعم، أعرف. ماذا تقصد؟",
        "tr" => "Merhaba. Evet, biliyorum. Ne demek istiyorsun?",
        "fr" => "Bonjour. Oui, je sais. Que voulez-vous dire ?",
        "de" => "Hallo. Ja, ich weiß. Was meinst du?",
        "es" => "Hola. Sí, lo sé. ¿Qué quieres decir?",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clear_voice_beats_the_label_of_the_film() {
        assert_eq!(pick_language("en", 0.98, Some("fa")), "en");
        assert_eq!(pick_language("cy", 0.3, Some("fa")), "fa");
        assert_eq!(pick_language("cy", 0.3, None), "cy");
    }

    #[test]
    fn a_request_is_read_back() {
        let bytes = request(&[0, 16384, -32768], Some("fa"));
        let (sound, language) = read_request(&mut bytes.as_slice()).unwrap();
        assert_eq!(sound, [0.0, 0.5, -1.0]);
        assert_eq!(language.as_deref(), Some("fa"));
        let bytes = request(&[5], None);
        assert_eq!(read_request(&mut bytes.as_slice()).unwrap().1, None);
        assert!(read_request(&mut [255u8; 40].as_slice()).is_err());
    }
}
