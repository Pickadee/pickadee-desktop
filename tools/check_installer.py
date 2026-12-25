"""Looks for this computer's details inside the built programs, before a release is published.

    python tools/check_installer.py

Reads target/release/pickadee.exe and its pages in ui/dist. Fails on this computer's user name, the repo's folder, any `workspace` or user folder,
and home network addresses. The page files are read from dist because the exe holds them compressed.
"""

import os
import pathlib
import re
import sys

REPO = pathlib.Path(__file__).resolve().parents[1]
user = os.environ.get("USERNAME", "")
WORDS = {
    "the Windows user name": re.escape(user) if len(user) > 3 else r"(?!)",
    "the repo's folder": re.escape(str(REPO)).replace(r"\\", r"[\\/]+"),
    "a workspace folder": r"[A-Za-z]:[\\/]+workspace[\\/]",
    "a user folder": r"[A-Za-z]:[\\/]+Users[\\/]+(?!you\b|Public\b)\w+[\\/]",
    "a home network address": r"\b192\.168\.\d{1,3}\.\d{1,3}\b",
}


def both(pattern):
    """The pattern in plain bytes; UTF-16 text is searched after its zero bytes are dropped."""
    return re.compile(pattern.encode(), re.I)


exe = REPO / "target" / "release" / "pickadee.exe"
if not exe.exists():
    sys.exit("no program in target/release: build it first")
files = [exe] + [p for p in (REPO / "ui" / "dist").rglob("*") if p.is_file()]
bad = 0
for f in files:
    raw = f.read_bytes()
    texts = [raw, raw.replace(b"\0", b"")] if f.suffix == ".exe" else [raw]
    for what, pattern in WORDS.items():
        hits = [m for t in texts for m in both(pattern).finditer(t)]
        if hits:
            bad += 1
            m = hits[0]
            print(f"{f.relative_to(REPO)}: {what}, {len(hits)} times, e.g. {m.string[m.start():m.end() + 60]!r}")
print(f"{len(files)} files read, {'nothing private' if not bad else str(bad) + ' finds'}")
sys.exit(1 if bad else 0)
