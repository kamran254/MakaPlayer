# Maka Player

پخش‌کنندهٔ ویدئوی متن‌باز و قابل شخصی‌سازی برای ویندوز ۱۰ و ۱۱، نوشته‌شده با Rust.

An open source, customizable video player for Windows 10 and 11, written in Rust.

> **وضعیت:** در مراحل اولیه. ویدئو را از کامپیوتر و وب پخش می‌کند، رنگ و صدا و جمله‌های فیلم را می‌شناسد و فهرست پخش، انتخاب زیرنویس و صدا، نصب‌کننده و سه تنظیم [REQUIREMENTS.md](REQUIREMENTS.md) را دارد.
>
> **Status:** early development. It plays video from disk and the web, knows the film's colours, loudness and lines, and has a playlist, subtitle and audio track selection, an installer and the three settings in [REQUIREMENTS.md](REQUIREMENTS.md).

## ساخت و اجرا / Build and run

[Rust](https://rustup.rs)، CMake و یک کامپایلر ++C لازم است (برای تشخیص گفتار). نسخهٔ درست خودکار از `rust-toolchain.toml` خوانده می‌شود. / Needs Rust, CMake and a C++ compiler.

```sh
cargo test --workspace
cargo run --release -p maka-ui -- "D:\Series\ep 2.mp4"
```

برای پخش، `libmpv-2.dll` باید کنار `MakaPlayer.exe` باشد (در زمان اجرا بارگذاری می‌شود و برای ساخت لازم نیست). آن را از بستهٔ `mpv-dev-x86_64` در [mpv-player-windows](https://sourceforge.net/projects/mpv-player-windows/files/libmpv/) بردارید. روی لینوکس بستهٔ `libmpv2` کافی است.

Playback needs `libmpv-2.dll` next to `MakaPlayer.exe`. It is loaded at run time and is not needed to build. Take it from the `mpv-dev-x86_64` package linked above. On Linux, install `libmpv2`.

### کلیدها / Keys

همه را می‌شود در منوی «میان‌برها» (K) عوض کرد، به کلید یا دکمه و چرخ موس. کلیدها با صفحه‌کلید فارسی هم کار می‌کنند.

Every shortcut can be changed in the shortcuts menu (K), to a key, a mouse button or the wheel.

| موس / Mouse | کار / Action |
| --- | --- |
| کلیک / Click | پخش و توقف / Play, pause |
| دوبار کلیک / Double click | تمام‌صفحه / Full screen |
| چرخ / Wheel | صدا / Volume |
| راست‌کلیک / Right click | حلقهٔ فرمان؛ مثل بقیه قابل تغییر، مثلاً به پخش و توقف / Command ring; can be changed, e.g. to play and pause |
| راست‌کلیک نگه‌دار و چرخ / Hold right + wheel | ۵ ثانیه عقب و جلو / Seek 5 s |
| فشار چرخ / Middle click | «چی گفت؟» / Replay the last line slower and clearer |
| دکمه‌های کناری / Side buttons | جملهٔ قبل و بعد / Previous, next line |

| کلید / Key | کار / Action |
| --- | --- |
| Space، ← →، ↑ ↓، M | پخش، ۵ ثانیه، صدا، بی‌صدا / Play, seek, volume, mute |
| Ctrl + ← → | یک دقیقه / Seek 1 min |
| 0 … 9 | پرش به ۰ تا ۹۰ درصد / Jump to 0–90% |
| R، comma، period | چی گفت؟، جملهٔ قبل، جملهٔ بعد / Replay, previous, next line |
| F | پیدا کردن صحنه با جمله / Find a scene by its line |
| Enter, F11 | تمام‌صفحه / Full screen |
| D | نمای راه دور / View from a distance |
| N | حالت بعدی صدا / Next sound mood |
| S، P، I | صدا، نور و رنگ، بهبود تصویر / Sound, picture, enhancement |
| Shift + F | پیدا کردن صحنه با توصیف / Find a scene by describing it |
| Z، Shift + P | حرکت روان‌تر، نور و رنگ خودکار هر صحنه / Smooth motion, automatic light per scene |
| Shift + I | وضعیت پخش / Playback status |
| A | سطح بازسازی با هوش مصنوعی / AI enhancement level |
| V، B | زیرنویس بعدی، زبان بعدی صدا / Next subtitle, next audio language |
| Y | هماهنگ کردن زیرنویس با صدا، یا برگرداندن آن / Sync the subtitle to the audio, or undo it |
| T، L، G، K | زیرنویس و زبان، فهرست، تنظیمات، میان‌برها / Tracks, playlist, settings, shortcuts |
| E | همین جمله به زبان دیگر / Replay the line in the other language |
| J | رد کردن تیتراژ، و دوباره همان کلید برای برگشت / Skip the titles, press again to go back |
| Shift + D | دوبلهٔ فارسی بدون اینترنت / Persian dubbing, offline |
| C | گفت‌وگوی همیشه واضح / Always-clear dialogue |
| X | تا این‌جا چه شد؟ / The story so far |
| W | ساختن زیرنویس از صدای فیلم، یا توقف آن / Write a subtitle from the sound, or stop |
| H | کنترل با گوشی / Phone remote |
| U | پخش روی تلویزیون / Play on the TV |
| Q | پیشنهاد فیلم / Similar films |
| Ctrl + کلیک، Shift + W | این کی بود؟ / Who was that? |
| Ctrl + PageUp، PageDown | فصل قبل و بعد / Previous, next chapter |
| O، Ctrl+O | پخش از وب، باز کردن فایل / Play from the web, open a file |
| Esc | یک قدم به عقب / One step back |

### تنظیمات / Settings

کلید G یا چرخ‌دندهٔ نوار پایین «همهٔ تنظیمات» را باز می‌کند: صدا، تصویر، زیرنویس، میان‌برها، گوشی، تلویزیون و خود برنامه، همه در یک صفحه و با جست‌وجو. فلش بالای هر منو به همین صفحه برمی‌گردد.

G or the gear opens every setting in one searchable list; the arrow at the top of each menu returns to it.

### پیشنهاد فیلم / Similar films

کلید Q نام چند فیلم خوب را نشان می‌دهد که هم‌ژانر و هم‌سبک فیلم در حال پخش‌اند. فیلم از نام فایل شناخته می‌شود؛ اگر نشد، نامش را فارسی یا انگلیسی بنویسید. فهرست (حدود ۹۰ هزار فیلم و سریال از ویکی‌داده، با فیلم‌های ایرانی، CC0) همراه برنامه است. اگر فیلم در آن نبود، دکمهٔ «جست‌وجو در اینترنت» آن را در ویکی‌داده پیدا می‌کند: فقط با کلیک شما و فقط نام فیلم فرستاده می‌شود. ژانر، سازنده و بازیگرانش روی کامپیوتر می‌ماند و پیشنهادها همان‌جا حساب می‌شوند. «گرفتن فیلم‌های تازه» فهرست را با فیلم‌ها و سریال‌های بعد از ساخت برنامه کامل می‌کند؛ می‌شود آن را ماهی یک بار خودکار کرد (در شروع خاموش است) و از فیلم‌های شما چیزی فرستاده نمی‌شود.

Q lists good films of the same genre and style as the one playing. The film is recognised from its file name against a bundled list of about 90,000 titles from Wikidata (CC0), Iranian films included. If the film is missing, “search online” looks it up on Wikidata: only when you click, and only the film's name is sent. What it finds is kept on this computer, where the suggestions are computed. “Get new films” adds films and series released since the bundled list was made; it can also run once a month (off by default), and sends nothing about your films.

پیشنهاد فیلم‌های فهرست پیشاپیش حساب شده‌اند: از شباهت داستان‌ها، حال‌وهوا، ژانر، سازنده و رفت‌وآمد خواننده‌های ویکی‌پدیا بین فیلم‌ها. هیچ متنی از ویکی‌پدیا در برنامه نیست.

Suggestions for bundled films are computed in advance from similar stories, mood, genre, makers and how Wikipedia readers move between films. No Wikipedia text is included.

نام‌های شلوغ (نام سایت، شماره، سال خورشیدی، فینگلیش) و غلط‌های کوچک هم شناخته می‌شوند. اگر فیلم باز پیدا نشد، نام‌های نزدیک را نشان می‌دهد و انتخاب شما برای همان فایل می‌ماند.

Cluttered names, solar years, Persian titles in Latin letters and small typos are understood. If the film still isn't found, close names are listed and your pick is remembered for that file.

### این کی بود؟ / Who was that?

روی یک چهره Ctrl+کلیک کنید یا Shift+W را بزنید. فیلم می‌ایستد و نام بازیگر کنار هر چهره نوشته می‌شود. با کلیک روی چهره، فهرست بازیگران باز می‌شود: نام را کپی کنید، در وب جست‌وجو کنید، یا اگر اشتباه بود نام درست را بزنید تا برنامه یاد بگیرد. بار اول مدلی حدود ۱۱ مگابایت با تأیید شما دانلود می‌شود و عکس بازیگران همان فیلم از ویکی‌انبار می‌آید؛ تصویر فیلم جایی فرستاده نمی‌شود. وقتی برنامه مطمئن نیست، کنار نام علامت سؤال می‌گذارد یا می‌گوید نشناخته است.

Ctrl+click a face, or press Shift+W. The film pauses and the actor's name appears by each face. Click a face for the cast list: copy the name, search the web for it, or pick the right name so the player learns. The first time an 11 MB model is downloaded after you agree, and portraits of that film's cast come from Wikimedia Commons; the film's picture is never sent anywhere. When unsure, the player says so.

### نقشهٔ فیلم / The film map

فصل‌ها، جاهای گفتار و تیتراژ روی نقشه پیداست. نتیجهٔ تحلیل هر فیلم ذخیره می‌شود و بار بعد نقشه همان لحظه آماده است.

The map marks chapters, speech and titles. Each film's analysis is kept, so next time the map is ready at once.

### پیدا کردن صحنه با توصیف / Find a scene by describing it

با Shift+F (یا دکمهٔ «پیدا کردن صحنه با توصیف» کنار ذره‌بین در نوار پایین) بنویسید چه چیزی در تصویر بود، مثلاً «ماشین قرمز زیر باران»، فارسی یا انگلیسی. برنامه نزدیک‌ترین صحنه‌ها را نشان می‌دهد و با کلیک به همان‌جا می‌رود، حتی اگر کسی حرفی نزده باشد. بار اول مدلی حدود ۲۲۰ مگابایت لازم است؛ حجم و زمان پیش از دانلود گفته و پرسیده می‌شود. فیلم در پس‌زمینه و روی همین کامپیوتر دیده می‌شود و نتیجه برای دفعهٔ بعد می‌ماند. جواب‌ها حدس‌اند و گاهی صحنهٔ بی‌ربطی هم بینشان هست. فقط برای فیلم‌های روی کامپیوتر است.

Press Shift+F, or the picture button next to the magnifier, and describe what was on screen, in Persian or English. The player shows the closest scenes and jumps to the one you click, even if nobody spoke. The first time it needs a model of about 220 MB and asks before downloading, with the size and expected time. The film is read in the background on this computer and the result is kept. Answers are guesses, best first. Local files only.

### حرکت روان‌تر و نور هر صحنه / Smooth motion and light per scene

Z بین فریم‌های فیلم فریم‌های میانی می‌سازد تا صحنه‌های پرتحرک نرم‌تر دیده شوند؛ «ملایم» کمی از حس سینما را نگه می‌دارد. اگر کارت گرافیک نرسد، برنامه خودش آن را سبک‌تر یا خاموش می‌کند و خبر می‌دهد. Shift+P نور و رنگ را برای هر صحنه جدا تنظیم می‌کند: صحنهٔ تاریک روشن‌تر می‌شود و صحنهٔ خوب دست نمی‌خورد. هر دو در منوی «بهبود تصویر» هستند.

Z creates in-between frames so fast scenes look smoother, with a gentle mode that keeps some of the film look. If the graphics card can't keep up, it is made lighter or switched off, with a notice. Shift+P corrects light and colour for each scene separately. Both live in the enhancement menu.

### وضعیت پخش / Playback status

Shift+I به زبان ساده می‌گوید فیلم با کارت گرافیک باز می‌شود یا پردازنده، HDR است یا نه، چند فریم جا افتاده، چه چیزی روی تصویر و صدا اثر گذاشته، زیرنویس از کجا آمده و چه کاری در پس‌زمینه است. اگر فیلم روان نباشد، علت و راه حل را هم می‌نویسد. خروجی HDR واقعی نداریم: رنگ فیلم HDR برای نمایشگر معمولی تبدیل می‌شود.

Shift+I says in plain words how the film is being played: graphics card or processor, HDR or not, dropped frames, what changes the picture and sound, where the subtitle came from, and what runs in the background. If playback isn't smooth it names the cause and a fix. There is no true HDR output; HDR films are converted for a normal display.

### فیلم جابه‌جاشده / Moved films

اگر نام یا پوشهٔ فیلمی عوض شود، جای تماشا، تنظیم‌های صدا و تصویر و زیرنویس ساخته‌شده‌اش گم نمی‌شود، چون فیلم از محتوای فایل شناخته می‌شود. فیلم‌هایی که پیش از نسخهٔ ۰٫۱۴ دیده شده‌اند باید یک بار دیگر باز شوند.

Rename or move a film and its position, tuning and generated subtitles stay with it, because it is recognised by its content. Films watched before 0.14 need to be opened once more first.

### نوار پایین / The bottom bar

دکمهٔ «باز کردن» همیشه کنار پخش است. بقیهٔ دکمه‌ها را خودتان بچینید: در منوی سه‌نقطه «چیدن نوار پایین» را بزنید، ردیف‌ها را بکشید و هر کدام را خواستید خاموش کنید. دکمه‌ای که خاموش است یا در پنجرهٔ کوچک جا نمی‌شود، در همان منو می‌ماند.

The open button always sits next to play. Arrange the rest yourself from the three-dot menu: drag rows to reorder, switch off what you don't use. Buttons that are off or don't fit a small window stay in that menu.

### نوار وظیفهٔ ویندوز / The Windows taskbar

ماوس را که روی نشان ماکا در نوار وظیفه نگه دارید، زیر پیش‌نمایش پنجره دکمه‌های قبلی، پخش و توقف و بعدی دیده می‌شوند و با پنجرهٔ کوچک‌شده هم کار می‌کنند. اگر چند پنجره باز باشد، هر کدام دکمه‌های خودش را دارد.

Hover over Maka in the Windows taskbar and the window preview shows previous, play/pause and next. They work while the window is minimized, and every window has its own.

### زیرنویس از صدای فیلم / Subtitles from the sound

اگر فیلم زیرنویس ندارد، W را بزنید یا از منوی زیرنویس شروع کنید. برنامه حرف‌های فیلم را به همان زبان فیلم می‌نویسد، از همان‌جایی که تماشا می‌کنید، و جمله‌ها همان‌طور که نوشته می‌شوند روی تصویر می‌آیند. کار روی همین کامپیوتر انجام می‌شود و صدای فیلم جایی فرستاده نمی‌شود. این امکان خاموش است تا خودتان آن را بخواهید؛ بار اول باید یک مدل دانلود شود و برنامه پیش از آن حجم و زمان تقریبی را می‌گوید و می‌پرسد: «سریع» ۱۹۱ مگابایت یا «دقیق» ۵۷۵ مگابایت. نوشته برای دفعهٔ بعد می‌ماند و می‌شود آن را کنار فیلم ذخیره کرد. نوشتهٔ ماشین گاهی اشتباه دارد، به‌خصوص در زبان‌هایی مثل فارسی و با مدل سریع. پردازنده باید AVX2 داشته باشد (اینتل از ۲۰۱۳، AMD از ۲۰۱۵).

If a film has no subtitle, press W. The player writes down what is said, in the film's own language, starting where you are watching, and lines appear as they are written. It runs on this computer and never sends the sound anywhere. Nothing happens until you ask. The first time it needs a [Whisper](https://github.com/openai/whisper) model, 191 MB (quick) or 575 MB (careful), and tells you the size and the expected time before downloading. The result is kept for next time and can be saved next to the film. Expect mistakes, more so in less common languages. It needs a processor with AVX2. Local files only.

### ترجمهٔ زیرنویس / Subtitle translation

در منوی زیرنویس، زیر «ترجمه»، فارسی یا انگلیسی را انتخاب کنید. برنامه هر زیرنویس متنی را ترجمه می‌کند: فایل کنار فیلم، زیرنویس داخل ویدئو، یا زیرنویسی که از صدا نوشته می‌شود، که همان‌طور جمله به جمله ترجمه می‌شود. از حدود ۴۰ زبان ترجمه می‌کند. کار روی همین کامپیوتر انجام می‌شود. بار اول برای هر زبان یک مدل حدود ۱۴ مگابایتی لازم است (بین دو زبانی که هیچ‌کدام انگلیسی نیست، دو مدل) و برنامه پیش از دانلود حجم و زمان را می‌گوید و می‌پرسد. ترجمه برای دفعهٔ بعد می‌ماند و می‌شود آن را کنار فیلم ذخیره کرد. ترجمهٔ ماشین است و گاهی اشتباه دارد، بیشتر در شوخی و اصطلاح.

Pick Persian or English under "Translation" in the subtitle menu. Any text subtitle can be translated: a file, one inside the video, or one being written from the sound, line by line as it appears. It reads about 40 languages and runs on this computer, with the [Firefox Translations](https://github.com/mozilla/translations) models: about 14 MB per direction, two of them when neither language is English. The size and expected time are shown before downloading. The result is kept and can be saved next to the film. It is machine translation, so expect mistakes, mostly in jokes and idioms.

### ظاهر زیرنویس / How subtitles look

زبانهٔ «ظاهر» در همان منو قلم، رنگ، اندازه و دورخط، سایه یا کادر زیرنویس را عوض می‌کند. پنج قلم فارسی همراه برنامه است و قلم‌های فارسی خود کامپیوتر هم در فهرست هستند. زیرنویس‌هایی که ظاهر خودشان را دارند دست نمی‌خورند، مگر گزینهٔ «برای همهٔ زیرنویس‌ها» روشن باشد.

The "Look" tab of the same menu sets the font, colour, size, and an outline, shadow or box. Five Persian fonts are included and the Persian fonts on your computer are listed too. Subtitles with their own styling keep it unless you choose to restyle all of them.

### زیرنویس هماهنگ با صدا / Subtitles that sync themselves

برنامه گفتار فیلم را پیدا می‌کند و اگر زیرنویس جلو، عقب، یا برای نسخه‌ای با نرخ فریم دیگر باشد، خودش آن را میزان می‌کند. فقط وقتی نتیجه مطمئن است چیزی عوض می‌شود، پیام کوتاهی آن را خبر می‌دهد، و Y آن را برمی‌گرداند. برای فیلم‌های روی کامپیوتر و زیرنویس متنی با دست‌کم ۲۴ جمله کار می‌کند و در تنظیمات خاموش می‌شود. همه چیز روی همین کامپیوتر انجام می‌شود.

The player listens for speech in the film. If a text subtitle is early, late, or made for a version with another frame rate, it is corrected, but only when the result is certain. A short notice says so and Y undoes it. It works for local files and subtitles of at least 24 lines, runs entirely on this computer, and can be turned off in the settings.

### رد کردن تیتراژ و گفت‌وگوی واضح / Title skipping and clear dialogue

وقتی قسمت‌های یک سریال در یک پوشه باشند، برنامه صدای آن‌ها را با هم مقایسه می‌کند و آهنگ تکراری اول و آخر را پیدا می‌کند. دکمهٔ «رد کردن تیتراژ» همان‌جا روی فیلم و روی گوشی دیده می‌شود، و در تنظیمات می‌شود کاری کرد که خودش رد شود. برای قسمت‌های ۵ تا ۱۰۰ دقیقه‌ای کار می‌کند.

«گفت‌وگوی همیشه واضح» حرف‌های آرام را بلندتر می‌کند و انفجار و موسیقی بلند را پیش از رسیدن پایین می‌آورد. چون فیلم از قبل شنیده شده، صدا یک‌دفعه بالا و پایین نمی‌پرد. برای فیلم‌های روی کامپیوتر کار می‌کند، و صدای گوشی هم همان است.

When the episodes of a series sit in one folder, the player compares their sound, finds the shared opening and closing music, and offers to skip it, on screen and on the phone, or by itself if you turn that on. Always-clear dialogue raises quiet speech and lowers explosions and loud music before they arrive, on the computer and on the phone. Both work for local files, on this computer.

### تا این‌جا چه شد؟ / The story so far

وقتی فیلم نیمه‌کاره‌ای را بعد از چند ساعت ادامه می‌دهید، دکمهٔ «تا این‌جا چه شد؟» روی فیلم می‌آید. برنامه چند لحظهٔ مهم از همان بخشی را که دیده‌اید پشت سر هم نشان می‌دهد، حداکثر حدود یک دقیقه، و به همان‌جا برمی‌گردد. چیزی از ادامهٔ فیلم لو نمی‌رود. لحظه‌ها از روی گفت‌وگو و بلندی صدا انتخاب می‌شوند. کلید جلو تکهٔ بعد را می‌آورد و X هر وقت خواستید آن را شروع یا تمام می‌کند. فقط برای فیلم‌های روی کامپیوتر است.

When you return to a half-watched film after a few hours, the player offers to play a few key moments from the part you have already seen, about a minute at most, then goes back to where you were. Nothing ahead is spoiled. Moments are chosen from the dialogue and the loudness of the sound. Local files only.

### کنترل با گوشی / Phone remote

در منوی «گوشی» (H) روشن می‌شود. دوربین گوشی را روی کد بگیرید تا صفحهٔ کنترل در مرورگر باز شود: پخش، صدا، نقشهٔ فیلم، زبان صدا و زیرنویس (فایل جدا یا داخل خود ویدئو)، فهرست پخش، تمام‌صفحه و برگشتن از آن، بستن برنامه با تأیید، «چی گفت؟» و پیدا کردن صحنه با نوشتن یک جمله. کوچک کردن پنجره عمداً در گوشی نیست. نصب برنامه و اینترنت لازم نیست؛ فقط گوشی و کامپیوتر باید به یک شبکه وصل باشند. تا روشنش نکنید هیچ درگاهی باز نمی‌شود، فقط نشانی‌های شبکهٔ داخلی پذیرفته می‌شوند، و هر فرمان باید کلیدِ داخل کد را داشته باشد. ارتباط HTTP ساده و بدون رمزنگاری است، پس روی وای‌فای عمومی روشنش نکنید. در ویندوز، کنترل با گوشی فقط در همان شبکه‌ای باز است که روشنش کرده‌اید و در وای‌فای دیگر بسته می‌ماند. «کد تازه» گوشی‌های قبلی را قطع می‌کند.

#### تماشا در گوشی / Watch on the phone

«تصویر اینجا» را در صفحهٔ گوشی بزنید تا فیلم همان‌جا، هماهنگ با کامپیوتر، دیده شود. گوشی را بچرخانید تا تصویر همهٔ صفحه را بگیرد؛ با یک ضربه کنترل‌ها می‌آیند. زیرنویس را خود گوشی می‌نویسد، پس همیشه تیز است. کامپیوتر نسخهٔ کوچک‌شده‌ای از فیلم را همان لحظه می‌سازد و با شبکهٔ خانه می‌فرستد؛ برای تصویر 720 حدود یک هستهٔ پردازنده کار می‌برد. با زدن دوبارهٔ دکمه، کیفیت ۴۸۰، ۷۲۰ یا ۱۰۸۰ را انتخاب کنید. دو گوشی می‌توانند هم‌زمان تماشا کنند. فقط برای فیلم‌های روی کامپیوتر است و آیفون به iOS 17.1 یا تازه‌تر نیاز دارد.

Tap "تصویر اینجا" (picture here) on the phone page to watch the film there, in step with the computer. Turn the phone sideways to fill the screen; one tap brings the controls. The phone draws text subtitles itself, so they stay sharp. The computer makes a smaller H.264 copy as you watch and sends it over the home network, using about one CPU core at 720p. Tap the button again to choose 480, 720 or 1080. Up to two phones at once, local files only, iPhone needs iOS 17.1 or later.

#### گوشی به‌جای هدفون / Phone as headphones

«صدا اینجا» را در صفحهٔ گوشی بزنید تا صدای فیلم از هدفون همان گوشی شنیده شود و کامپیوتر ساکت بماند. چند نفر می‌توانند هم‌زمان گوش بدهند و هر کدام زبان خودشان را انتخاب کنند. گوشی ساعت فیلم را دنبال می‌کند تا صدا با تصویر یکی بماند؛ اگر هدفون بلوتوث تأخیر دارد، با «زودتر» و «دیرتر» درستش کنید. اگر گوشی وسط پخش قطع شود، فیلم می‌ایستد تا بلندگو ناگهان روشن نشود. فقط برای فیلم‌های روی دیسک است، نه فیلم وب.

Turn it on in the phone menu (H) and point the phone's camera at the code. The remote opens in the browser, with no app and no internet; both devices only need to be on the same network. No port is open until you turn it on, only private network addresses are accepted, and every command needs the key in the code. Traffic is plain, unencrypted HTTP, so don't use it on public Wi-Fi. On Windows the remote only opens in the network where you turned it on. A new code disconnects earlier phones.

### پخش روی تلویزیون / Play on the TV

کلید U را بزنید (یا از منوی سه‌نقطه «پخش روی تلویزیون») و تلویزیون را انتخاب کنید. تلویزیون باید روشن و به همان شبکهٔ خانه وصل باشد و DLNA داشته باشد، مثل بیشتر تلویزیون‌های سامسونگ، ال‌جی و سونی. روی تلویزیون چیزی نصب نمی‌شود؛ بار اول شاید خودش اجازه بخواهد. همهٔ کنترل‌ها همان قبلی‌اند: کیبورد، موس، نقشهٔ فیلم و گوشی، و توقف با کنترل خود تلویزیون هم این‌جا دیده می‌شود.

اگر تلویزیون فرمت فیلم را بشناسد، خود فایل با کیفیت اصلی فرستاده می‌شود. اگر نشناسد (مثلاً صدای DTS)، یا زبان دیگری انتخاب کنید، کامپیوتر فیلم را هم‌زمان به H.264 و AC-3 تبدیل می‌کند، حداکثر با کیفیت ۱۰۸۰. زیرنویس متنی جدا فرستاده می‌شود؛ اگر تلویزیون نشانش نداد یا فارسی را خراب نشان داد، «نوشتن زیرنویس روی خود تصویر» را روشن کنید.

محدودیت‌ها: فقط فیلم‌های روی کامپیوتر، نه فیلم وب. سرعت پخش و «داستان تا این‌جا» روی تلویزیون کار نمی‌کند. فیلم HDR اگر تبدیل شود کم‌رنگ دیده می‌شود. زیرنویسی که هنوز در حال ساخته شدن است، کامل روی تلویزیون به‌روز نمی‌شود. فایل فقط به نشانی همان تلویزیون و با یک نشانی تصادفی داده می‌شود. تا امروز فقط با تلویزیون شبیه‌سازی‌شده آزمایش شده است.

Press U and pick a TV. It must be on, on the same home network and support DLNA, as most Samsung, LG and Sony sets do. Nothing is installed on it. Every control keeps working: keyboard, mouse, film map and phone. The original file is sent when the TV knows the format; otherwise the computer converts it on the fly to H.264 and AC-3, up to 1080p. Text subtitles are sent separately, or drawn on the picture with your own font. Local files only. So far tested only with an emulated TV.

### بازسازی با هوش مصنوعی / AI enhancement

در منوی «بهبود تصویر» (I) روشن می‌شود و لبه‌ها و جزئیات فیلم را هنگام پخش با شبکهٔ عصبی دوباره می‌سازد. چهار سطح دارد، از «سبک» تا «حداکثر»، و یک لغزندهٔ شدت. در حالت «خودکار»، پلیر زمان کار کارت گرافیک را می‌سنجد و سنگین‌ترین سطحی را برمی‌دارد که فیلم را کند نکند؛ سطح دستی هم اگر سنگین باشد موقتاً سبک‌تر می‌شود. کارت گرافیک باید OpenGL 4.3 داشته باشد. مدل‌ها و مجوزشان در [crates/maka-ai/models](crates/maka-ai/models/README.md) است.

Turn it on in the enhancement menu (I). Neural networks rebuild edges and detail during playback, at four levels plus a strength slider. In automatic mode the player times the graphics card and uses the heaviest level that keeps the film smooth; a level you pick yourself is lowered for a while if it is too heavy. It needs OpenGL 4.3.

## گزارش خطا / Log

برنامهٔ نصب‌شده خطاهایش را در `%APPDATA%\MakaPlayer\log.txt` می‌نویسد. این فایل فقط روی همین کامپیوتر است و نام فیلم‌ها ممکن است در آن باشد.

The installed player writes problems to `%APPDATA%\MakaPlayer\log.txt`. The file stays on this computer and may contain film names.

## مستندات / Documentation

- [نیازمندی‌ها](REQUIREMENTS.md)
- [معماری](docs/ARCHITECTURE.md)
- [نقشهٔ راه](docs/PHASES.md)
- [تصمیم‌های معماری](docs/adr/0001-ui-framework.md)
- [سند طراحی نرم‌افزار](docs/Maka_Player_Software_Design_Document_FA.docx)

## مجوز / License

کد: [MIT](LICENSE)، به‌جز [مدل‌های CuNNy](crates/maka-ai/models/README.md) که LGPL-3.0 دارند. [مدل گفتار](crates/maka-speech/model/README.md) هم MIT است. بستهٔ نصب ویندوز به‌خاطر libmpv با شرایط GPLv3 پخش می‌شود؛ [توضیح](installer/README.md).

Code: [MIT](LICENSE), except the [CuNNy models](crates/maka-ai/models/README.md), which are LGPL-3.0. The Windows installer bundles libmpv and is distributed under the GPLv3; see [installer](installer/README.md).
