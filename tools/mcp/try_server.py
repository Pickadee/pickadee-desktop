"""Drives `pickadee --mcp` as an MCP client does and measures each answer.

usage: python -I tools/mcp/try_server.py <pickadee.exe> <data folder> <library folder> <out folder>

Lists the events, pages through the newest event that has analysed photos, renders the eye and
the whole frame of its first analysed photo, saves both JPEGs in <out folder>, and prints each
call's time and answer size. Text tokens are estimated at 4 characters each, image tokens as
width x height / 750 (Anthropic's rule for images).
"""

import base64
import io
import json
import subprocess
import sys
import time

exe, data, library, out = sys.argv[1:5]
proc = subprocess.Popen([exe, "--mcp", "--data", data, "--library", library],
                        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8")
next_id = 0


def request(method, params):
    global next_id
    next_id += 1
    proc.stdin.write(json.dumps({"jsonrpc": "2.0", "id": next_id, "method": method, "params": params}) + "\n")
    proc.stdin.flush()
    started = time.perf_counter()
    line = proc.stdout.readline()
    return json.loads(line), (time.perf_counter() - started) * 1000, len(line)


def tool(name, args):
    reply, ms, size = request("tools/call", {"name": name, "arguments": args})
    result = reply["result"]
    if result.get("isError"):
        raise SystemExit(f"{name}: {result['content'][0]['text']}")
    return result, ms, size


def jpeg_size(data_b64):
    raw = base64.b64decode(data_b64)
    # The JPEG's SOF0/SOF2 marker holds height then width.
    i = 2
    while i < len(raw):
        marker, length = raw[i + 1], int.from_bytes(raw[i + 2:i + 4], "big")
        if marker in (0xC0, 0xC2):
            return raw, int.from_bytes(raw[i + 7:i + 9], "big"), int.from_bytes(raw[i + 5:i + 7], "big")
        i += 2 + length
    return raw, 0, 0


rows = []
_, ms, size = request("initialize", {"protocolVersion": "2025-06-18"})
rows.append(("initialize", ms, size, size // 4))
tools, ms, size = request("tools/list", {})
rows.append(("tools/list", ms, size, size // 4))

events, ms, size = tool("list_events", {})
listed = json.loads(events["content"][0]["text"])["events"]
rows.append((f"list_events ({len(listed)} events)", ms, size, size // 4))

# The newest event with an analysed photo; else (a catalog not yet analysed by this engine
# version) the newest with a photo whose eye the user marked.
photo, first = None, None
for event in listed:
    page, ms, size = tool("list_photos", {"event": event["id"], "limit": 500})
    body = json.loads(page["content"][0]["text"])
    if not body["photos"]:
        continue
    n = len(body["photos"])
    found = (next((p for p in body["photos"] if p["analysis"] == "done" and p["eye"]), None)
             or next((p for p in body["photos"] if p["eyeFrom"] == "mark"), None))
    if first is None or found:
        first = (event["name"], n, body["total"], ms, size)
    if found:
        photo = found
        break

name, n, total, ms, size = first
rows.append((f"list_photos (page of {n}, event of {total})", ms, size, size // 4))
rows.append(("  per photo", ms / n, size // n, size // n // 4))
if photo is None:
    raise SystemExit("no photo analysed or with an eye mark in any event")
for view in ("eye", "whole"):
    result, ms, size = tool("render_photo", {"photo": photo["id"], "view": view})
    raw, w, h = jpeg_size(result["content"][0]["data"])
    with open(f"{out}/{view}.jpg", "wb") as f:
        f.write(raw)
    rows.append((f"render_photo {view} ({w} x {h}, {len(raw) // 1024} KB)", ms, size, w * h // 750))

proc.stdin.close()
proc.wait(timeout=10)
print(f"photo {photo['id']}: suggestion {json.dumps(photo['suggestion'])[:200]}")
print(f"{'call':52} {'ms':>8} {'bytes':>9} {'tokens':>7}")
for name, ms, size, tokens in rows:
    print(f"{name:52} {ms:8.0f} {size:9} {tokens:7}")
