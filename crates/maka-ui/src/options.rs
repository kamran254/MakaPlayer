//! فهرست «همهٔ تنظیمات»: هر چیزی که در برنامه تنظیم می‌شود از همین یک صفحه پیدا می‌شود،
//! حتی اگر دکمه‌اش در نوار پایین خاموش باشد.

use std::rc::Rc;

use maka_input::Action;
use maka_subtitle::normalize;
use slint::{ModelRc, VecModel};

use crate::window::{OptionEntry, Panel, PlayerWindow};

struct Page {
    group: &'static str,
    icon: &'static str,
    title: &'static str,
    note: &'static str,
    panel: Panel,
    /// تنظیم‌های درون صفحه؛ جست‌وجو تا این‌جا می‌رود. بعد از «:» واژه‌های هم‌معنی است.
    inside: &'static [&'static str],
}

const PAGES: [Page; 16] = [
    Page {
        group: "صدا و تصویر",
        icon: "volume",
        title: "صدا",
        note: "حالت آماده، گفت‌وگوی واضح، اکولایزر",
        panel: Panel::Sound,
        inside: &[
            "گفت‌وگوی همیشه واضح: دیالوگ حرف",
            "حالت آمادهٔ صدا: شب سینما ساده",
            "بلند و آرام شدن ناگهانی صدا: یکنواخت",
            "بم صدا: باس بیس",
            "اکولایزر ده‌بانده: equalizer",
        ],
    },
    Page {
        group: "صدا و تصویر",
        icon: "sun",
        title: "نور و رنگ",
        note: "روشنایی، کنتراست، گرمی و اشباع رنگ",
        panel: Panel::Picture,
        inside: &[
            "روشن کردن تصویر تاریک: نور روشنایی",
            "کنتراست: contrast",
            "گرمی رنگ: سرد",
            "اشباع رنگ: زنده",
        ],
    },
    Page {
        group: "صدا و تصویر",
        icon: "enhance",
        title: "بهبود تصویر",
        note: "هوش مصنوعی، حرکت روان‌تر، نویز، وضوح",
        panel: Panel::Enhance,
        inside: &[
            "بازسازی با هوش مصنوعی: ai کیفیت",
            "شدت بازسازی: قدرت کندی",
            "حرکت روان‌تر: فریم میانی نرم فریم‌ریت fps",
            "تنظیم خودکار نور و رنگ هر صحنه: اتوماتیک روشنایی",
            "کم کردن نویز: دانه",
            "تیز کردن تصویر نرم و تار: وضوح شارپ",
            "بزرگ‌نمایی باکیفیت: کیفیت",
            "صاف کردن پله‌های رنگ: نوار باند",
        ],
    },
    Page {
        group: "صدا و تصویر",
        icon: "scene",
        title: "پیدا کردن صحنه با توصیف",
        note: "بنویسید «ماشین قرمز زیر باران» تا فیلم همان‌جا برود",
        panel: Panel::Find,
        inside: &["پیدا کردن صحنه با توصیف: جست‌وجو جستجو تصویر عکس"],
    },
    Page {
        group: "زیرنویس و زبان",
        icon: "subtitle",
        title: "زیرنویس",
        note: "انتخاب، زمان، ترجمه، ساختن از صدا",
        panel: Panel::Tracks,
        inside: &[
            "انتخاب زیرنویس: خاموش زبان",
            "زمان زیرنویس: جلو عقب تاخیر هماهنگ",
            "ترجمهٔ زیرنویس: فارسی انگلیسی",
            "ساختن زیرنویس از صدا: مدل",
            "کیفیت پخش از وب: یوتیوب",
        ],
    },
    Page {
        group: "زیرنویس و زبان",
        icon: "look",
        title: "ظاهر زیرنویس",
        note: "قلم، رنگ، اندازه، دورخط",
        panel: Panel::Look,
        inside: &[
            "اندازهٔ زیرنویس: بزرگ کوچک",
            "رنگ زیرنویس",
            "قلم زیرنویس: فونت font",
            "دورخط، سایه و زمینهٔ زیرنویس",
        ],
    },
    Page {
        group: "زیرنویس و زبان",
        icon: "language",
        title: "صدای فیلم",
        note: "زبان و دوبله، زمان صدا",
        panel: Panel::Audio,
        inside: &["زبان صدا و دوبله", "زمان صدا: جلو عقب تاخیر هماهنگ"],
    },
    Page {
        group: "زیرنویس و زبان",
        icon: "dub",
        title: "دوبلهٔ فارسی",
        note: "خواندن حرف‌های فیلم با صدای فارسی",
        panel: Panel::Dub,
        inside: &[
            "صدای مرد یا زن دوبله: گوینده",
            "بلندی صدای اصلی زیر دوبله: آرام خاموش",
        ],
    },
    Page {
        group: "کنترل",
        icon: "keys",
        title: "میان‌برهای موس و کیبورد",
        note: "کار هر کلید و هر کلیک",
        panel: Panel::Keys,
        inside: &["کلیک، چرخ موس و کلیدها: شورتکات میانبر ماوس صفحه‌کلید"],
    },
    Page {
        group: "کنترل",
        icon: "more",
        title: "دکمه‌های نوار پایین",
        note: "کدام‌ها باشند و به چه ترتیبی",
        panel: Panel::Bar,
        inside: &["چیدمان نوار پایین: دکمه"],
    },
    Page {
        group: "کنترل",
        icon: "phone",
        title: "گوشی",
        note: "کنترل، صدا و تصویر در گوشی",
        panel: Panel::Phone,
        inside: &["کنترل با گوشی: موبایل ریموت", "کد اتصال گوشی: qr"],
    },
    Page {
        group: "کنترل",
        icon: "cast",
        title: "تلویزیون",
        note: "پخش روی تلویزیون خانه",
        panel: Panel::Tv,
        inside: &[
            "نوشتن زیرنویس روی تصویر تلویزیون",
            "تبدیل فیلم برای تلویزیون",
        ],
    },
    Page {
        group: "برنامه",
        icon: "app",
        title: "پنجره و پخش",
        note: "روی پنجره‌ها، فایل تازه، سرعت، نمای دور",
        panel: Panel::General,
        inside: &[
            "ماندن روی پنجره‌های دیگر: همیشه رو",
            "فایل تازه کجا باز شود: پنجرهٔ مستقل جدید",
            "سرعت پخش: تند کند",
            "نمای راه دور: بزرگ",
        ],
    },
    Page {
        group: "برنامه",
        icon: "settings",
        title: "کارهای خودکار و حافظه",
        note: "پوشه، تیتراژ، هماهنگی، یوتیوب، یاد فیلم‌ها",
        panel: Panel::Automatic,
        inside: &[
            "افزودن خودکار ویدئوهای همان پوشه: فهرست پخش سریال",
            "هماهنگ شدن خودکار زیرنویس با صدا",
            "رد شدن خودکار از تیتراژ: سریال",
            "یوتیوب و سایت‌های مشابه: افزونه وب",
            "تازه کردن خودکار فهرست فیلم‌ها: بروزرسانی آپدیت ویکی‌داده",
            "پاک کردن یاد فیلم‌ها: تاریخچه حافظه",
        ],
    },
    Page {
        group: "برنامه",
        icon: "popcorn",
        title: "پیشنهاد فیلم",
        note: "فیلم‌های هم‌سبک، و تازه کردن فهرست فیلم‌ها",
        panel: Panel::Suggest,
        inside: &["تازه کردن فهرست فیلم‌ها: بروزرسانی آپدیت جدید"],
    },
    Page {
        group: "برنامه",
        icon: "speed",
        title: "وضعیت پخش",
        note: "فیلم چطور پخش می‌شود و چرا روان نیست",
        panel: Panel::Status,
        inside: &[
            "روان نبودن فیلم: لگ کندی گیر کردن پرش فریم",
            "باز شدن فیلم با کارت گرافیک: hardware decode",
            "قالب، اندازه و رنگ فیلم: hdr کدک اطلاعات codec",
        ],
    },
];

/// بدون جست‌وجو همهٔ صفحه‌ها زیر عنوانشان؛ با جست‌وجو تنظیم‌هایی که همهٔ واژه‌ها را دارند.
fn find(words: &str) -> Vec<OptionEntry> {
    let words = normalize(words);
    let words: Vec<_> = words.split_whitespace().collect();
    let entry = |page: &Page, heading: &str, title: &str, note: &str| OptionEntry {
        heading: heading.into(),
        icon: page.icon.into(),
        title: title.into(),
        note: note.into(),
        panel: page.panel,
    };
    if words.is_empty() {
        let mut last = "";
        return PAGES
            .iter()
            .map(|page| {
                let heading = if page.group == last { "" } else { page.group };
                last = page.group;
                entry(page, heading, page.title, page.note)
            })
            .collect();
    }
    let has = |text: &str| {
        let text = normalize(text);
        words.iter().all(|word| text.contains(word))
    };
    let mut found = Vec::new();
    for page in &PAGES {
        if has(page.title) {
            found.push(entry(page, "", page.title, page.note));
        }
        for inside in page.inside {
            let title = inside.split(": ").next().unwrap_or(inside);
            if has(inside) && title != page.title {
                found.push(entry(page, "", title, &format!("در «{}»", page.title)));
            }
        }
    }
    found
}

impl PlayerWindow {
    pub fn show_options(&self, words: &str) {
        self.model()
            .set_options(ModelRc::new(VecModel::from(find(words))));
    }

    pub fn open_option(self: &Rc<Self>, panel: Panel) {
        match panel {
            // این منو با باز شدنش دنبال تلویزیون هم می‌گردد.
            Panel::Tv => self.act(Action::Tv),
            Panel::Suggest => self.act(Action::Suggest),
            Panel::Find => {
                self.search_scenes(true);
                self.show_panel(panel);
            }
            panel => self.show_panel(panel),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(words: &str) -> Vec<String> {
        let found = find(words);
        found.iter().map(|e| e.title.to_string()).collect()
    }

    #[test]
    fn every_page_is_listed_once_under_its_group() {
        let all = find("");
        assert_eq!(all.len(), PAGES.len());
        assert_eq!(all.iter().filter(|e| !e.heading.is_empty()).count(), 4);
        for (i, page) in PAGES.iter().enumerate() {
            assert!(PAGES[..i].iter().all(|p| p.panel != page.panel));
        }
    }

    #[test]
    fn a_setting_is_found_by_the_word_the_viewer_uses() {
        assert!(titles("فونت").contains(&"قلم زیرنویس".into()));
        assert!(titles("رنگ زيرنويس").contains(&"رنگ زیرنویس".into()));
        assert!(titles("یوتیوب").contains(&"یوتیوب و سایت‌های مشابه".into()));
        assert!(titles("شورتکات").len() == 1);
        assert!(titles("هواپیما").is_empty());
    }
}
