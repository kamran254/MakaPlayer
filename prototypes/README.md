# نمونه‌های آزمایشی

این دو برنامه فقط برای انتخاب چارچوب رابط کاربری ساخته شده‌اند و بخشی از پلیر نهایی نیستند.
نتیجه در [ADR 0001](../docs/adr/0001-ui-framework.md) است.

- `slint-mpv`: رابط Slint
- `qt-mpv`: رابط Qt Quick با CXX-Qt

## اجرا

libmpv نسخهٔ توسعه لازم است. اگر در مسیر پیش‌فرض نیست:

- `MPV_LIB_DIR`: پوشهٔ `mpv.lib` (ویندوز) یا `libmpv.so`
- `MPV_INCLUDE_DIR`: پوشه‌ای که `mpv/client.h` در آن است (فقط `qt-mpv`)

در ویندوز `libmpv-2.dll` باید کنار فایل اجرایی یا در `PATH` باشد. نمونهٔ Qt به Qt 6 هم نیاز دارد.

```sh
cd prototypes/slint-mpv
cargo run --release -- "D:\Series\ep 2.mp4"
```

با `MAKA_STATS=1` زمان پخش و تعداد فریم‌های جاافتاده چاپ می‌شود.
