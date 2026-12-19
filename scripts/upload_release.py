#!/usr/bin/env python3
"""Replace the GitHub Release asset with the zip we just packed and verified.

Run this only after verify_release.py passed -- it deletes the previously
published asset before uploading the new one, so a bad build would leave the
release with no download at all.

Notes on two things that bit us:
  * DELETE returns 204 with an empty body. Parsing that as JSON throws, which
    looks like the delete failed when it succeeded.
  * Downloading an asset needs `Accept: application/octet-stream`; without it
    GitHub returns a ~1.5 KB JSON error document and a "verification" against it
    passes vacuously.

Usage: python3 upload_release.py <zip_path>
"""

from __future__ import annotations

import hashlib
import json
import os
import subprocess
import sys
import urllib.error
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
REPO_DIR = os.path.dirname(HERE)
NOTES = os.path.join(REPO_DIR, "docs", "RELEASE-NOTES.md")
OWNER, REPO_NAME = "Dawn-Fan", "ToDo-BuFan"
ASSET_NAME = None  # derived from the zip filename


def cargo_version() -> str:
    inside = False
    for line in open(os.path.join(REPO_DIR, "Cargo.toml"), encoding="utf-8"):
        s = line.strip()
        if s == "[package]":
            inside = True
            continue
        if inside and s.startswith("["):
            break
        if inside and s.startswith("version"):
            return s.split("=", 1)[1].strip().strip('"')
    raise SystemExit("FAIL CARGO_READ_FAILED")


def token() -> str:
    p = subprocess.run(
        ["git", "credential", "fill"],
        input=b"protocol=https\nhost=github.com\n\n",
        capture_output=True,
    )
    for line in p.stdout.decode("utf-8", "replace").splitlines():
        if line.startswith("password="):
            return line.split("=", 1)[1].strip()
    return ""


def main() -> int:
    if len(sys.argv) < 2:
        print("FAIL usage: upload_release.py <zip_path>")
        return 2
    zip_path = sys.argv[1]
    blob = open(zip_path, "rb").read()
    sha = hashlib.sha256(blob).hexdigest()
    version = cargo_version()
    tag = f"v{version}"
    asset_name = os.path.basename(zip_path)

    tok = token()
    if not tok:
        print("STEP=upload RESULT=FAIL reason=no github credential")
        return 1

    def api(url, payload=None, method="GET", ct="application/json", raw=None):
        data = raw if raw is not None else (json.dumps(payload).encode() if payload is not None else None)
        req = urllib.request.Request(url, data=data, method=method)
        req.add_header("Authorization", "Bearer " + tok)
        req.add_header("Accept", "application/vnd.github+json")
        if ct:
            req.add_header("Content-Type", ct)
        try:
            with urllib.request.urlopen(req, timeout=300) as r:
                body = r.read()
                if not body.strip():  # 204 No Content
                    return r.status, {}
                return r.status, json.loads(body.decode())
        except urllib.error.HTTPError as e:
            return e.code, e.read().decode("utf-8", "replace")[:300]

    st, rel = api(f"https://api.github.com/repos/{OWNER}/{REPO_NAME}/releases/tags/{tag}")
    if st == 404:
        st, rel = api(
            f"https://api.github.com/repos/{OWNER}/{REPO_NAME}/releases",
            {"tag_name": tag, "name": f"Todo不烦 {tag}", "body": "", "draft": False, "prerelease": False},
            method="POST",
        )
        if st not in (200, 201):
            print(f"STEP=upload RESULT=FAIL reason=create_release {st} {rel}")
            return 1
    elif st != 200:
        print(f"STEP=upload RESULT=FAIL reason=read_release {st} {rel}")
        return 1

    for a in rel.get("assets", []):
        s2, _ = api(a["url"], method="DELETE")
        print(f"delete_old {a['name']} -> {s2}")
        if s2 not in (200, 204):
            print("STEP=upload RESULT=FAIL reason=old_asset_not_removed")
            return 1

    upload = rel["upload_url"].split("{")[0]
    s3, asst = api(
        f"{upload}?name={asset_name}&label=Windows%20x64",
        method="POST",
        ct="application/octet-stream",
        raw=blob,
    )
    if s3 not in (200, 201) or not isinstance(asst, dict):
        print(f"STEP=upload RESULT=FAIL reason=upload {s3} {asst}")
        return 1
    if asst.get("size") != len(blob):
        print(f"STEP=upload RESULT=FAIL reason=size_mismatch remote={asst.get('size')} local={len(blob)}")
        return 1

    body = open(NOTES, encoding="utf-8").read()
    body = body.replace("{version}", version).replace("{sha256}", sha).replace(
        "{size_mb}", f"{len(blob) / 1024 / 1024:.1f}"
    )
    s4, _ = api(
        f"https://api.github.com/repos/{OWNER}/{REPO_NAME}/releases/{rel['id']}",
        {"name": f"Todo不烦 {tag}", "body": body},
        method="PATCH",
    )
    if s4 not in (200, 201):
        print(f"STEP=upload RESULT=FAIL reason=patch_body {s4}")
        return 1

    print("STEP=upload RESULT=OK")
    print(f"release_url={rel['html_url']}")
    print(f"asset_url={asst.get('browser_download_url')}")
    print(f"uploaded_bytes={asst.get('size')}")
    print(f"sha256={sha}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
