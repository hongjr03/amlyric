"""External reader regressions: transitions must never publish mixed assets."""

import importlib.util
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "native_memory", Path(__file__).resolve().parents[1] / "src/native_memory.py"
)
reader = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reader)


class Model(reader.Reader):
    def __init__(self):
        self.base = 0x180000000
        self.factory, self.player, self.item = 0x100000, 0x110000, 0x120000
        self.state, self.descriptor, self.lyrics = 0x130000, 0x140000, 0x150000
        self.lyric_cache = None
        self.memory = {}
        self.on_read = lambda address, size: None
        for address, kind in [
            (self.factory, "factory"),
            (self.player, "player"),
            (self.item, "item"),
            (self.state, "state"),
            (self.descriptor, "descriptor"),
            (self.lyrics, "lyrics"),
        ]:
            self.put(address, bytes(0x300))
            self.number(address, self.base + reader.PROFILE[kind])
        self.number(self.factory + 8, self.player)
        self.number(self.player + 0x28, self.item)
        self.number(self.player + 0xF8, self.state)
        self.number(self.item + 0x98, 42)
        self.number(self.item + 0xA0, self.descriptor)
        self.number(self.item + 0x158, 123450000)
        self.number(self.item + 0x160, 2000000000)
        self.number(self.item + 0x1E8, self.lyrics)
        self.put(self.state + 0x28, b"\0\1\0")
        self.put(0x160000, struct.pack("<Q", 6) + bytes(4) + b"123456")
        self.number(self.descriptor + 0x78, 0x160000)
        self.ttml = "<tt><body><p>fixture</p></body></tt>"
        self.put(0x170000, bytes(24))
        self.put(0x170004, struct.pack("<I", len(self.ttml)))
        self.number(0x170010, 0x180000)
        self.put(0x180000, self.ttml.encode("utf-16le"))
        self.put(self.lyrics + 0x30, struct.pack("<iiQ", 3, 2, 0x170000))

    def put(self, address, value):
        self.memory.update({address + i: byte for i, byte in enumerate(value)})

    def number(self, address, value):
        self.put(address, struct.pack("<Q", value))

    def read(self, address, size):
        self.on_read(address, size)
        try:
            return bytes(self.memory[address + i] for i in range(size))
        except KeyError:
            raise reader.Transition("object_changed_or_unreadable") from None


class MemoryReaderTests(unittest.TestCase):
    def test_identity_time_and_complete_asset_from_same_current_item(self):
        sample = Model().snapshot()
        self.assertEqual(sample["adam_id"], "123456")
        self.assertEqual(sample["play_queue_item_id"], "42")
        self.assertEqual(sample["position_100ns"], "123450000")
        self.assertTrue(sample["playing"])
        self.assertEqual(sample["raw_ttml"], "<tt><body><p>fixture</p></body></tt>")

    def test_track_changes_while_copying_lyrics_discard_entire_sample(self):
        model = Model()

        def change(address, size):
            if address == 0x180000:
                model.number(model.player + 0x28, 0)

        model.on_read = change
        with self.assertRaisesRegex(reader.Transition, "track_transition"):
            model.snapshot()

    def test_descriptor_changes_while_copying_lyrics_discard_entire_sample(self):
        model = Model()

        def change(address, size):
            if address == 0x180000:
                model.put(0x16000C, b"654321")

        model.on_read = change
        with self.assertRaisesRegex(reader.Transition, "track_transition"):
            model.snapshot()

    def test_lyrics_state_changes_discard_asset(self):
        model = Model()

        def change(address, size):
            if address == 0x180000:
                model.put(model.lyrics + 0x30, struct.pack("<i", 1))

        model.on_read = change
        with self.assertRaisesRegex(reader.Transition, "lyrics_changed"):
            model.snapshot()

    def test_freed_item_with_reused_address_is_rejected(self):
        model = Model()

        def change(address, size):
            if address == 0x180000:
                model.number(model.item, 0)

        model.on_read = change
        with self.assertRaises(reader.Transition):
            model.snapshot()

    def test_paused_model_is_not_extrapolated_as_playing(self):
        model = Model()
        model.put(model.state + 0x28, b"\1\0\0")
        self.assertFalse(model.snapshot()["playing"])

    def test_gated_lyrics_are_not_published_from_old_handle(self):
        model = Model()
        model.put(model.lyrics + 0x30, struct.pack("<i", 1))
        self.assertNotIn("raw_ttml", model.snapshot())

    def test_oversized_string_rejected_before_reading_body(self):
        model = Model()
        model.put(0x170004, struct.pack("<I", 5 * 1024 * 1024))
        with self.assertRaisesRegex(reader.ReadError, "model_string_too_large"):
            model.snapshot()

    def test_unverified_binary_rejected_before_opening_process(self):
        class Windows:
            k = None  # Any OpenProcess call before the hash gate fails this test.

            def module(self, pid):
                return 0x180000000, path

        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / reader.PROFILE["package"] / "AMP.Services.dll"
            path.parent.mkdir()
            path.write_bytes(b"unknown binary")
            with self.assertRaises(reader.Unsupported):
                reader.Reader(Windows(), 1)

    def test_discovery_rejects_multiple_live_factory_roots(self):
        import ctypes

        model = Model()
        second = 0x190000
        model.put(second, bytes(0x300))
        model.number(second, model.base + reader.PROFILE["factory"])
        model.number(second + 8, model.player)

        class Kernel:
            def VirtualQueryEx(self, handle, address, output, size):
                info = output._obj
                if address <= model.factory:
                    info.BaseAddress, info.RegionSize = model.factory, 0x300
                elif address <= second:
                    info.BaseAddress, info.RegionSize = second, 0x300
                else:
                    ctypes.set_last_error(87)
                    return 0
                info.State, info.Type, info.Protect = 0x1000, 0x20000, 4
                return size

        model.windows = type("Windows", (), {"k": Kernel()})()
        model.handle = 1
        model.scan_address, model.scan_bytes = 0x10000, 0
        model.scan_candidates = set()
        with self.assertRaisesRegex(reader.ReadError, "no_unique_player_root"):
            model.discover()

    def test_unknown_version_is_blocked_until_process_changes(self):
        attempts, frames = [], []

        class Windows:
            def __init__(self):
                self.pids = iter([[1], [1], [2]])

            def processes(self):
                return next(self.pids)

        def unsupported(windows, pid):
            attempts.append(pid)
            raise reader.Unsupported("unsupported_version")

        with patch.object(reader, "Reader", unsupported):
            reader.serve(["sample"] * 3, frames.append, Windows())
        self.assertEqual(attempts, [1, 2])
        self.assertTrue(
            all(frame["reason"] == "unsupported_version" for frame in frames)
        )

    def test_eof_stop_and_process_replacement_close_owned_handles(self):
        class Windows:
            def __init__(self):
                self.pids = iter([[1], [2]])

            def processes(self):
                return next(self.pids)

        objects = []

        class Worker:
            def __init__(self, windows, pid):
                self.pid, self.closed = pid, False
                objects.append(self)

            def snapshot(self):
                return {"item_present": False}

            def close(self):
                self.closed = True

        for requests in [("sample", "sample"), ("sample", "stop", "sample")]:
            objects.clear()
            frames = []
            with patch.object(reader, "Reader", Worker):
                reader.serve(requests, frames.append, Windows())
            self.assertEqual(len(frames), 2 if len(objects) == 2 else 1)
            self.assertTrue(all(obj.closed for obj in objects))


if __name__ == "__main__":
    unittest.main()
