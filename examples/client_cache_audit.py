"""Read-only Apple Music cache investigation. Prints metadata, never lyrics or credentials.

Run on Windows with an existing Rust build:
  python examples/client_cache_audit.py --output docs/research/client-cache-audit.json

This is a research tool, not a production cache resolver. It never issues HTTP,
plays music, changes the client database, or infers current identity from files.
"""

import argparse
import collections
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import time
from urllib.parse import urlsplit
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
META = "{http://www.w3.org/ns/ttml#metadata}"
XML = "{http://www.w3.org/XML/1998/namespace}"
MAX_ASSET = 8 * 1024 * 1024


def native_sample(worker):
    for _ in range(24):
        worker.stdin.write("sample\n")
        worker.stdin.flush()
        frame = json.loads(worker.stdout.readline(MAX_ASSET * 2))
        if frame.get("kind") == "snapshot":
            return frame["snapshot"]
        if frame.get("kind") == "unavailable":
            return {"unavailable": frame.get("reason")}
        time.sleep(0.1)
    return {"unavailable": "discovery_incomplete"}


def digest(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def time_ms(value):
    if value is None:
        return None
    if value.endswith("ms"):
        return float(value[:-2])
    value = value.removesuffix("s")
    seconds = 0.0
    for part in value.split(":"):
        seconds = seconds * 60 + float(part)
    return round(seconds * 1000)


def ttml_summary(raw):
    if len(raw.encode("utf-8")) > MAX_ASSET or "<!DOCTYPE" in raw.upper():
        return {"rejected": True}
    root = ET.fromstring(raw)
    agents, paragraphs, roles = [], [], collections.Counter()
    timed_spans = 0
    for node in root.iter():
        tag = node.tag.rsplit("}", 1)[-1]
        if tag == "agent":
            agents.append({"id": node.get(XML + "id"), "type": node.get("type")})
        if tag == "p":
            paragraphs.append(
                {
                    "begin_ms": time_ms(node.get("begin")),
                    "end_ms": time_ms(node.get("end")),
                    "agent": node.get(META + "agent"),
                }
            )
        if node.get(META + "role"):
            roles[node.get(META + "role")] += 1
        if tag == "span" and node.get("begin") and node.get("end"):
            timed_spans += 1
    overlaps = collections.Counter()
    for i, a in enumerate(paragraphs):
        for b in paragraphs[i + 1 :]:
            if None in (a["begin_ms"], a["end_ms"], b["begin_ms"], b["end_ms"]):
                continue
            if max(a["begin_ms"], b["begin_ms"]) < min(a["end_ms"], b["end_ms"]):
                kind = (
                    "unknown"
                    if not a["agent"] or not b["agent"]
                    else (
                        "same_agent" if a["agent"] == b["agent"] else "different_agents"
                    )
                )
                overlaps[kind] += 1
    return {
        "sha256_utf8": digest(raw),
        "bytes_utf8": len(raw.encode("utf-8")),
        "lang": root.get(XML + "lang"),
        "paragraphs": len(paragraphs),
        "timed_span_elements": timed_spans,
        "agents": agents,
        "paragraph_agent_counts": dict(
            collections.Counter(p["agent"] or "[unspecified]" for p in paragraphs)
        ),
        "overlapping_paragraph_pairs": dict(overlaps),
        "roles": dict(roles),
    }


def documents(value, depth=0):
    if depth > 8:
        return
    if isinstance(value, str) and value.lstrip().startswith("<"):
        yield value
    elif isinstance(value, dict):
        for child in value.values():
            yield from documents(child, depth + 1)
    elif isinstance(value, list):
        for child in value:
            yield from documents(child, depth + 1)


def lyric_caches(package, current):
    results = []
    root = package / "AC/INetCache"
    for path in sorted(root.glob("*/*lyrics*.json"))[:256]:
        if path.stat().st_size > MAX_ASSET:
            continue
        before = path.stat()
        try:
            raw = path.read_bytes()
            response = json.loads(raw)
            after = path.stat()
            if (before.st_size, before.st_mtime_ns) != (
                after.st_size,
                after.st_mtime_ns,
            ):
                results.append(
                    {"file": str(path.relative_to(package)), "unstable_read": True}
                )
                continue
            for row in response.get("data", []):
                attrs = row.get("attributes", {})
                params = attrs.get("playParams", {})
                summaries = []
                for key in ["ttml", "ttmlLocalizations"]:
                    for xml in documents(attrs.get(key)):
                        summary = ttml_summary(xml)
                        summary["identical_to_current_native_ttml"] = bool(
                            current.get("raw_ttml")
                        ) and digest(xml) == digest(current["raw_ttml"])
                        summaries.append(summary)
                results.append(
                    {
                        "file": str(path.relative_to(package)),
                        "resource_id": row.get("id"),
                        "resource_type": row.get("type"),
                        "play_params_id": params.get("id"),
                        "play_params_catalog_id": params.get("catalogId"),
                        "matches_current_native_id": row.get("id")
                        == current.get("adam_id"),
                        "storefront_in_response": "storefront" in attrs
                        or "storefront" in params,
                        "ttml": summaries,
                    }
                )
        except (ValueError, OSError, ET.ParseError) as error:
            results.append(
                {
                    "file": str(path.relative_to(package)),
                    "error_type": type(error).__name__,
                }
            )
    return results


def artwork_cache(path, alias, current_id):
    result = {"database": alias, "exists": path.exists()}
    if not path.exists():
        return result
    try:
        with sqlite3.connect(
            path.as_uri() + "?mode=ro", uri=True, timeout=0.25
        ) as connection:
            connection.execute("PRAGMA query_only=ON")
            connection.execute("PRAGMA trusted_schema=OFF")
            result["schema"] = {
                name: [
                    column[1:3]
                    for column in connection.execute(f'PRAGMA table_info("{name}")')
                ]
                for name in [
                    "version_info",
                    "artwork_source",
                    "cache_items",
                    "item_to_artwork",
                ]
            }
            result["version"] = connection.execute(
                "SELECT * FROM version_info"
            ).fetchall()
            result["counts"] = {
                name: connection.execute(f"SELECT count(*) FROM {name}").fetchone()[0]
                for name in ["artwork_source", "cache_items", "item_to_artwork"]
            }
            result["source_kinds"] = connection.execute(
                "SELECT source_kind,count(*) FROM item_to_artwork GROUP BY source_kind"
            ).fetchall()
            result["direct_current_id_rows"] = connection.execute(
                "SELECT count(*) FROM item_to_artwork WHERE item_id=? OR remote_id=?",
                (current_id, current_id),
            ).fetchone()[0]
            result["location_types"] = connection.execute(
                "SELECT location_type,count(*) FROM artwork_source GROUP BY location_type"
            ).fetchall()
            hosts = collections.Counter()
            for (location,) in connection.execute(
                "SELECT location FROM artwork_source"
            ):
                try:
                    host = urlsplit(location).hostname
                    if host:
                        hosts[host] += 1
                except ValueError:
                    pass
            result["source_hosts"] = dict(hosts)
            assets = connection.execute(
                "SELECT artwork_id,size_kind,extension,image_hash,width,height,status FROM cache_items LIMIT 64"
            ).fetchall()
            checks = []
            for (
                artwork_id,
                size_kind,
                extension,
                expected_hash,
                width,
                height,
                status,
            ) in assets:
                # The observed private convention is a candidate, not a universal schema contract.
                filename = f"{artwork_id}_sk{size_kind}.{extension}"
                if Path(filename).name != filename or extension not in (
                    "jpeg",
                    "jpg",
                    "png",
                ):
                    continue
                file = path.parent / "artwork" / filename
                check = {
                    "exists_at_observed_path": file.is_file(),
                    "width": width,
                    "height": height,
                    "status": status,
                }
                if file.is_file() and file.stat().st_size <= MAX_ASSET:
                    payload = file.read_bytes()
                    check["file_bytes"] = len(payload)
                    check["file_sha256_equals_index_hash"] = (
                        hashlib.sha256(payload).hexdigest().upper()
                        == str(expected_hash).upper()
                    )
                    check["recognized_image_header"] = payload.startswith(
                        b"\xff\xd8\xff"
                    ) or payload.startswith(b"\x89PNG\r\n\x1a\n")
                checks.append(check)
            result["bounded_file_checks"] = checks
    except (sqlite3.Error, OSError) as error:
        result["error_type"] = type(error).__name__
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path)
    parser.add_argument(
        "--executable", type=Path, default=ROOT / "target/debug/amlyric.exe"
    )
    args = parser.parse_args()
    package = next(
        (Path(os.environ["LOCALAPPDATA"]) / "Packages").glob("AppleInc.AppleMusicWin_*")
    )
    library = (
        Path(os.environ["USERPROFILE"])
        / "Music/Apple Music/Apple Music Library.musiclibrary"
    )
    worker = subprocess.Popen(
        [str(args.executable), "--native-worker"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
        encoding="utf-8",
    )
    try:
        current = native_sample(worker)
        result = {
            "scope": "read-only research; not production cache selection",
            "utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "native": {
                "song_id": current.get("adam_id"),
                "queue_id": current.get("play_queue_item_id"),
                "unavailable": current.get("unavailable"),
                "ttml": (
                    ttml_summary(current["raw_ttml"])
                    if current.get("raw_ttml")
                    else None
                ),
            },
            "lyric_files": lyric_caches(package, current),
            "artwork": [],
            "network_requests_sent": False,
            "playback_controls_sent": False,
            "client_database_write_statements": False,
            "raw_lyrics_or_credentials_logged": False,
        }
        paths = [
            (p, str(p.relative_to(package)))
            for p in (package / "LocalCache/Local/Apple/AMPLibraryAgent").glob(
                "*/artwork.sqlite"
            )
        ]
        paths.append(
            (
                library / "artwork.sqlite",
                "Music/Apple Music/Apple Music Library.musiclibrary/artwork.sqlite",
            )
        )
        current_id = int(current["adam_id"]) if current.get("adam_id") else None
        result["artwork"] = [
            artwork_cache(path, alias, current_id) for path, alias in paths
        ]
        cfurl = package / "LocalCache/Local/Apple Computer/Cache.db"
        if cfurl.exists():
            with sqlite3.connect(
                cfurl.as_uri() + "?mode=ro", uri=True, timeout=0.25
            ) as connection:
                connection.execute("PRAGMA query_only=ON")
                result["cfurl_response_count"] = connection.execute(
                    "SELECT count(*) FROM cfurl_cache_response"
                ).fetchone()[0]
        after = native_sample(worker)
        result["native_identity_unchanged_during_audit"] = current.get(
            "adam_id"
        ) is not None and (
            current.get("adam_id"),
            current.get("play_queue_item_id"),
        ) == (
            after.get("adam_id"),
            after.get("play_queue_item_id"),
        )
    finally:
        worker.stdin.write("stop\n")
        worker.stdin.flush()
        worker.wait(timeout=5)
    encoded = json.dumps(result, ensure_ascii=False, indent=2) + "\n"
    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(encoded, encoding="utf-8")
        print(
            json.dumps(
                {
                    "report": str(args.output),
                    "lyric_files": len(result["lyric_files"]),
                    "artwork_databases": len(result["artwork"]),
                    "native_identity_unchanged": result[
                        "native_identity_unchanged_during_audit"
                    ],
                }
            )
        )
    else:
        print(encoded)


if __name__ == "__main__":
    main()
