"""Tests of scripts/next-build-number.py (task 436). Run: python -m unittest scripts/test_next_build_number.py"""
import importlib.util
import tempfile
import threading
import unittest
from pathlib import Path

SPEC = importlib.util.spec_from_file_location("nbn", Path(__file__).with_name("next-build-number.py"))
nbn = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(nbn)


class AllocatorTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.file = Path(self.dir.name) / "nested" / "build-number"

    def tearDown(self):
        self.dir.cleanup()

    def test_new_counter_starts_above_the_floor_and_increments(self):
        self.assertEqual(nbn.allocate(self.file), 1001)
        self.assertEqual(nbn.allocate(self.file), 1002)
        self.assertEqual(self.file.read_text(), "1002")

    def test_seed_is_above_numbers_already_used(self):
        self.assertEqual(nbn.allocate(self.file, floor=1411), 1412)

    def test_never_goes_backwards(self):
        self.file.parent.mkdir(parents=True)
        self.file.write_text("5000")
        self.assertEqual(nbn.allocate(self.file, floor=1411), 5001)

    def test_peek_changes_nothing(self):
        self.assertEqual(nbn.allocate(self.file, peek=True), 1000)
        self.assertEqual(nbn.allocate(self.file), 1001)
        self.assertEqual(nbn.allocate(self.file, peek=True), 1001)
        self.assertEqual(self.file.read_text(), "1001")

    def test_parallel_allocations_are_unique(self):
        out = []

        def work():
            for _ in range(10):
                out.append(nbn.allocate(self.file))

        threads = [threading.Thread(target=work) for _ in range(6)]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
        self.assertEqual(sorted(out), list(range(1001, 1061)))

    def test_path_rules_match_the_build_script(self):
        p = nbn.counter_path
        self.assertEqual(p({"SWR_BUILD_COUNTER_FILE": "/c/n"}, windows=False), Path("/c/n"))
        self.assertEqual(
            p({"LOCALAPPDATA": "C:/L"}, windows=True), Path("C:/L/SatWebReceiver/build-number")
        )
        self.assertEqual(
            p({"XDG_DATA_HOME": "/x", "HOME": "/h"}, windows=False), Path("/x/SatWebReceiver/build-number")
        )
        self.assertEqual(
            p({"HOME": "/h"}, windows=False), Path("/h/.local/share/SatWebReceiver/build-number")
        )


if __name__ == "__main__":
    unittest.main()
