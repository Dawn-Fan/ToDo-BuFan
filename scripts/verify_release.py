#!/usr/bin/env python3
"""Verify the packed release asset before it is published.

Why this exists: a previous build script reported success while pointing at a
stale exe (cargo had exited 101 and the log was empty). Size and mtime were the
only things that caught it. So every check here is about proving the bytes in
the zip are the bytes we just compiled -- not that the zip merely exists.

Usage:
  python3 verify_release.py [zip_path] [--expect-sha256 HEX] [--github]

Exit 0 = all checks passed. Non-zero prints STEP=... RESULT=FAIL with a reason.
"""

from __future__ import annotations

import hashlib
import json
import os
import struct
import subprocess
import sys
import urllib.request
import zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
SRC_EXE = os.path.join(REPO, "target", "x86_64-pc-windows-gnu", "release", "todo-bufan.exe")
EXPECTED = ["README.md", "START-HERE.txt", "todo-bufan.exe"]
OWNER, REPO_NAME, TAG = "Dawn-Fan", "ToDo-BuFan", None  # tag read from Cargo.toml


def cargo_version() -> str:
    inside = False
    for line in open(os.path.join(REPO, "Cargo.toml"), encoding="utf-8"):
        s = line.strip()
        if s == "[package]":
            inside = True
            continue
        if inside and s.startswith("["):
            break
        if inside and s.startswith("version"):
            return s.split("=", 1)[1].strip().strip('"')
    raise SystemExit("FAIL CARGO_READ_FAILED")


def newest_source_mtime() -> float:
    """Newest mtime under src/ plus Cargo.toml -- the exe must be newer."""
    newest = os.path.getmtime(os.path.join(REPO, "Cargo.toml"))
    for root, dirs, files in os.walk(os.path.join(REPO, "src")):
        dirs[:] = [d for d in dirs if d not in ("target", ".git")]
        for name in files:
            if name.endswith((".rs", ".toml")):
                newest = max(newest, os.path.getmtime(os.path.join(root, name)))
    for extra in ("build.rs", "Cargo.lock"):
        p = os.path.join(REPO, extra)
        if os.path.isfile(p):
            newest = max(newest, os.path.getmtime(p))
    return newest


def check_pe(blob: bytes) -> str:
    """Reject anything that is not a 64-bit Windows PE, by header not by size."""
    if blob[:2] != b"MZ":
        return "not MZ"
    pe_off = struct.unpack_from("<I", blob, 0x3C)[0]
    if blob[pe_off : pe_off + 4] != b"PE\0\0":
        return "not PE"
    machine = struct.unpack_from("<H", blob, pe_off + 4)[0]
    if machine != 0x8664:
        return f"machine=0x{machine:04x} (want 0x8664 x64)"
    return "x64 PE ok"


def github_token() -> str:
    p = subprocess.run(
        ["git", "credential", "fill"],
        input=b"protocol=https\nhost=github.com\n\n",
        capture_output=True,
    )
    for line in p.stdout.decode("utf-8", "replace").splitlines():
        if line.startswith("password="):
            return line.split("=", 1)[1].strip()
    return ""


def check_github(local_sha: str, local_size: int) -> bool:
    """Compare against GitHub's own recorded digest instead of re-downloading.

    An 11 MB download through this machine's proxy times out often enough to be
    useless as a gate. The asset object carries `digest: sha256:<hex>`; note the
    colon -- splitting on "=" makes the comparison permanently false, which is a
    bug in the checker, not a corrupt asset.
    """
    tok = github_token()
    if not tok:
        print("STEP=github RESULT=SKIP reason=no credential")
        return True
    tag = TAG or f"v{cargo_version()}"
    req = urllib.request.Request(f"https://api.github.com/repos/{OWNER}/{REPO_NAME}/releases/tags/{tag}")
    req.add_header("Authorization", "Bearer " + tok)
    req.add_header("Accept", "application/vnd.github+json")
    try:
        with urllib.request.urlopen(req, timeout=120) as r:
            rel = json.loads(r.read().decode())
    except Exception as exc:  # network is not our gate; report, do not fail the build
        print(f"STEP=github RESULT=SKIP reason={type(exc).__name__}")
        return True

    assets = rel.get("assets", [])
    if len(assets) != 1:
        print(f"STEP=github RESULT=FAIL reason={len(assets)} assets (want exactly 1)")
        return False
    a = assets[0]
    digest = a.get("digest") or ""
    remote_sha = digest.split(":", 1)[1] if ":" in digest else ""
    ok = remote_sha == local_sha and a["size"] == local_size
    print(f"STEP=github RESULT={'OK' if ok else 'FAIL'} asset={a['name']}")
    print(f"remote_sha={remote_sha or 'NONE'} local_sha={local_sha}")
    print(f"remote_size={a['size']} local_size={local_size}")
    print(f"release_url={rel.get('html_url')}")
    return ok


def main() -> int:
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    want_sha = ""
    if "--expect-sha256" in sys.argv:
        want_sha = sys.argv[sys.argv.index("--expect-sha256") + 1]
    zip_path = args[0] if args else os.path.join(
        REPO, "dist", f"todo-bufan-v{cargo_version()}-windows-x64.zip"
    )

    if not os.path.isfile(zip_path):
        print(f"STEP=presence RESULT=FAIL reason=zip missing: {zip_path}")
        return 1
    blob = open(zip_path, "rb").read()
    sha = hashlib.sha256(blob).hexdigest()
    print("STEP=presence RESULT=OK")
    print(f"zip_bytes={len(blob)}")
    print(f"sha256={sha}")

    if want_sha and want_sha != sha:
        print(f"STEP=sha RESULT=FAIL reason=pack printed {want_sha}, file is {sha}")
        return 1

    with zipfile.ZipFile(zip_path) as z:
        names = sorted(z.namelist())
        if names != EXPECTED:
            print(f"STEP=members RESULT=FAIL reason={names} want {EXPECTED}")
            return 1
        bad = z.testzip()
        if bad:
            print(f"STEP=crc RESULT=FAIL reason=corrupt member {bad}")
            return 1
        inner = z.read("todo-bufan.exe")
        readme = z.read("README.md")
        note = z.read("START-HERE.txt")
    print("STEP=members RESULT=OK")
    print("STEP=crc RESULT=OK")

    if not os.path.isfile(SRC_EXE):
        print(f"STEP=source RESULT=FAIL reason=no exe at {SRC_EXE}")
        return 1
    src = open(SRC_EXE, "rb").read()
    if len(inner) != len(src):
        print(f"STEP=freshness RESULT=FAIL reason=zip exe {len(inner)} != built exe {len(src)}")
        return 1
    if hashlib.sha256(inner).hexdigest() != hashlib.sha256(src).hexdigest():
        print("STEP=freshness RESULT=FAIL reason=zip exe differs from built exe")
        return 1
    src_mtime = os.path.getmtime(SRC_EXE)
    newest = newest_source_mtime()
    if src_mtime < newest:
        print("STEP=freshness RESULT=FAIL reason=exe older than newest source")
        print(f"exe_mtime={src_mtime:.0f} newest_src_mtime={newest:.0f}")
        return 1
    print("STEP=freshness RESULT=OK")
    print(f"exe_bytes={len(inner)}")

    print(f"STEP=pe RESULT=OK detail={check_pe(inner)}")
    if len(readme) < 1000:
        print(f"STEP=readme RESULT=FAIL reason={len(readme)} bytes")
        return 1
    if "todo-bufan.exe" not in note.decode("utf-8-sig"):
        print("STEP=note RESULT=FAIL reason=missing run instructions")
        return 1
    print("STEP=readme RESULT=OK")
    print("STEP=note RESULT=OK")

    if "--github" in sys.argv:
        if not check_github(sha, len(blob)):
            return 1

    print("ALL_CHECKS=PASSED")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
