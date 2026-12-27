# Maka Player

پخش‌کنندهٔ ویدئوی متن‌باز و قابل شخصی‌سازی برای ویندوز ۱۰ و ۱۱، نوشته‌شده با Rust.

An open source, customizable video player for Windows 10 and 11, written in Rust.

> **وضعیت:** در مراحل اولیه. ویدئو را پخش می‌کند و فهرست پخش، انتخاب زیرنویس و صدا، نصب‌کننده و سه تنظیم [REQUIREMENTS.md](REQUIREMENTS.md) را دارد.
>
> **Status:** early development. It plays video, with a playlist, subtitle and audio track selection, an installer and the three settings in [REQUIREMENTS.md](REQUIREMENTS.md).

## ساخت و اجرا / Build and run

[Rust](https://rustup.rs) لازم است. نسخهٔ درست خودکار از `rust-toolchain.toml` خوانده می‌شود.

```sh
cargo test --workspace
cargo run --release -p maka-ui -- "D:\Series\ep 2.mp4"
```

برای پخش، `libmpv-2.dll` باید کنار `MakaPlayer.exe` باشد (در زمان اجرا بارگذاری می‌شود و برای ساخت لازم نیست). آن را از بستهٔ `mpv-dev-x86_64` در [mpv-player-windows](https://sourceforge.net/projects/mpv-player-windows/files/libmpv/) بردارید. روی لینوکس بستهٔ `libmpv2` کافی است.

Playback needs `libmpv-2.dll` next to `MakaPlayer.exe`. It is loaded at run time and is not needed to build. Take it from the `mpv-dev-x86_64` package linked above. On Linux, install `libmpv2`.

### کلیدها / Keys

| کلید / Key | کار / Action |
| --- | --- |
| Space | پخش و مکث / Play, pause |
| ← → | ۵ ثانیه عقب و جلو / Seek 5 s |
| ↑ ↓ | صدا / Volume |
| M | بی‌صدا / Mute |
| Page Up, Page Down | ویدئوی قبلی و بعدی / Previous, next |
| F, F11 | تمام‌صفحه / Full screen |
| L | فهرست پخش / Playlist |
| S | زیرنویس و صدا / Subtitles and audio |
| Ctrl+O | باز کردن فایل / Open file |
| Esc | بستن پنل یا خروج از تمام‌صفحه / Close panel, leave full screen |

## مستندات / Documentation

- [نیازمندی‌ها](REQUIREMENTS.md)
- [معماری](docs/ARCHITECTURE.md)
- [نقشهٔ راه](docs/PHASES.md)
- [تصمیم‌های معماری](docs/adr/0001-ui-framework.md)
- [سند طراحی نرم‌افزار](docs/Maka_Player_Software_Design_Document_FA.docx)

## مجوز / License

کد: [MIT](LICENSE). بستهٔ نصب ویندوز به‌خاطر libmpv با شرایط GPLv3 پخش می‌شود؛ [توضیح](installer/README.md).

Code: [MIT](LICENSE). The Windows installer bundles libmpv and is distributed under the GPLv3; see [installer](installer/README.md).
