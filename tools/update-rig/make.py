r"""Local check of in-app updates, without GitHub.

Copies the newest signed installer from released\ into data\dev\update-rig\ and writes a
latest.json there that announces it, at http://127.0.0.1:8771/. Pickadee only takes a newer version,
and the signature names its own, so lower the dev run's version for the check (tauri.conf.json,
put it back after), and use a developer run: a release build refuses http endpoints. Then:

    python -m http.server 8771 --bind 127.0.0.1 --directory data\\dev\\update-rig
    $env:PICKADEE_DATA = "<a copy of a catalog's folder>"
    $env:PICKADEE_UPDATE_URL = "http://127.0.0.1:8771/latest.json"; npm run tauri dev

Pickadee looks 30 s after it starts, downloads, checks the signature and shows "Restart to update".
`--bad` changes the served installer after signing: Pickadee must refuse it ("Couldn't look").
"""
import json, pathlib, shutil, sys

repo = pathlib.Path(__file__).resolve().parents[2]
released = repo / "released"
rig = repo / "data" / "dev" / "update-rig"
rig.mkdir(parents=True, exist_ok=True)

sigs = sorted(released.glob("Pickadee_*_x64-setup.exe.sig"), key=lambda p: p.stat().st_mtime)
if not sigs:
    sys.exit("No signed installer in released\\: run scripts\\release.ps1 first.")
sig = sigs[-1]
exe = sig.with_suffix("")
shutil.copy2(exe, rig / "pickadee-setup.exe")
signature = sig.read_text(encoding="utf-8").strip()
if "--bad" in sys.argv:
    # The right signature over changed bytes: what a tampered download looks like to Pickadee.
    with open(rig / "pickadee-setup.exe", "ab") as f:
        f.write(b"tampered")
# The signature names the version it was made for, and Pickadee refuses any other: announce that one.
import base64, re
version = re.search(r"version:(\S+)", base64.b64decode(signature).decode()).group(1)
latest = {
    "version": version,
    "notes": "Update rig: " + exe.name,
    "pub_date": "2026-11-29T00:00:00Z",
    "platforms": {"windows-x86_64": {"signature": signature, "url": "http://127.0.0.1:8771/pickadee-setup.exe"}},
}
(rig / "latest.json").write_text(json.dumps(latest, indent=2), encoding="utf-8")
print(f"{rig}\\latest.json announces {version} = {exe.name}" + (" (bad signature)" if "--bad" in sys.argv else ""))
