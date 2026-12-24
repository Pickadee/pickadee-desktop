# The species guide

The ID notes behind the life list's **How to tell it**. They are written by hand (by Claude, from field-guide knowledge checked against Wikipedia),
one JSON file per region, and merged into `crates/pickadee-engine/guide.json`, which the engine
compiles in.

## The files

- `seed.json`: the user's own examples (raptors and white egrets). It is the style guide for the
  others and wins over them: no slice writes its species.
- One slice per region, in owner order: `china` (CN, HK, TW), `europe` (FR, ES), `east-asia` (JP,
  KR, VN, TH, KH, MY, SG), `indian-ocean` (ID, LK, MV, SC), `africa-and-more` (TZ, CL, AE). A
  species belongs to the first slice that has it among a country's 100 most observed animals.
- `renamed`: common species that go by a newer name elsewhere (Thinornis dubius for Charadrius
  dubius), written in the taxa's spelling.

## The format

```json
{
  "slice": "europe",
  "species": [
    { "scientific": "Milvus migrans", "marks": ["…", "…"], "remember": "…" }
  ],
  "groups": [
    {
      "id": "raptors-europe", "title": "Kites, buzzards and eagles", "where": ["FR", "ES"],
      "members": [ { "scientific": "Milvus migrans", "line": "…" }, { "scientific": "Buteo buteo", "line": "…" } ],
      "tell": ["…"], "mistake": "…", "remember": "…"
    }
  ]
}
```

- `slice` is the file's name. `scientific` is "Genus species" as the species model's taxa spell it
  (`models/species/bioclip-2.json`), which is not always the current name: the Intermediate egret
  is `Egretta intermedia` there, the cattle egrets `Bubulcus ibis` (Western) and
  `Bubulcus coromandus` (Eastern).
- A species: `marks`, 1 to 3 field marks of at most 110 characters, the most telling first;
  `remember`, optional, at most 90 characters, only when a natural hook exists.
- A group: species people mix up in the same area. `id` is kebab case and unique across files;
  `title` at most 40 characters; `where` the country codes it applies in (empty for everywhere);
  `members`, 2 to 7, each with a `line` of at most 80 characters saying how that member differs,
  and an optional `name` of at most 40 characters, the name birders use there when the taxa's
  differs (`Egretta intermedia` is "Plumed Egret" in the taxa, "Intermediate egret" in East Asia;
  the app shows `name` in its place, so leave it out when the taxa's name is right);
  `tell`, 1 to 4 bullets of at most 160 characters, in the order to look; `mistake`, optional, at
  most 200 characters; `remember`, optional, at most 90.
- Style: plain field-guide English, present tense, no hedging, no exclamation marks. Birders'
  words for body parts, explained the first time in a file when not obvious ("the gape, the line
  of the mouth"). No numbers you aren't sure of. Say "in breeding plumage" or "in winter" when a
  mark depends on the season, and describe the regional form seen there.

## Rebuilding

With `toolchains\pickadee-tools-venv\Scripts\python.exe` (set `PYTHONIOENCODING=utf-8`):

- `python -I tools\guide_candidates.py [--wiki]` writes each slice's candidates to
  `toolchains\pickadee-tools-cache\guide\<slice>.md`: the species it writes, the ones it shares
  with earlier slices and the seed, their families, and the first 700 characters of each
  species' Wikipedia Description or Identification section as grounding. `--wiki` first fetches
  the articles not yet cached in `toolchains\pickadee-tools-cache\wiki\` (one at a time, at most two
  a second, and one every 7.5 s after Wikimedia's first 429; a cached article is never fetched
  again).
- `python -I tools\build_guide.py --check` validates every `tools\guide\*.json`: names in the taxa,
  lengths and counts, country codes, no species written twice, no group id used twice. A group
  member with no species note is a warning. A member's `name` is passed through to `guide.json`
  only when written. Without `--check` it also writes
  `crates\pickadee-engine\guide.json` (keys casefolded, sorted), and on any error it writes nothing.
