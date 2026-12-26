"""The two lists of the help page `start/cameras`, from the table of public samples:

    python tools/rawpixls/cameras_page.py

First the cameras whose raw reads in full, then those that show the camera's own JPEG at 1:1. Only the formats
Pickadee takes, and only camera makers: a phone or a drone is one line of the page, not a list."""
import collections
import pathlib
import re
import sys

RAW = pathlib.Path(__file__).resolve().parents[2] / "crates/pickadee-raw"
FORMATS = re.findall(r'"(\w+)"', re.search(r"RAW_EXTENSIONS.*?;", (RAW / "src/lib.rs").read_text(encoding="utf-8"), re.S)[0])
MAKERS = ["Canon", "Fujifilm", "Leica", "Nikon", "Olympus", "OM System", "Panasonic", "Pentax", "Ricoh", "Samsung", "Sony"]
ROMAN = {"2": "II", "3": "III", "4": "IV", "5": "V", "6": "VI", "7": "VII"}


def sold_as(maker, model):
    """The name on the box: ILCE-7RM5 is the A7R V, Z 6_2 the Z 6II, _ist D the *ist D."""
    model = re.sub(rf"^{maker} ", "", model, flags=re.I)
    if maker == "Sony":
        model = re.sub(r"^(ILCE|ILCA)-(?=\d)", "A", re.sub(r"^(DSC|ILME|DSLR|SLT)-", "", model))
        return re.sub(r"(?<=\w)M([2-7])(A?)$", lambda m: f" {ROMAN[m[1]]}{m[2]}", model)
    if maker == "Nikon":
        model = re.sub(r"_([23])$", lambda m: ROMAN[m[1]], re.sub(r"^Z(?=\d)", "Z ", model))
    model = re.sub(r"^COOLPIX", "Coolpix", re.sub(r"^EOS REBEL", "EOS Rebel", model))
    model = model.replace("_ist", "\\*ist").replace("STYLUS1_1s", "Stylus 1s").replace("Stylus1", "Stylus 1")
    return re.sub(r"(?<=\d)Mark(?=I)", " Mark ", model)


def order(name):
    return [int(p) if p.isdigit() else p.lower() for p in re.split(r"(\d+)", name)]


full, jpeg = collections.defaultdict(set), collections.defaultdict(set)
for line in (RAW / "tests/cameras.tsv").read_text(encoding="utf-8").splitlines()[1:]:
    name, _, _, _, _, small, big, sensor = line.split("\t")
    maker, camera = name.split(" - ")[:2]
    maker = {"OLYMPUS": "Olympus"}.get(maker, maker)
    # Left out: a Samsung phone, and a raw that a hacked compact (CHDK) writes.
    phone = maker == "Samsung" and re.match(r"SM-|G\d{3}|Galaxy", camera)
    if name.rsplit(".", 1)[1].upper() not in FORMATS or maker not in MAKERS or phone or "CHDK" in name:
        continue
    if "FAILED" not in small + big:
        (jpeg if "FAILED" in sensor else full)[maker].add(sold_as(maker, camera))

sys.stdout.reconfigure(encoding="utf-8", newline="\n")
left = {maker: jpeg[maker] - full[maker] for maker in MAKERS}
for maker in MAKERS:
    print(f"### {maker}\n\n{', '.join(sorted(full[maker], key=order))}\n")
print("| Maker | Cameras |\n| --- | --- |")
for maker in MAKERS:
    if left[maker]:
        print(f"| {maker} | {', '.join(sorted(left[maker], key=order))} |")
