# photo.py <pid>: photographs that program's own window. "take a", "compare a b", "save a file.bmp" on stdin.
import ctypes as c, ctypes.wintypes as w, numpy as np, struct, sys
u, g = c.windll.user32, c.windll.gdi32; u.SetProcessDpiAwarenessContext(c.c_void_p(-4)); pid, found, kept = int(sys.argv[1]), [], {}
for f in (u.GetWindowDC, g.CreateCompatibleDC, g.CreateCompatibleBitmap, g.SelectObject): f.restype = c.c_void_p
@c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
def each(h, _):
    p = w.DWORD(); u.GetWindowThreadProcessId(h, c.byref(p)); r = w.RECT(); u.GetWindowRect(h, c.byref(r))
    if p.value == pid and u.IsWindowVisible(h) and r.right - r.left > 400: found.append(h)
    return True
u.EnumWindows(each, 0); h = found[0]
def take():
    r = w.RECT(); u.GetWindowRect(h, c.byref(r)); W, H = r.right - r.left, r.bottom - r.top
    d = c.c_void_p(u.GetWindowDC(h)); m = c.c_void_p(g.CreateCompatibleDC(d)); b = c.c_void_p(g.CreateCompatibleBitmap(d, W, H)); g.SelectObject(m, b); u.PrintWindow(h, m, 2)
    head = struct.pack('<IiiHHIIiiII', 40, W, -H, 1, 32, 0, 0, 0, 0, 0, 0); buf = c.create_string_buffer(W * H * 4); g.GetDIBits(m, b, 0, H, buf, c.create_string_buffer(head, 44), 0)
    g.DeleteObject(b); g.DeleteDC(m); u.ReleaseDC(h, d); return np.frombuffer(buf.raw, np.uint8).reshape(H, W, 4)[:, :, :3].copy()
for line in sys.stdin:
    a = line.split()
    if a[0] == 'take': kept[a[1]] = take(); print(kept[a[1]].shape[1], kept[a[1]].shape[0], int(kept[a[1]].std()), flush=True)
    elif a[0] == 'compare':
        d = np.abs(kept[a[1]].astype(int) - kept[a[2]].astype(int)).max(axis=2) > 12; ys, xs = np.nonzero(d)
        print(len(xs), *((xs.min(), ys.min(), xs.max(), ys.max()) if len(xs) else (0, 0, 0, 0)), flush=True)
    elif a[0] == 'save':
        p = kept[a[1]]; H, W = p.shape[:2]; q = np.dstack([p, np.full((H, W), 255, np.uint8)])[::-1].tobytes(); open(a[2], 'wb').write(b'BM' + struct.pack('<IHHI', 54 + len(q), 0, 0, 54) + struct.pack('<IiiHHIIiiII', 40, W, H, 1, 32, 0, len(q), 0, 0, 0, 0) + q); print('ok', flush=True)
