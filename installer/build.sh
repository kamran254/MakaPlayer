#!/usr/bin/env bash
# ساخت نصب‌کنندهٔ ویندوز روی لینوکس.
# استفاده: installer/build.sh مسیر/libmpv-2.dll
# پیش‌نیاز: cargo-zigbuild، zig، cmake، mingw-w64 (برای windres) ، nsis و python3.
set -euo pipefail
cd "$(dirname "$0")/.."
mpv=${1:?"path to libmpv-2.dll is required"}
target=x86_64-pc-windows-gnullvm
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
dist=target/dist

cargo zigbuild --release --locked --target "$target" -p maka-ui
rm -rf "$dist"
mkdir -p "$dist/licenses"
cp "target/$target/release/MakaPlayer.exe" "$dist/"
cp "$mpv" "$dist/libmpv-2.dll"
cp installer/licenses/* "$dist/licenses/"
cp LICENSE "$dist/licenses/MIT.txt"
python3 -B installer/rust-licenses.py "$target" "$dist/licenses/Rust-libraries.txt"
chmod -x "$dist"/*.exe "$dist"/*.dll
makensis -V2 -INPUTCHARSET UTF8 -DVERSION="$version" -DFILES="$PWD/$dist" -DSETUP_X64 installer/maka-player.nsi
# بستهٔ کوچک برای کسی که نسخه‌ای با همین موتور پخش دارد.
makensis -V2 -INPUTCHARSET UTF8 -DVERSION="$version" -DFILES="$PWD/$dist" -DSETUP_X64 \
  -DUPDATE="$(stat -c %s "$dist/libmpv-2.dll")" installer/maka-player.nsi
ls -l "MakaPlayer-$version"-*.exe
