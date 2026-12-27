# مدل‌های بازسازی تصویر

این فایل‌ها شبکه‌های عصبی آموزش‌دیده به زبان سایه‌زن mpv هستند و هر چهار تا
«روشنایی» تصویر را دو برابر می‌کنند.

| سطح | فایل | پروژه | مجوز |
| --- | --- | --- | --- |
| سبک | `CuNNy-faster-DS.glsl` | [CuNNy](https://github.com/funnyplanter/CuNNy) | LGPL-3.0-or-later |
| متعادل | `CuNNy-3x12-DS.glsl` | CuNNy | LGPL-3.0-or-later |
| قوی | `ArtCNN_C4F16_DS.glsl` | [ArtCNN](https://github.com/Artoriuz/ArtCNN) | MIT |
| حداکثر | `ArtCNN_C4F32_DS.glsl` | ArtCNN | MIT |

تغییرهای ما نسبت به نسخهٔ اصلی: بخش `#extension` وسط سایه‌زن برداشته شده چون
OpenGL آن را نمی‌پذیرد، خروجی آخر ArtCNN یک کاناله اعلام شده، و شبکه از نسبت
بزرگ‌نمایی ۰٫۹۵ به بالا اجرا می‌شود. وزن‌ها دست نخورده‌اند.
