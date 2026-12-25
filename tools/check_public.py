"""Looks for private details in what Git would publish, before a push to the public repository.

    python tools/check_public.py            # the files Git would add now: tracked, changed and new
    python tools/check_public.py --history  # every file of every commit on every branch as well
    python tools/check_public.py --repo ../pickadee-web  # another repository, with this one's private lists

Fails on this computer's user name, home and workspace folders, home network addresses, keys and tokens,
the words listed in data/private-words.txt (one regular expression per line, # for comments; the file
is git-ignored, so private names never enter the repository), photos that hold a GPS position, and
the photos listed in data/private-photos.txt (paths, also git-ignored), under any name.
"""

import hashlib
import io
import os
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parents[1]
REPO = pathlib.Path(sys.argv[sys.argv.index("--repo") + 1]).resolve() if "--repo" in sys.argv else HERE
WORDS_FILE = HERE / "data" / "private-words.txt"
PHOTOS_FILE = HERE / "data" / "private-photos.txt"
IMAGES = (".jpg", ".jpeg", ".png", ".webp", ".tif", ".tiff", ".heic", ".hif")
SKIP = (".onnx", ".woff", ".woff2", ".ico", ".icns", ".gif", ".zip", ".exe", ".dll")

user = os.environ.get("USERNAME", "")
BUILT_IN = {
    "the Windows user name": rf"\b{re.escape(user)}\b" if len(user) > 3 else r"(?!)",
    "a workspace folder": r"[A-Za-z]:[\\/]+workspace[\\/]",
    # Placeholders such as C:\Users\me are fine in examples and tests.
    "a user folder": r"[A-Za-z]:[\\/]+Users[\\/]+(?!(?:you|me|u|x|someone|user|username|name|public|default)\b"
                     r"|<|\{|%|\$)\w+",
    "a home network address": r"\b(?:192\.168|10\.\d{1,3})\.\d{1,3}\.\d{1,3}\b",
    "a private key": r"-----BEGIN (?:RSA |EC |OPENSSH |PGP )?PRIVATE KEY",
    "a token": r"\b(?:ghp_|gho_|github_pat_|sk-ant-|sk-[A-Za-z0-9]{20}|AKIA[0-9A-Z]{16}|xox[bp]-)\w+",
    "an email address": r"\b[\w.+-]+@(?!users\.noreply\.github\.com|github\.com\b|example\.(?:com|org)|anthropic\.com)"
                        r"[\w-]+(?:\.[\w-]+)*\.(?!png\b|jpe?g\b|webp\b|svg\b|ico\b)[a-z]{2,}\b",
}


def words() -> dict[str, str]:
    found = dict(BUILT_IN)
    if WORDS_FILE.exists():
        for i, line in enumerate(WORDS_FILE.read_text(encoding="utf-8").splitlines(), 1):
            line = line.strip()
            if line and not line.startswith("#"):
                found[f"private word {i} of data/private-words.txt"] = line
    else:
        print("note: no data/private-words.txt, so only the built-in checks ran")
    return found


def private_photos() -> tuple[set[str], set[str]]:
    """The paths in data/private-photos.txt, and the hashes of those still on this computer."""
    if not PHOTOS_FILE.exists():
        print("note: no data/private-photos.txt, so private photos were not looked for")
        return set(), set()
    lines = PHOTOS_FILE.read_text(encoding="utf-8").splitlines()
    paths = {s.strip() for s in lines if s.strip() and not s.startswith("#")}
    return paths, {hashlib.sha256((HERE / p).read_bytes()).hexdigest() for p in paths if (HERE / p).is_file()}


PRIVATE_PATHS, PRIVATE_HASHES = private_photos()


def git(*args: str) -> bytes:
    return subprocess.run(["git", *args], cwd=REPO, capture_output=True, check=True).stdout


def blobs(shas: list[str]):
    """The content of each blob, in order, from a single git process."""
    out = subprocess.run(["git", "cat-file", "--batch"], cwd=REPO, input="\n".join(shas).encode() + b"\n",
                         capture_output=True, check=True).stdout
    at = 0
    for _ in shas:
        end = out.index(b"\n", at)
        size = int(out[at:end].split()[2])
        yield out[end + 1:end + 1 + size]
        at = end + 1 + size + 1


def has_gps(data: bytes) -> bool:
    from PIL import Image

    try:
        return bool(Image.open(io.BytesIO(data)).getexif().get_ifd(0x8825))
    except Exception:
        return False


def check(name: str, data: bytes, pats: dict[str, re.Pattern], where: str, bad: list[str]) -> None:
    low = name.lower()
    if low.endswith(IMAGES):
        if name in PRIVATE_PATHS or hashlib.sha256(data).hexdigest() in PRIVATE_HASHES:
            bad.append(f"{where}{name}: a photo marked private")
        if has_gps(data):
            bad.append(f"{where}{name}: a GPS position in the photo")
        return
    if low.endswith(SKIP):
        return
    text = data.decode("utf-8", errors="replace")
    for what, pat in pats.items():
        for path_or_text, label in ((name, " (in the path)"), (text, "")):
            m = pat.search(path_or_text)
            if m:
                line = path_or_text.count("\n", 0, m.start()) + 1
                shown = f' "{m.group(0)}"' if "-v" in sys.argv else ""
                bad.append(f"{where}{name}:{line}{label}: {what}{shown}")


def main() -> int:
    pats = {k: re.compile(v, re.I) for k, v in words().items()}
    # Email addresses in third-party licence texts and package metadata are theirs, not ours.
    exempt = {"LICENSE", "THIRD-PARTY-LICENCES.txt", "package-lock.json", "Cargo.lock"}
    bad: list[str] = []
    files = git("ls-files", "--cached", "--others", "--exclude-standard", "-z").decode().split("\0")
    for f in filter(None, files):
        p = REPO / f
        if p.is_file() and f not in exempt:
            check(f, p.read_bytes(), pats, "", bad)
    n_commits = 0
    if "--history" in sys.argv:
        # A file that stays the same is read once, and reported under the newest commit that has it.
        first: dict[tuple[str, str], str] = {}
        for line in git("log", "--all", "--format=%H %ae %ce").decode().splitlines():
            n_commits += 1
            sha, author, committer = line.split()
            for who in {author, committer}:
                # noreply@github.com commits what is made on github.com itself.
                if not (who.endswith("@users.noreply.github.com") or who == "noreply@github.com"):
                    bad.append(f"commit {sha[:9]}: email {who}")
            for entry in git("ls-tree", "-r", "-z", sha).decode().split("\0"):
                if not entry:
                    continue
                meta, f = entry.split("\t", 1)
                if f in exempt or meta.split()[1] != "blob":
                    continue
                first.setdefault((meta.split()[2], f), sha[:9])
        for ((_, f), sha), data in zip(first.items(), blobs([b for b, _ in first])):
            check(f, data, pats, f"commit {sha}: ", bad)
    for b in sorted(set(bad)):
        print(b)
    seen = f"{len([f for f in files if f])} files" + (f" and {n_commits} commits" if n_commits else "")
    print(f"{seen} read, {len(set(bad))} problems")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
