"""Check production lyrics with a temporary, empty amlyric data directory.

Uses the existing executable's metadata-only `status` command. No user session
is removed or read by the child, no GUI opens and no player control is sent.
Apple Music itself must already be signed in and have a current item. This is
not an offline test or network-traffic monitor; clearing PATH alone does not
prove that Windows cannot find curl in a system directory.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
FIELDS = {
    "phase",
    "source",
    "song_id",
    "queue_id",
    "playing",
    "position_ms",
    "quality",
    "lines",
    "timed_units",
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, default=ROOT / "target/debug/amlyric.exe")
    parser.add_argument("--seconds", type=int, default=8)
    parser.add_argument(
        "--output", type=Path, default=ROOT / "docs/research/no-login-status.json"
    )
    args = parser.parse_args()
    exe = args.exe.resolve(strict=True)
    seconds = max(1, min(args.seconds, 30))
    with tempfile.TemporaryDirectory(prefix="amlyric-no-login-") as folder:
        data = Path(folder) / "amlyric"
        env = os.environ.copy()
        env["LOCALAPPDATA"] = folder
        env["PATH"] = ""
        session_existed = (data / "session.bin").exists()
        start = time.monotonic()
        process = subprocess.run(
            [str(exe), "status", "--seconds", str(seconds)],
            env=env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            timeout=seconds + 10,
        )
        samples = []
        for line in process.stdout.splitlines():
            if line.startswith("{"):
                sample = json.loads(line)
                samples.append(
                    {key: value for key, value in sample.items() if key in FIELDS}
                )
        result = {
            "scope": "existing production status command, fresh amlyric data directory; Apple Music already signed in",
            "utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "executable_sha256": hashlib.sha256(exe.read_bytes()).hexdigest(),
            "seconds": round(time.monotonic() - start, 2),
            "exit_code": process.returncode,
            "session_existed_at_start": session_existed,
            "session_created": (data / "session.bin").exists(),
            "fresh_lyric_cache_files": len(list((data / "lyrics").rglob("*.json"))),
            "child_path_cleared": True,
            "network_traffic_monitored": False,
            "artwork_tested": False,
            "ready_without_amlyric_login": any(
                sample.get("phase") == "ready" and sample.get("source") == "native"
                for sample in samples
            ),
            "status_samples": samples,
            "playback_controls_sent": False,
            "raw_lyrics_logged": False,
            "user_session_modified": False,
        }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(
        json.dumps(
            {key: value for key, value in result.items() if key != "status_samples"}
        )
    )


if __name__ == "__main__":
    main()
