"""Sample actual desktop compositing over an independent solid-color window."""

import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bubbles
import win32 as drag

u, g = drag.u, bubbles.g
ROOT = bubbles.ROOT


def main():
    opacity = Path(tempfile.gettempdir()) / "amlyric-fade-opacity.txt"
    opacity.write_text("1")
    os.environ["AMLYRIC_FADE_PROBE"] = str(opacity)
    foreground = u.GetForegroundWindow()
    proc = log = hwnd = host = None
    try:
        proc, log, hwnd, meta = bubbles.launch("translation", "bl")
        wr, scale, rect = drag.rect(hwnd), meta["scale"], meta["surfaces"][0]["rect"]
        x = round(wr.left + (rect[0] + rect[2] * 0.6) * scale)
        y = round(wr.top + (rect[1] + 5) * scale)
        host = subprocess.Popen(
            [
                sys.executable,
                str(ROOT / "tests/desktop/bubble_region.py"),
                "--host",
                str(x),
                str(y),
            ],
            stdout=subprocess.PIPE,
            text=True,
        )
        ready = json.loads(host.stdout.readline())
        assert ready["ready"]
        assert u.SetWindowPos(hwnd, drag.W.HWND(-1), 0, 0, 0, 0, 0x1 | 0x2 | 0x10)
        time.sleep(0.2)
        samples = []
        for alpha in [1, 0.75, 0.5, 0.25, 0.05, 0]:
            opacity.write_text(str(alpha))
            time.sleep(0.15)
            dc = u.GetDC(None)
            try:
                color = g.GetPixel(dc, x, y)
            finally:
                u.ReleaseDC(None, dc)
            samples.append(
                {
                    "opacity": alpha,
                    "rgb": [color & 255, (color >> 8) & 255, (color >> 16) & 255],
                }
            )
        target, opaque = [187, 207, 224], samples[0]["rgb"]
        errors = [
            max(
                abs(actual - (base * sample["opacity"] + bg * (1 - sample["opacity"])))
                for actual, base, bg in zip(sample["rgb"], opaque, target)
            )
            for sample in samples
        ]
        result = {
            "renderer": "WGPU DX12 DirectComposition",
            "samples": samples,
            "backdrop_rgb": target,
            "maximum_composite_error_rgb": max(errors),
            "half_fade_approaches_backdrop": all(
                a < b < c for a, b, c in zip(opaque, samples[2]["rgb"], target)
            ),
            "foreground_unchanged": u.GetForegroundWindow() == foreground,
            "playback_controls_sent": False,
        }
        (ROOT / "docs/validation/bubbles-alpha.json").write_text(
            json.dumps(result, indent=2) + "\n"
        )
        print(json.dumps(result), flush=True)
        assert result[
            "half_fade_approaches_backdrop"
        ], "fade darkens toward black instead of revealing desktop"
        assert max(errors) <= 6, "desktop pixels disagree with alpha compositing"
        assert samples[-1]["rgb"] == target
        assert result["foreground_unchanged"]
    finally:
        if host:
            host.terminate()
            host.wait(timeout=5)
        if hwnd:
            u.PostMessageW(hwnd, 0x10, 0, 0)
        if proc:
            assert proc.wait(timeout=10) == 0
        if log:
            log.close()
        opacity.unlink(missing_ok=True)
        os.environ.pop("AMLYRIC_FADE_PROBE", None)


if __name__ == "__main__":
    main()
