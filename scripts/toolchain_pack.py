#!/usr/bin/env python3
"""Pack the portable toolchain into two zip volumes for machine/VM migration.

stdlib only. Usage and layout: see docs/MIGRATION.md.
Volumes follow the repo-standard layout <root>/.toolchain/{rustup,cargo,mingw-tools}:
  toolchain-rustup.zip        .toolchain/rustup
  toolchain-cargo-mingw.zip   .toolchain/cargo + .toolchain/mingw-tools
Both stay under the 2 GiB per-file limit of GitHub Release assets.

Verification is threefold (see IMPLEMENTATION-NOTES 4.41):
  1. per-member CRC (testzip)
  2. entry count equals an independent os.walk count of the source tree
  3. sum of uncompressed sizes inside the zip equals the measured source bytes
"""

import argparse
import datetime
import os
import sys
import time
import zipfile

DEFAULT_ROOT = os.path.dirname(  # <repo>/scripts/toolchain_pack.py
    os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
VOLUMES = [
    ("toolchain-rustup.zip", ["rustup"]),
    ("toolchain-cargo-mingw.zip", ["cargo", "mingw-tools"]),
]
MIN_MTIME = 315532800  # 1980-01-01 UTC; ZIP timestamps cannot go below 1980


def volume_dirs(toolchain_dir, names):
    return [os.path.join(toolchain_dir, n) for n in names]


def count_source_files(bases):
    n = 0
    for base in bases:
        for _, _, filenames in os.walk(base):
            n += len(filenames)
    return n


def source_bytes(bases):
    total = 0
    for base in bases:
        for dirpath, _, filenames in os.walk(base):
            for fn in filenames:
                try:
                    total += os.stat(os.path.join(dirpath, fn)).st_size
                except OSError:
                    pass
    return total


def build_zip(dst, bases, root, label):
    total = count_source_files(bases)
    count = 0
    t0 = time.time()
    min_dt = (1980, 1, 1, 0, 0, 0)
    with zipfile.ZipFile(dst, "w", allowZip64=True) as z:
        for base in bases:
            for dirpath, _, filenames in os.walk(base):
                for fn in filenames:
                    p = os.path.join(dirpath, fn)
                    arc = os.path.relpath(p, root).replace("\\", "/")
                    try:
                        st = os.stat(p)
                        with open(p, "rb") as f:
                            data = f.read()
                        # Clamp IN THE ARCHIVE ONLY; never touch source mtimes.
                        if st.st_mtime < MIN_MTIME:
                            dt = min_dt
                        else:
                            dt = datetime.datetime.fromtimestamp(
                                st.st_mtime).timetuple()[:6]
                        zi = zipfile.ZipInfo(arc, date_time=dt)
                        zi.compress_type = zipfile.ZIP_DEFLATED
                        zi.external_attr = (st.st_mode & 0xFFFF) << 16
                        z.writestr(zi, data, zipfile.ZIP_DEFLATED, 6)
                    except Exception as e:
                        print("BUILD_ERR %s -> %r" % (p, e), flush=True)
                        return False
                    count += 1
                    if count % 2000 == 0:
                        print("PROGRESS %s %d/%d files %.0fMB" % (
                            label, count, total,
                            os.path.getsize(dst) / 1e6), flush=True)
    print("BUILT %s files=%d/%d size=%d secs=%.0f" % (
        label, count, total, os.path.getsize(dst), time.time() - t0), flush=True)
    if count != total:
        print("COUNT_MISMATCH %s zip=%d src=%d" % (label, count, total), flush=True)
        return False
    return True


def verify_zip(path, bases, label):
    src_count = count_source_files(bases)
    t0 = time.time()
    try:
        with zipfile.ZipFile(path) as z:
            names = [n for n in z.namelist() if not n.endswith("/")]
            bad = z.testzip()
            raw = sum(i.file_size for i in z.infolist())
    except Exception as e:
        print("VERIFY_FAIL %s -> %r" % (label, e), flush=True)
        return False
    src_raw = source_bytes(bases)
    ok = (bad is None) and (len(names) == src_count) and (raw == src_raw)
    print("VERIFY %s entries=%d/%d crc_bad=%s bytes=%d/%d secs=%.0f -> %s" % (
        label, len(names), src_count, bad, raw, src_raw, time.time() - t0,
        "OK" if ok else "FAIL"), flush=True)
    return ok


def dry_run(out_dir, toolchain_dir):
    print("DRY_RUN out=%s" % out_dir, flush=True)
    for name, members in VOLUMES:
        bases = volume_dirs(toolchain_dir, members)
        missing = [b for b in bases if not os.path.isdir(b)]
        if missing:
            print("MISSING %s -> %s" % (name, missing), flush=True)
            continue
        print("WOULD_PACK %s files=%d bytes=%d (%.2f GB)" % (
            name, count_source_files(bases), source_bytes(bases),
            source_bytes(bases) / 1e9), flush=True)
    print("DRY_RUN_DONE", flush=True)
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--root", default=DEFAULT_ROOT,
                    help="workspace root holding .toolchain (default: repo parent)")
    ap.add_argument("--out", default=None,
                    help="output dir (default: <root>/migration-package)")
    ap.add_argument("--toolchain-dir", default=None,
                    help="toolchain dir (default: <root>/.toolchain)")
    ap.add_argument("--dry-run", action="store_true",
                    help="count files/bytes per volume, write nothing")
    args = ap.parse_args()

    root = os.path.abspath(args.root)
    toolchain_dir = os.path.abspath(args.toolchain_dir or
                                    os.path.join(root, ".toolchain"))
    out_dir = os.path.abspath(args.out or os.path.join(root, "migration-package"))

    if args.dry_run:
        return dry_run(out_dir, toolchain_dir)

    os.makedirs(out_dir, exist_ok=True)
    for name, members in VOLUMES:
        bases = volume_dirs(toolchain_dir, members)
        missing = [b for b in bases if not os.path.isdir(b)]
        if missing:
            print("MISSING %s -> %s" % (name, missing), flush=True)
            return 1
        dst = os.path.join(out_dir, name)
        label = os.path.splitext(name)[0].replace("toolchain-", "")
        if os.path.exists(dst) and verify_zip(dst, bases, label):
            print("%s_REUSED" % label.upper(), flush=True)
            continue
        if not build_zip(dst, bases, root, label):
            print("ABORT_%s" % label.upper(), flush=True)
            return 2
        if not verify_zip(dst, bases, label):
            print("ABORT_%s_VERIFY" % label.upper(), flush=True)
            return 3
    print("ALL_DONE", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
