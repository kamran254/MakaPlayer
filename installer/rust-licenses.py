#!/usr/bin/env python3
"""متن مجوز همهٔ کتابخانه‌های Rust که درون MakaPlayer.exe هستند.

استفاده: rust-licenses.py target خروجی.txt
فهرست از Cargo.lock و متن‌ها از بسته‌هایی می‌آید که cargo برای همین ساخت دانلود کرده است.
"""

import collections
import json
import pathlib
import subprocess
import sys

NAMES = ("licen", "copying", "copyright", "notice", "unlicense")


def cargo(*args):
    done = subprocess.run(["cargo", *args, "--locked"], check=True, capture_output=True, text=True)
    return done.stdout


def main():
    target, out = sys.argv[1], pathlib.Path(sys.argv[2])
    tree = cargo("tree", "-p", "maka-ui", "-e", "normal", "--target", target,
                 "--prefix", "none", "-f", "{p}")
    used = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    packages = json.loads(cargo("metadata", "--format-version", "1"))["packages"]
    packages = [p for p in packages if p["source"] and (p["name"], "v" + p["version"]) in used]
    packages.sort(key=lambda p: (p["name"], p["version"]))

    texts, bare = collections.OrderedDict(), []
    for package in packages:
        title = f"{package['name']} {package['version']}"
        folder = pathlib.Path(package["manifest_path"]).parent
        files = sorted(f for f in folder.iterdir()
                       if f.is_file() and f.name.lower().startswith(NAMES))
        # از چند مجوز انتخابی، MIT کافی است و متن بلند دیگری تکرار نمی‌شود.
        if " OR " in package["license"].replace("/", " OR ") and " AND " not in package["license"]:
            files = [f for f in files if "mit" in f.name.lower()] or files
        for file in files:
            text = file.read_text("utf-8", "replace").strip()
            texts.setdefault(text, []).append(title)
        if not files:
            bare.append((title, package["license"], package["repository"] or ""))

    rule = "=" * 78
    parts = ["Rust libraries inside MakaPlayer.exe\n", "Name, version, licence:\n"]
    parts += [f"  {p['name']} {p['version']}  {p['license']}" for p in packages]
    if bare:
        parts += ["", "Published without a licence file; the licence named here applies:\n"]
        parts += [f"  {title}  {licence}  {home}" for title, licence, home in bare]
    for text, titles in texts.items():
        parts += ["", rule, "Applies to: " + ", ".join(titles), rule, "", text]
    out.write_text("\n".join(parts) + "\n", "utf-8")
    print(f"{len(packages)} libraries, {len(texts)} licence texts, {out.stat().st_size} bytes")


if __name__ == "__main__":
    main()
