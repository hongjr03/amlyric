"""Explicit desktop regression for the Rust bubble renderer. Sends no playback controls.
Runs the ignored synthetic fixture, uses real mouse input, restores cursor/focus/config.
"""

import ctypes as C
from ctypes import wintypes as W
import json, os, subprocess, sys, tempfile, time, threading, queue
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests/desktop"))
import win32 as drag

u = drag.u
g = C.WinDLL("gdi32")
u.GetWindowRgn.argtypes = [W.HWND, W.HRGN]
g.CreateRectRgn.argtypes = [C.c_int] * 4
g.CreateRectRgn.restype = W.HRGN
g.GetRegionData.argtypes = [W.HRGN, W.DWORD, C.c_void_p]
g.GetRegionData.restype = W.DWORD
g.DeleteObject.argtypes = [W.HGDIOBJ]
u.PostMessageW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]
u.GetDC.argtypes = [W.HWND]
u.GetDC.restype = W.HDC
u.ReleaseDC.argtypes = [W.HWND, W.HDC]
g.GetPixel.argtypes = [W.HDC, C.c_int, C.c_int]
g.GetPixel.restype = W.DWORD


def find_window():
    found = []
    callback = C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)

    @callback
    def collect(hwnd, _):
        text = C.create_unicode_buffer(256)
        u.GetWindowTextW(hwnd, text, len(text))
        if text.value == "amlyric synthetic preview" and u.IsWindowVisible(hwnd):
            found.append(hwnd)
        return True

    u.EnumWindows(collect, 0)
    return found[0] if found else None


def rectangles(hwnd):
    region = g.CreateRectRgn(0, 0, 0, 0)
    try:
        assert u.GetWindowRgn(hwnd, region) > 0
        count = g.GetRegionData(region, 0, None)
        assert count
        data = C.create_string_buffer(count)
        assert g.GetRegionData(region, count, data)
        header = (W.DWORD * 4).from_buffer(data)
        return [
            W.RECT.from_buffer_copy(data[32 + i * 16 : 48 + i * 16])
            for i in range(header[2])
        ]
    finally:
        g.DeleteObject(region)


def extent(hwnd):
    rs = rectangles(hwnd)
    return [
        min(r.left for r in rs),
        min(r.top for r in rs),
        max(r.right for r in rs),
        max(r.bottom for r in rs),
    ]


def components(hwnd):
    result = []
    for r in rectangles(hwnd):
        box = [r.left, r.top, r.right, r.bottom]
        changed = True
        while changed:
            changed = False
            for i, c in enumerate(result):
                if (
                    box[0] <= c[2]
                    and c[0] <= box[2]
                    and box[1] <= c[3]
                    and c[1] <= box[3]
                ):
                    box = [
                        min(box[0], c[0]),
                        min(box[1], c[1]),
                        max(box[2], c[2]),
                        max(box[3], c[3]),
                    ]
                    result.pop(i)
                    changed = True
                    break
        result.append(box)
    return result


def root_at(x, y):
    return u.GetAncestor(u.WindowFromPoint(W.POINT(round(x), round(y))), 2)


def launch(scene, anchor):
    meta = Path(tempfile.gettempdir()) / f"amlyric-bubbles-{scene}.json"
    meta.unlink(missing_ok=True)
    ready = meta.with_suffix(".ready")
    ready.unlink(missing_ok=True)
    env = os.environ.copy()
    env.update(
        AMLYRIC_UI_SCENE=scene, AMLYRIC_UI_ANCHOR=anchor, AMLYRIC_UI_HOLD_MS="18000"
    )
    log = open(
        Path(tempfile.gettempdir()) / f"amlyric-bubble-{anchor}-{scene}.log", "w"
    )
    proc = subprocess.Popen(
        [
            "cargo",
            "test",
            "--locked",
            "--bin",
            "amlyric",
            "visual_fixture",
            "--",
            "--ignored",
            "--nocapture",
        ],
        cwd=ROOT,
        env=env,
        stdout=log,
        stderr=log,
    )
    deadline = time.monotonic() + 30
    try:
        while time.monotonic() < deadline:
            hwnd = find_window()
            if hwnd and ready.exists():
                return proc, log, hwnd, json.loads(meta.read_text())
            if proc.poll() is not None:
                raise RuntimeError("fixture exited before metadata")
            time.sleep(0.05)
        raise TimeoutError("fixture startup")
    except Exception:
        hwnd = find_window()
        if hwnd:
            u.PostMessageW(hwnd, 0x10, 0, 0)
        proc.wait(timeout=30)
        log.close()
        raise


def check_real_gap_click(hwnd, gap):
    host = subprocess.Popen(
        [
            sys.executable,
            str(ROOT / "tests/desktop/bubble_region.py"),
            "--host",
            str(round(gap[0])),
            str(round(gap[1])),
        ],
        stdout=subprocess.PIPE,
        text=True,
    )
    events = queue.Queue()
    threading.Thread(
        target=lambda: [events.put(json.loads(line)) for line in host.stdout],
        daemon=True,
    ).start()
    try:
        ready = events.get(timeout=5)
        assert u.SetWindowPos(hwnd, W.HWND(-1), 0, 0, 0, 0, 0x1 | 0x2 | 0x10)
        time.sleep(0.15)
        assert root_at(*gap) == ready["ready"], "gap should reach the other process"
        dc = u.GetDC(None)
        try:
            pixel = g.GetPixel(dc, round(gap[0]), round(gap[1]))
        finally:
            u.ReleaseDC(None, dc)
        assert pixel == 0xE0CFBB, f"gap pixel {pixel} is not the backdrop color"
        drag.move_to(round(gap[0]), round(gap[1]))
        time.sleep(0.08)
        drag.button(2)
        time.sleep(0.04)
        drag.button(4)
        event = events.get(timeout=3)
        assert event.get("click") == "backdrop"
        return {
            "different_process_backdrop": True,
            "real_gap_click_reached_backdrop": True,
            "gap_pixel_matches_backdrop": True,
        }
    finally:
        host.terminate()
        host.wait(timeout=5)


def main():
    cursor = W.POINT()
    assert u.GetCursorPos(C.byref(cursor))
    foreground = u.GetForegroundWindow()
    cfg = Path(os.environ["LOCALAPPDATA"]) / "amlyric/config.json"
    original = cfg.read_bytes() if cfg.exists() else None
    reports = []
    try:
        for scene, anchor in [
            ("translation", "bl"),
            ("translation", "tl"),
            ("duet", "tl"),
            ("translation", "br"),
            ("translation", "tr"),
            ("duet", "tr"),
        ]:
            proc = log = hwnd = None
            foreground_before_case = u.GetForegroundWindow()
            try:
                proc, log, hwnd, meta = launch(scene, anchor)
                assert u.GetForegroundWindow() == foreground_before_case, (
                    "foreground changed while launching fixture",
                    scene,
                    anchor,
                    foreground_before_case,
                    u.GetForegroundWindow(),
                    hwnd,
                )
                wr = drag.rect(hwnd)
                scale = meta["scale"]
                cover = meta["cover"]
                lead = next(s["rect"] for s in meta["surfaces"] if s["role"] == "Lead")
                origin = [wr.left, wr.top]

                def point(rect, fx=0.5, fy=0.5):
                    return [
                        origin[0] + (rect[0] + rect[2] * fx) * scale,
                        origin[1] + (rect[1] + rect[3] * fy) * scale,
                    ]

                cover_hit = root_at(*point(cover)) == hwnd
                lead_hit = root_at(*point(lead)) == hwnd
                gap_x = (
                    (cover[0] + cover[2] + lead[0]) / 2
                    if anchor.endswith("l")
                    else (lead[0] + lead[2] + cover[0]) / 2
                )
                gap = [
                    origin[0] + gap_x * scale,
                    origin[1] + (cover[1] + cover[3] / 2) * scale,
                ]
                gap_hit = root_at(*gap) != hwnd
                corner = [origin[0] + cover[0] * scale, origin[1] + cover[1] * scale]
                corner_hit = root_at(*corner) != hwnd
                assert cover_hit and lead_hit and gap_hit and corner_hit, (
                    scene,
                    anchor,
                    cover_hit,
                    lead_hit,
                    gap_hit,
                    corner_hit,
                )
                assert abs(cover[2] - 64) < 0.1 and abs(cover[3] - 64) < 0.1
                bottom = anchor.startswith("b")
                baseline = cover[1] + (cover[3] if bottom else 0)
                original_edge = lead[1] + (lead[3] if bottom else 0)
                assert abs(baseline - original_edge) < 0.1
                for surface in meta["surfaces"]:
                    if surface["role"] == "Translation":
                        tr = surface["rect"]
                        assert (
                            (tr[1] > baseline) if bottom else (tr[1] + tr[3] < baseline)
                        )
                assert lead[3] >= 64
                focus_before = u.GetForegroundWindow()
                moves = []
                for name, rect in [("cover", cover), ("lyric", lead)]:
                    x, y = point(rect)
                    before = extent(hwnd)
                    drag.move_to(round(x), round(y))
                    time.sleep(0.15)
                    actual = W.POINT()
                    u.GetCursorPos(C.byref(actual))
                    expected = [round(x), round(y)]
                    assert (
                        max(abs(a - b) for a, b in zip([actual.x, actual.y], expected))
                        <= 1
                    ), (
                        "mouse was moved during the check",
                        [actual.x, actual.y],
                        expected,
                    )
                    assert (
                        root_at(actual.x, actual.y) == hwnd
                    ), "test pointer missed the bubble"
                    drag.button(2)
                    time.sleep(0.15)
                    # Trigger egui's drag threshold, then measure an independent physical delta.
                    drag.move_to(round(x + 10), round(y - 4))
                    time.sleep(0.5)
                    start = extent(hwnd)
                    for step in range(1, 11):
                        drag.move_to(round(x + 10 + step * 4), round(y - 4 - step * 2))
                        time.sleep(0.025)
                    # Wait for the native region to reflect the final pointer sample;
                    # GPU presentation can lag a fixed 100ms delay on this desktop.
                    deadline = time.monotonic() + 3
                    while True:
                        end = extent(hwnd)
                        delta = [end[0] - start[0], end[1] - start[1]]
                        if abs(delta[0] - 40) <= 3 and abs(delta[1] + 20) <= 3:
                            break
                        if time.monotonic() >= deadline:
                            break
                        time.sleep(0.03)
                    actual = W.POINT()
                    u.GetCursorPos(C.byref(actual))
                    expected = [round(x + 50), round(y - 24)]
                    assert (
                        max(abs(a - b) for a, b in zip([actual.x, actual.y], expected))
                        <= 1
                    ), (
                        "mouse was moved during the check",
                        [actual.x, actual.y],
                        expected,
                    )
                    drag.button(4)
                    time.sleep(0.35)
                    assert abs(delta[0] - 40) <= 3 and abs(delta[1] + 20) <= 3, (
                        name,
                        delta,
                    )
                    assert u.GetForegroundWindow() == focus_before
                    # Track the final geometry, including screen-edge clamping on release.
                    after_release = extent(hwnd)
                    dx, dy = after_release[0] - before[0], after_release[1] - before[1]
                    cover[0] += dx / scale
                    cover[1] += dy / scale
                    lead[0] += dx / scale
                    lead[1] += dy / scale
                    moves.append(
                        {"area": name, "delta": delta, "focus_unchanged": True}
                    )
                gap_x = (
                    (cover[0] + cover[2] + lead[0]) / 2
                    if anchor.endswith("l")
                    else (lead[0] + lead[2] + cover[0]) / 2
                )
                gap = [
                    origin[0] + gap_x * scale,
                    origin[1] + (cover[1] + cover[3] / 2) * scale,
                ]
                real_gap = check_real_gap_click(hwnd, gap)
                switch_check = None
                if scene == "translation" and anchor == "bl":
                    x, y = point(cover)
                    target_x = wr.right - 160
                    drag.move_to(round(x), round(y))
                    time.sleep(0.08)
                    drag.button(2)
                    time.sleep(0.08)
                    drag.move_to(round(x + 10), round(y))
                    time.sleep(0.15)
                    for step in range(1, 31):
                        drag.move_to(round(x + (target_x - x) * step / 30), round(y))
                        time.sleep(0.025)
                    drag.button(4)
                    time.sleep(0.7)
                    parts = components(hwnd)
                    square = next(
                        p for p in parts if abs((p[2] - p[0]) - (p[3] - p[1])) <= 2
                    )
                    text_parts = [p for p in parts if p is not square]
                    assert len(text_parts) == 2, parts
                    assert all(p[2] < square[0] for p in text_parts), parts
                    assert abs(text_parts[0][2] - text_parts[1][2]) <= 1, parts
                    assert u.GetForegroundWindow() == focus_before
                    switch_check = {
                        "dragged_across_screen": True,
                        "original_translation_common_right_edge": True,
                        "cover_remains_on_right": True,
                        "focus_unchanged": True,
                    }
                reports.append(
                    {
                        "side_switch": switch_check,
                        "real_input": real_gap,
                        "scene": scene,
                        "anchor": anchor,
                        "scale": scale,
                        "cover_and_lyric_hit": True,
                        "gap_passthrough": True,
                        "corner_passthrough": True,
                        "cover_fixed_single_line_height": True,
                        "original_edge_matches_cover_baseline": True,
                        "translation_outside_baseline": True,
                        "drags": moves,
                    }
                )
                print(json.dumps(reports[-1]), flush=True)
            finally:
                drag.button(4)
                if hwnd:
                    u.PostMessageW(hwnd, 0x10, 0, 0)
                if proc:
                    assert proc.wait(timeout=10) == 0
                if log:
                    log.close()
    finally:
        drag.button(4)
        u.SetCursorPos(cursor.x, cursor.y)
        if original is not None:
            cfg.write_bytes(original)
        elif cfg.exists():
            cfg.unlink()
    result = {
        "cases": reports,
        "foreground_unchanged": u.GetForegroundWindow() == foreground,
        "playback_controls_sent": False,
    }
    assert result["foreground_unchanged"], (
        "foreground changed over full check",
        foreground,
        u.GetForegroundWindow(),
    )
    (ROOT / "docs/validation/bubbles-desktop.json").write_text(
        json.dumps(result, indent=2) + "\n"
    )
    return result


if __name__ == "__main__":
    main()
