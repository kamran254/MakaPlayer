//! مدل‌های موجود، و شناختن زبان‌ها.
//!
//! مدل‌ها را پروژهٔ Firefox Translations موزیلا با مجوز MPL 2.0 منتشر می‌کند. همه به انگلیسی
//! می‌رسند و از انگلیسی به فارسی یک مدل هست، پس بقیهٔ زبان‌ها دو مرحله‌ای به فارسی می‌روند.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::engine::Engine;

const SERVER: &str =
    "https://storage.googleapis.com/moz-fx-translations-data--303e-prod-translations-data/models";
/// همان فایل‌ها در جایی دیگر؛ سرور گوگل در بعضی کشورها باز نمی‌شود. درستی هر فایل با
/// `sha256` سنجیده می‌شود، پس مهم نیست از کجا آمده باشد.
const MIRROR: &str = "https://huggingface.co/mukowaty/firefox-translations/resolve/e43e74a227e023469fb1d1c0e560dd69c0408410";
/// نام، `sha256` و جاهایی که هر فایل هست
static FILES: &str = include_str!("../data/files.txt");
/// هیچ فایلی باز که شود به این اندازه نمی‌رسد.
const LARGEST: u64 = 200_000_000;

/// یک مدل، از زبانی به زبان دیگر
#[derive(Debug, PartialEq)]
pub struct Pair {
    pub from: &'static str,
    pub to: &'static str,
    version: &'static str,
    model: u64,
    vocabulary: u64,
}

/// فایلی که باید دانلود شود.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    /// جاهایی که فایل از آن‌ها گرفته می‌شود، به ترتیب
    pub addresses: Vec<String>,
    pub sha256: &'static str,
    pub file: PathBuf,
    pub size: u64,
}

impl Piece {
    /// بایت‌هایی که هنوز نرسیده است
    pub fn missing(&self) -> u64 {
        let size = |file: &Path| fs::metadata(file).map_or(0, |m| m.len());
        if size(&self.file) == self.size {
            return 0;
        }
        self.size
            .saturating_sub(size(&self.file.with_extension("part")))
    }
}

impl Pair {
    pub fn pieces(&self, folder: &Path) -> [Piece; 2] {
        let code = format!("{}{}", self.from, self.to);
        let pair = format!("{}-{}", self.from, self.to);
        let piece = |name: String, size| {
            let known = FILES.lines().find_map(|line| {
                let (sha256, places) = line.strip_prefix(&name)?.trim_start().split_once(' ')?;
                Some((sha256, places == "both"))
            });
            let (sha256, mirrored) = known.unwrap_or_default();
            let mirror = mirrored.then(|| format!("{MIRROR}/{pair}/{name}"));
            let origin = format!("{SERVER}/{pair}/{}/exported/{name}", self.version);
            Piece {
                addresses: mirror.into_iter().chain([origin]).collect(),
                sha256,
                file: folder.join(name),
                size,
            }
        };
        [
            piece(format!("model.{code}.intgemm.alphas.bin.gz"), self.model),
            piece(format!("vocab.{code}.spm.gz"), self.vocabulary),
        ]
    }

    pub fn load(&self, folder: &Path) -> io::Result<Engine> {
        let [model, vocabulary] = self.pieces(folder);
        Engine::read(&unpack(&model.file)?, &unpack(&vocabulary.file)?)
    }
}

fn unpack(file: &Path) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    flate2::read::GzDecoder::new(File::open(file)?)
        .take(LARGEST)
        .read_to_end(&mut data)?;
    Ok(data)
}

const fn pair(
    from: &'static str,
    to: &'static str,
    version: &'static str,
    model: u64,
    vocabulary: u64,
) -> Pair {
    Pair {
        from,
        to,
        version,
        model,
        vocabulary,
    }
}

#[rustfmt::skip]
const PAIRS: &[Pair] = &[
    pair("en", "fa", "h1-2025_c_TYU1BOTByxOnnkAunO7g", 13_058_508, 416_223),
    pair("ar", "en", "retrain_base-memory_X9fDxFreTOCslPKzb1CXTg", 23_224_456, 416_700),
    pair("bg", "en", "retrain_hr_WvwHu4k6TgmJ2YTvL4Mu2g", 22_399_269, 434_940),
    pair("bn", "en", "h1-2025_XcpBlhA1SyOJCH2UzoIMyQ", 12_665_857, 437_571),
    pair("ca", "en", "target-side-dedup_xxxxxxxxRxSxxxxxxxxxxA", 22_787_743, 409_662),
    pair("cs", "en", "retrain_hr_EwWhUov8TP6D_oolATvbUA", 22_830_296, 412_691),
    pair("da", "en", "spring-2024_U1vVpsWWT-K4L9pRfP1K1g", 12_525_769, 399_344),
    pair("de", "en", "retrain_hr2_WZOW24i4QJmIib61LeHfwg", 22_403_755, 413_879),
    pair("el", "en", "spring-2024_RJucgx7LRMKB9E4oSSzdtA", 12_696_541, 419_174),
    pair("es", "en", "retrain_hr_HbNjJ60BTwmVTbhfFxuduA", 23_288_494, 409_312),
    pair("et", "en", "retrain_hr_RNXxp-Q9Q4GRExCoMAT77Q", 22_785_077, 414_262),
    pair("fa", "en", "h1-2025_dyvKzoMQToKWHx7bbP-TtQ", 13_071_390, 416_123),
    pair("fi", "en", "retrain_hr_C7-zSzS7Tm6zkOfVP7k0Gw", 22_935_246, 414_280),
    pair("fr", "en", "retrain_hr_EFgIftH_RrCyzl5gjemVNg", 23_175_075, 409_706),
    pair("he", "en", "h1-2025_IZKPrf3xQaKu56F3zmH0cw", 12_999_905, 411_769),
    pair("hi", "en", "h1-2025_IcUQD-GbSJWB6WV08oDoEw", 12_752_013, 430_096),
    pair("hbs", "en", "hbs_d85wHYN_SUmGIqekvLSNjA", 22_949_263, 410_336),
    pair("hu", "en", "andre_xxxxxxxxRxSxxxxxxxxxxA", 13_181_613, 419_908),
    pair("id", "en", "spring-2024_Yl0wXq-iQE6G9PpA3AQfcg", 13_010_657, 379_859),
    pair("is", "en", "docmt-vocab_I4Fy2MnOQHSOT4SYlCjPWw", 23_229_378, 412_304),
    pair("it", "en", "retrain_hr_d1nPDwVeSD6t-HdtWA4xNg", 23_301_774, 407_598),
    pair("ja", "en", "cjk_retrain_base-memory_NLRJLD_pQFyrvgKtbie2nA", 32_577_435, 746_616),
    pair("ko", "en", "cjk_retrain_base-memory_QgYNtG3BTzKBFSV1wl06Pg", 32_152_814, 706_864),
    pair("lt", "en", "spring-2024_aAroslw9Ru-c5cam6SvLBg", 12_571_257, 403_960),
    pair("lv", "en", "spring-2024_fkUrjGNcQiWrTQ5BcYbkgg", 12_689_153, 407_237),
    pair("ms", "en", "h1-2025_afzwIUAqQRWx5PtvozOHnw", 12_538_542, 403_877),
    pair("no", "en", "h1-2025_YKogHXi6Q4es3P7fEWEaBw", 13_193_689, 409_135),
    pair("nl", "en", "retrain_hr_JbTCb42HREGvK8d6aOCjFQ", 22_647_743, 410_222),
    pair("pl", "en", "retrain_hr_HLLa6ZwsSomB0kyBr7Iz6w", 22_630_393, 413_194),
    pair("pt", "en", "retrain_hr_drxrs5bGSsOWvfK9lyZISw", 22_700_409, 408_686),
    pair("ro", "en", "spring-2024_RwH0W_MDRK2BmZA6VzAmBg", 12_722_200, 396_717),
    pair("ru", "en", "next26_RSpwfHrcSUC_rKTnhOEXzw", 22_805_722, 441_622),
    pair("sk", "en", "spring-2024_TD01UwWXRKacv3wnYeVKbg", 12_821_519, 405_122),
    pair("sl", "en", "h1-2025_TCeLyjkQRL2YbTXrUhTlAg", 23_730_414, 398_535),
    pair("sq", "en", "h1-2025_I8xy7KMeQoe3mMEV3umzfQ", 12_593_638, 410_423),
    pair("sv", "en", "spring-2024_ObaRXwXeSW6HA_-J5_dE-g", 12_847_259, 397_625),
    pair("ta", "en", "next26_dwRqBIcMSDG7drW2_xDIMA", 23_526_938, 451_486),
    pair("te", "en", "h1-2025_YEapi_rWRsSUVTqbBTqupw", 13_202_063, 448_555),
    pair("th", "en", "new-opuscleaner-en-th_aIiNAAZbRny4ODcYGOMlEA", 22_974_117, 451_231),
    pair("tl", "en", "next26-nllb-bc09_d-OV7HWbQLiAMXe-r1_EoA", 23_110_247, 408_906),
    pair("tr", "en", "statmt_xxxxxxxxRxSxxxxxxxxxxA", 12_362_908, 409_060),
    pair("uk", "en", "spring-2024_WEPBsc-zQWSDn34b5KFscw", 12_677_432, 415_266),
    pair("ur", "en", "indictrans2-bt_UkKC_Ph4SVqxtSbkfmVM2g", 22_876_447, 418_061),
    pair("vi", "en", "spring-2024_Nc0SHbrgQaiFt4_FmKBXOA", 12_914_609, 375_643),
    pair("zh", "en", "cjk_retrain_base-memory_cNY_yaJCStGwnTeXgW8A5w", 32_726_806, 738_862),
];

/// نام‌های دیگر هر زبان در فایل‌های ویدئو
const ALIASES: &[(&str, &str)] = &[
    ("fa", "fas per pes prs"),
    ("en", "eng"),
    ("ar", "ara"),
    ("bg", "bul"),
    ("bn", "ben"),
    ("ca", "cat"),
    ("cs", "ces cze"),
    ("da", "dan"),
    ("de", "deu ger"),
    ("el", "ell gre"),
    ("es", "spa"),
    ("et", "est"),
    ("fi", "fin"),
    ("fr", "fra fre"),
    ("he", "heb iw"),
    ("hi", "hin"),
    ("hbs", "hr hrv scr sr srp scc bs bos sh"),
    ("hu", "hun"),
    ("id", "ind in"),
    ("is", "isl ice"),
    ("it", "ita"),
    ("ja", "jpn"),
    ("ko", "kor"),
    ("lt", "lit"),
    ("lv", "lav"),
    ("ms", "msa may zsm"),
    ("no", "nor nb nob nn nno"),
    ("nl", "nld dut"),
    ("pl", "pol"),
    ("pt", "por pob"),
    ("ro", "ron rum"),
    ("ru", "rus"),
    ("sk", "slk slo"),
    ("sl", "slv"),
    ("sq", "sqi alb"),
    ("sv", "swe"),
    ("ta", "tam"),
    ("te", "tel"),
    ("th", "tha"),
    ("tl", "tgl fil"),
    ("tr", "tur"),
    ("uk", "ukr"),
    ("ur", "urd"),
    ("vi", "vie"),
    ("zh", "zho chi cmn yue"),
];

/// کد زبان، به شکلی که در مدل‌ها هست؛ «fa-IR» و «per» هر دو «fa» می‌شوند.
pub fn known(code: &str) -> Option<&'static str> {
    let base = code.split(['-', '_']).next()?.to_ascii_lowercase();
    ALIASES
        .iter()
        .find(|(name, others)| *name == base || others.split(' ').any(|o| o == base))
        .map(|(name, _)| *name)
}

/// مدل‌هایی که پشت سر هم `from` را به `to` می‌رسانند.
pub fn route(from: &str, to: &str) -> Option<Vec<&'static Pair>> {
    let (from, to) = (known(from)?, known(to)?);
    let find = |from: &str, to: &str| PAIRS.iter().find(|p| p.from == from && p.to == to);
    if from == to {
        return None;
    }
    find(from, to)
        .map(|p| vec![p])
        .or_else(|| Some(vec![find(from, "en")?, find("en", to)?]))
}

/// متن از قبل به خط زبان مقصد است؛ در فیلم دوزبانه همان‌طور می‌ماند.
pub fn is_written_in(text: &str, to: &str) -> bool {
    let persian = |c: char| ('\u{600}'..='\u{6ff}').contains(&c);
    let letters = || text.chars().filter(|c| c.is_alphabetic());
    let all = letters().count();
    let own = match to {
        "fa" => letters().filter(|c| persian(*c)).count(),
        _ => letters().filter(char::is_ascii).count(),
    };
    all > 0 && own * 2 > all
}

/// حدس زبان از خود متن، برای فایلی که نگفته به چه زبانی است.
pub fn guess(text: &str) -> Option<&'static str> {
    let letters = || text.chars().filter(|c| c.is_alphabetic());
    let share = |inside: &dyn Fn(char) -> bool| {
        let all = letters().count().max(1);
        letters().filter(|c| inside(*c)).count() as f64 / all as f64
    };
    if letters().count() < 20 {
        return None;
    }
    let scripts: [(&str, &dyn Fn(char) -> bool); 9] = [
        ("ko", &|c| ('\u{ac00}'..='\u{d7a3}').contains(&c)),
        ("el", &|c| ('\u{370}'..='\u{3ff}').contains(&c)),
        ("he", &|c| ('\u{590}'..='\u{5ff}').contains(&c)),
        ("hi", &|c| ('\u{900}'..='\u{97f}').contains(&c)),
        ("bn", &|c| ('\u{980}'..='\u{9ff}').contains(&c)),
        ("ta", &|c| ('\u{b80}'..='\u{bff}').contains(&c)),
        ("te", &|c| ('\u{c00}'..='\u{c7f}').contains(&c)),
        ("th", &|c| ('\u{e00}'..='\u{e7f}').contains(&c)),
        ("zh", &|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
    ];
    // ژاپنی پر از نویسه‌های چینی است، ولی فقط ژاپنی کانا دارد.
    if share(&|c| ('\u{3040}'..='\u{30ff}').contains(&c)) > 0.1 {
        return Some("ja");
    }
    if let Some((name, _)) = scripts.iter().find(|(_, inside)| share(inside) > 0.5) {
        return Some(name);
    }
    if share(&|c| ('\u{600}'..='\u{6ff}').contains(&c)) > 0.5 {
        let has = |all: &str| letters().filter(|c| all.contains(*c)).count();
        return Some(if has("ٹڈڑںےھ") > has("پچژگ") {
            "ur"
        } else if has("پچژگ") * 100 > letters().count() {
            "fa"
        } else {
            "ar"
        });
    }
    if share(&|c| ('\u{400}'..='\u{4ff}').contains(&c)) > 0.5 {
        let ukrainian = letters().any(|c| "іїєґ".contains(c));
        return Some(if ukrainian { "uk" } else { "ru" });
    }
    // واژه‌های پرتکرار هر زبان لاتین
    const COMMON: [(&str, &str); 10] = [
        ("en", "the you and is it to what that of are this have"),
        ("fr", "je vous est pas le les que une et des ne c'est"),
        ("de", "ich du ist nicht das und sie der wir ein zu die"),
        ("es", "que el no los una está por qué con para lo y"),
        ("it", "che non è di il sono un per cosa ho mi sei"),
        ("pt", "que não você o uma eu isso para com é está do"),
        ("tr", "bir bu ne için çok ben sen değil var mı ve evet"),
        ("nl", "ik je het een niet dat is van de en wat we"),
        ("pl", "nie to się na jest że co jak tak mnie do ja"),
        ("sv", "jag du är det inte och en att vi har på som"),
    ];
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphabetic() && c != '\'')
        .filter(|w| !w.is_empty())
        .collect();
    let count = |common: &str| {
        let common: Vec<&str> = common.split(' ').collect();
        words.iter().filter(|w| common.contains(w)).count()
    };
    let (best, name) = COMMON.iter().map(|(name, all)| (count(all), name)).max()?;
    (best * 12 > words.len()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_languages_reach_persian_through_english() {
        let steps = |from, to| {
            route(from, to).map(|r| r.iter().map(|p| (p.from, p.to)).collect::<Vec<_>>())
        };
        assert_eq!(steps("eng", "fa"), Some(vec![("en", "fa")]));
        assert_eq!(
            steps("fr-CA", "fas"),
            Some(vec![("fr", "en"), ("en", "fa")])
        );
        assert_eq!(steps("per", "en"), Some(vec![("fa", "en")]));
        assert_eq!(steps("fa", "fas"), None);
        assert_eq!(steps("xx", "fa"), None);
    }

    #[test]
    fn every_language_has_a_way_to_both_targets() {
        for (code, _) in ALIASES {
            assert!(*code == "en" || route(code, "en").is_some(), "{code}");
            assert!(*code == "fa" || route(code, "fa").is_some(), "{code}");
        }
    }

    #[test]
    fn unmarked_text_is_recognized() {
        for (text, language) in [
            (
                "What are you doing here? I told you to stay in the car.",
                "en",
            ),
            ("Qu'est-ce que vous faites ici ? Je ne sais pas.", "fr"),
            ("تو اینجا چیکار می‌کنی؟ گفتم توی ماشین بمون.", "fa"),
            ("ماذا تفعل هنا؟ قلت لك أن تبقى في السيارة.", "ar"),
            (
                "Что ты здесь делаешь? Я же сказал оставаться в машине.",
                "ru",
            ),
            ("お前はもう死んでいる。早くここから逃げろ、急いで。", "ja"),
        ] {
            assert_eq!(guess(text), Some(language), "{text}");
        }
        assert_eq!(guess("OK."), None);
    }

    #[test]
    fn every_file_can_be_checked_and_persian_has_two_places() {
        for pair in PAIRS {
            for piece in pair.pieces(Path::new("models")) {
                assert_eq!(piece.sha256.len(), 64, "{piece:?}");
                assert!(!piece.addresses.is_empty());
            }
        }
        for (from, to) in [("en", "fa"), ("fa", "en")] {
            let route = route(from, to).unwrap();
            let pieces = route[0].pieces(Path::new("models"));
            assert!(pieces.iter().all(|p| p.addresses.len() == 2));
        }
    }

    #[test]
    fn half_downloaded_file_counts_only_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let [model, _] = route("en", "fa").unwrap()[0].pieces(folder.path());
        assert_eq!(model.missing(), model.size);
        fs::write(model.file.with_extension("part"), [0; 1000]).unwrap();
        assert_eq!(model.missing(), model.size - 1000);
        // فایل ناقص با نام نهایی، کامل حساب نمی‌شود.
        fs::write(&model.file, [0; 10]).unwrap();
        assert_ne!(model.missing(), 0);
    }
}
