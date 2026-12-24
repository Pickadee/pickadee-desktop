"""Capture a visible top-level window by exact title with PrintWindow (works when the window is covered).
When several windows share the title (Tauri adds hidden helpers), the largest visible one wins.

Usage: python scripts/shoot_window.py "<window title>" <out.png>
"""
import ctypes
import sys
from ctypes import wintypes

from PIL import Image

title, out = sys.argv[1], sys.argv[2]
user32, gdi32 = ctypes.windll.user32, ctypes.windll.gdi32
user32.SetProcessDPIAware()

found = []


@ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
def each(hwnd, _):
    n = user32.GetWindowTextLengthW(hwnd)
    buf = ctypes.create_unicode_buffer(n + 1)
    user32.GetWindowTextW(hwnd, buf, n + 1)
    if buf.value == title and user32.IsWindowVisible(hwnd):
        r = wintypes.RECT()
        user32.GetWindowRect(hwnd, ctypes.byref(r))
        found.append(((r.right - r.left) * (r.bottom - r.top), hwnd, r))
    return True


user32.EnumWindows(each, 0)
if not found:
    sys.exit(f"no visible window titled {title!r}")
_, hwnd, rect = max(found)
w, h = rect.right - rect.left, rect.bottom - rect.top

hdc_win = user32.GetWindowDC(hwnd)
hdc = gdi32.CreateCompatibleDC(hdc_win)
bmp = gdi32.CreateCompatibleBitmap(hdc_win, w, h)
gdi32.SelectObject(hdc, bmp)
PW_RENDERFULLCONTENT = 2
ok = user32.PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT)


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [("biSize", wintypes.DWORD), ("biWidth", wintypes.LONG), ("biHeight", wintypes.LONG),
                ("biPlanes", wintypes.WORD), ("biBitCount", wintypes.WORD), ("biCompression", wintypes.DWORD),
                ("biSizeImage", wintypes.DWORD), ("biXPelsPerMeter", wintypes.LONG), ("biYPelsPerMeter", wintypes.LONG),
                ("biClrUsed", wintypes.DWORD), ("biClrImportant", wintypes.DWORD)]


bi = BITMAPINFOHEADER(ctypes.sizeof(BITMAPINFOHEADER), w, -h, 1, 32, 0, 0, 0, 0, 0, 0)
buf = ctypes.create_string_buffer(w * h * 4)
gdi32.GetDIBits(hdc, bmp, 0, h, buf, ctypes.byref(bi), 0)
Image.frombuffer("RGB", (w, h), buf, "raw", "BGRX", 0, 1).save(out)
gdi32.DeleteObject(bmp)
gdi32.DeleteDC(hdc)
user32.ReleaseDC(hwnd, hdc_win)
print(f"{out}: {w}x{h} PrintWindow={'ok' if ok else 'failed'}")
