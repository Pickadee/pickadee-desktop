"""Bumps the version everywhere it is written, lock files included.

    python tools\\bump_version.py 0.29.0 0.29.1
"""
import re
import sys
from pathlib import Path

old, new = sys.argv[1:]
repo = Path(__file__).resolve().parent.parent


def sub(rel, pattern, repl, count):
    path = repo / rel
    text = path.read_text(encoding="utf-8")
    out, n = re.subn(pattern, repl, text, count=count, flags=re.M)
    if n != count:
        sys.exit(f"{rel}: expected {count} change(s), made {n}")
    path.write_bytes(out.encode("utf-8"))
    print(f"{rel}: {n}")


v = re.escape(old)
for rel in ["src-tauri/tauri.conf.json", "package.json"]:
    sub(rel, rf'^(\s*"version"\s*:\s*"){v}"', rf'\g<1>{new}"', 1)
sub("src-tauri/Cargo.toml", rf'^(version\s*=\s*"){v}"', rf'\g<1>{new}"', 1)
# package-lock.json: the top version and the root package's.
sub("package-lock.json", rf'^(\s*"version"\s*:\s*"){v}"', rf'\g<1>{new}"', 2)
# Cargo.lock: the program's crate.
for crate in ["pickadee-app"]:
    path = repo / "Cargo.lock"
    text = path.read_text(encoding="utf-8")
    pat = rf'(name = "{crate}"\nversion = "){v}"'
    out, n = re.subn(pat, rf'\g<1>{new}"', text)
    print(f"Cargo.lock {crate}: {n}")
    path.write_bytes(out.encode("utf-8"))
