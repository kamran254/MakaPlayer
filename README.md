# Maka Player

پخش‌کنندهٔ ویدئوی متن‌باز و قابل شخصی‌سازی برای ویندوز ۱۰ و ۱۱، نوشته‌شده با Rust.

An open source, customizable video player for Windows 10 and 11, written in Rust.

> **وضعیت:** در مراحل اولیه. ویدئو را از کامپیوتر و وب پخش می‌کند، رنگ و صدا و جمله‌های فیلم را می‌شناسد و فهرست پخش، انتخاب زیرنویس و صدا، نصب‌کننده و سه تنظیم [REQUIREMENTS.md](REQUIREMENTS.md) را دارد.
>
> **Status:** early development. It plays video from disk and the web, knows the film's colours, loudness and lines, and has a playlist, subtitle and audio track selection, an installer and the three settings in [REQUIREMENTS.md](REQUIREMENTS.md).

## ساخت و اجرا / Build and run

[Rust](https://rustup.rs) لازم است. نسخهٔ درست خودکار از `rust-toolchain.toml` خوانده می‌شود.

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
| راست‌کلیک / Right click | حلقهٔ فرمان / Command ring |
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
| T، L، G، K | زیرنویس، فهرست، تنظیمات، میان‌برها / Tracks, playlist, settings, shortcuts |
| O، Ctrl+O | پخش از وب، باز کردن فایل / Play from the web, open a file |
| Esc | یک قدم به عقب / One step back |

## مستندات / Documentation

- [نیازمندی‌ها](REQUIREMENTS.md)
- [معماری](docs/ARCHITECTURE.md)
- [نقشهٔ راه](docs/PHASES.md)
- [تصمیم‌های معماری](docs/adr/0001-ui-framework.md)
- [سند طراحی نرم‌افزار](docs/Maka_Player_Software_Design_Document_FA.docx)

## مجوز / License

کد: [MIT](LICENSE). بستهٔ نصب ویندوز به‌خاطر libmpv با شرایط GPLv3 پخش می‌شود؛ [توضیح](installer/README.md).

Code: [MIT](LICENSE). The Windows installer bundles libmpv and is distributed under the GPLv3; see [installer](installer/README.md).
