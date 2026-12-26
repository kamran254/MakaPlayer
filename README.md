# Maka Player

پخش‌کنندهٔ ویدئوی متن‌باز و قابل شخصی‌سازی برای ویندوز ۱۰ و ۱۱، نوشته‌شده با Rust.

An open source, customizable video player for Windows 10 and 11, written in Rust.

> **وضعیت:** در مراحل اولیه. هنوز ویدئو پخش نمی‌کند. فعلاً تنظیمات، فهرست پخش و منطق پنجره‌ها آماده است و با ابزار خط فرمان آزموده می‌شود.
>
> **Status:** early development. It does not play video yet. Settings, playlists and window rules work and can be tried from the command line.

## ساخت و اجرا / Build and run

[Rust](https://rustup.rs) لازم است. نسخهٔ درست خودکار از `rust-toolchain.toml` خوانده می‌شود.

```sh
cargo test --workspace
cargo run -p maka-cli -- --help
cargo run -p maka-cli -- "D:\Series\ep 2.mp4"
```

## مستندات / Documentation

- [نیازمندی‌ها](REQUIREMENTS.md)
- [معماری](docs/ARCHITECTURE.md)
- [نقشهٔ راه](docs/PHASES.md)
- [تصمیم‌های معماری](docs/adr/0001-ui-framework.md)
- [سند طراحی نرم‌افزار](docs/Maka_Player_Software_Design_Document_FA.docx)

## مجوز / License

[MIT](LICENSE)
