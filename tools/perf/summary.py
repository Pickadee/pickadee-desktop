"""The perf log in numbers: median and p95 by what, screen and source (fast-events spec §4).

    python tools/perf/summary.py [<data folder>] [--since 2026-11-26T10:00] [--until 2026-11-26T12:00]

Reads every `<data>/cache/logs/perf-*.jsonl`. Times are compared as text, so give `--since` and
`--until` in the computer's local time, as the log writes them. The data folder defaults to
this repo's data folder. Reads only.
"""

import glob
import json
import os
import statistics
import sys

DATA = os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))), "data")


def load(data, since=None, until=None):
    rows = []
    for path in sorted(glob.glob(os.path.join(data, "cache", "logs", "perf-*.jsonl"))):
        with open(path, encoding="utf-8") as f:
            for line in f:
                try:
                    m = json.loads(line)
                except ValueError:
                    continue
                if not isinstance(m, dict) or "what" not in m or "ms" not in m:
                    continue
                at = m.get("at") or ""
                if (since and at < since) or (until and at >= until):
                    continue
                rows.append(m)
    return rows


def pct(xs, p):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, round(p / 100 * (len(xs) - 1)))]


def table(rows):
    groups = {}
    for m in rows:
        key = (m["what"], m.get("screen") or "", m.get("source") or "")
        groups.setdefault(key, []).append(m["ms"])
    return [(*key, len(xs), statistics.median(xs), pct(xs, 95)) for key, xs in sorted(groups.items())]


def main(argv):
    data = argv[0] if argv and not argv[0].startswith("--") else DATA
    for k in ("--since", "--until"):
        if k in argv and argv.index(k) + 1 >= len(argv):
            print(f"{k} needs a value.\n\n{__doc__}", file=sys.stderr)
            sys.exit(2)
    opt = lambda k: argv[argv.index(k) + 1] if k in argv else None  # noqa: E731
    rows = table(load(data, opt("--since"), opt("--until")))
    print(f"{'what':8} {'screen':9} {'source':9} {'n':>6} {'median':>11} {'p95':>11}")
    for what, screen, source, n, med, p95 in rows:
        print(f"{what:8} {screen:9} {source:9} {n:>6} {med:>8.0f} ms {p95:>8.0f} ms")
    if not rows:
        print("no measures in that range")


if __name__ == "__main__":
    main(sys.argv[1:])
