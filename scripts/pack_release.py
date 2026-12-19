#!/usr/bin/env python3
"""Pack the release asset: exe + README + START-HERE.txt -> zip, print sha256.

Paths are derived from this file's location, never hard-coded. The old
.verify/*.py scripts pinned an absolute workspace root, which is a managed
per-session directory -- they silently break the moment the repo is cloned
anywhere else.

The note file is named START-HERE.txt in ASCII on purpose: zip entries with
Chinese names carry the UTF-8 flag, but some unpackers mangle them into
garbage, which just produces a file the user cannot open. The contents stay
Chinese.

Never deletes: zipfile mode "w" truncates, so re-running overwrites in place.
"""

from __future__ import annotations

import hashlib
import os
import sys
import zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
EXE = os.path.join(REPO, "target", "x86_64-pc-windows-gnu", "release", "todo-bufan.exe")
README = os.path.join(REPO, "README.md")
TEMPLATE_FILE = os.path.join(REPO, "docs", "START-HERE.txt")


def version_from_cargo() -> str:
    """Read the version out of Cargo.toml instead of hard-coding it here.

    A hard-coded "v0.1.0" in the packing script is the kind of thing that stays
    true for six releases and then ships a wrong banner.
    """
    path = os.path.join(REPO, "Cargo.toml")
    inside = False
    for line in open(path, encoding="utf-8"):
        s = line.strip()
        if s == "[package]":
            inside = True
            continue
        if inside and s.startswith("["):
            break
        if inside and s.startswith("version"):
            return s.split("=", 1)[1].strip().strip('"').split("#", 1)[0].strip()
    raise SystemExit("CARGO_READ_FAILED: no version in [package] of Cargo.toml")


def main() -> int:
    out_dir = sys.argv[1] if len(sys.argv) > 1 else os.path.join(REPO, "dist")
    os.makedirs(out_dir, exist_ok=True)

    for p, why in ((EXE, "release exe (run the build first)"), (README, "README"), (TEMPLATE_FILE, "note template")):
        if not os.path.isfile(p):
            print(f"FAIL missing: {why} -> {p}")
            return 2

    version = version_from_cargo()
    # "v" prefix: the published asset and the git tag are both v0.1.0. Dropping it
    # here uploads a second, differently named asset next to the real one.
    out_zip = os.path.join(out_dir, f"todo-bufan-v{version}-windows-x64.zip")
    note_path = os.path.join(out_dir, "START-HERE.txt")
    template = open(TEMPLATE_FILE, encoding="utf-8").read()
    if "{version}" not in template:
        print("FAIL template_error: docs/START-HERE.txt has no {version} placeholder")
        return 2
    with open(note_path, "w", encoding="utf-8-sig") as f:
        f.write(template.replace("{version}", version))

    with zipfile.ZipFile(out_zip, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        z.write(EXE, "todo-bufan.exe")
        z.write(README, "README.md")
        z.write(note_path, "START-HERE.txt")

    blob = open(out_zip, "rb").read()
    exe_size = os.path.getsize(EXE)

    # ASCII-only status block: the automation channel treats non-UTF8 stdout as
    # binary and redacts it, which turns a passing build into an unreadable one.
    print("STEP=pack RESULT=OK")
    print(f"zip_path={out_zip}")
    print(f"zip_bytes={len(blob)}")
    print(f"exe_bytes={exe_size}")
    print(f"sha256={hashlib.sha256(blob).hexdigest()}")
    print(f"version={version}")
    with zipfile.ZipFile(out_zip) as z:
        print(f"members={','.join(z.namelist())}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
