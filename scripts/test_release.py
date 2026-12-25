"""Tests of scripts/release.py (task 174). Run: python -m unittest scripts/test_release.py"""
import hashlib
import importlib.util
import io
import json
import re
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest import mock

SPEC = importlib.util.spec_from_file_location("release", Path(__file__).with_name("release.py"))
release = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(release)

COMMIT = "a" * 40
TREE = """satwebreceiver v0.1.0 (/src/crates/app)|GPL-3.0-or-later
serde v1.0.0|MIT OR Apache-2.0
serde v1.0.0|MIT OR Apache-2.0 (*)
old v0.3.0|MIT/Apache-2.0
"""
LOCK = """[[package]]
name = "satwebreceiver"
version = "0.1.0"
[[package]]
name = "serde"
version = "1.0.0"
checksum = "11"
[[package]]
name = "old"
version = "0.3.0"
checksum = "22"
[[package]]
name = "only-for-tests"
version = "9.0.0"
checksum = "33"
"""


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.repo, self.files = self.root / "repo", self.root / "files"
        (self.repo / "frontend").mkdir(parents=True)
        (self.repo / "docs/releases").mkdir(parents=True)
        (self.repo / "Cargo.toml").write_text('[workspace.package]\nversion = "0.1.0"\n')
        (self.repo / "Cargo.lock").write_text(LOCK)
        (self.repo / "frontend/package.json").write_text('{"version": "0.1.0"}')
        packages = {"": {"version": "0.1.0"}, "node_modules/@a/b": {"version": "1.2.3", "license": "MIT"},
                    "node_modules/tool": {"version": "4.0.0", "dev": True}}
        (self.repo / "frontend/package-lock.json").write_text(json.dumps({"packages": packages}))
        tree = mock.patch.object(release.subprocess, "run", return_value=mock.Mock(stdout=TREE))
        self.cargo = tree.start()
        self.addCleanup(tree.stop)
        for platform in release.PLATFORMS:
            self.write(platform)

    def write(self, platform, full="0.1.0.77", commit=COMMIT, source=None):
        self.files.mkdir(exist_ok=True)
        name = f"satwebreceiver-{full}-{platform}"
        source = source or next(iter(release.NATIVE))
        info = (f"name={name}\ntarget=t\ncommit={commit}\ncommit_date=2026-12-25T00:00:00-03:00\nrustc=rustc 1\n"
                f"features=default,driver-airspy\nsource_sha256={source}  libusb.tar.bz2\n").encode()
        for end in release.PLATFORMS[platform]:
            path = self.files / f"satwebreceiver{'_' if end.endswith('.deb') else '-'}{full}{end}"
            if end == f"-{platform}.zip":
                with zipfile.ZipFile(path, "w") as package:
                    package.writestr(f"{name}/BUILD-INFO", info)
            elif end == f"-{platform}.tar.gz":
                with tarfile.open(path, "w:gz") as package:
                    entry = tarfile.TarInfo(f"{name}/BUILD-INFO")
                    entry.size = len(info)
                    package.addfile(entry, io.BytesIO(info))
            else:
                path.write_bytes(end.encode())
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            Path(f"{path}.sha256").write_text(f"{digest}  {path.name}\n")

    def assemble(self, out="out"):
        return release.assemble(self.files, self.root / out, COMMIT, repo=self.repo)

    def test_the_tag_must_match_the_source_and_have_notes(self):
        with self.assertRaisesRegex(release.ReleaseError, "notes are not written"):
            release.check("v0.1.0", self.repo)
        for name in ("0.1.0", "0.1.0-rc.2"):
            (self.repo / f"docs/releases/{name}.md").write_text("notes")
            self.assertEqual(release.check(f"v{name}", self.repo).name, f"{name}.md")
        for tag in ("v0.2.0", "0.1.0", "v0.1", "v0.1.0-beta", "v0.1.0/../../x"):
            with self.assertRaises(release.ReleaseError, msg=tag):
                release.check(tag, self.repo)
        (self.repo / "frontend/package.json").write_text('{"version": "0.1.1"}')
        with self.assertRaisesRegex(release.ReleaseError, "0.1.1"):
            release.check("v0.1.0", self.repo)

    def test_a_complete_set_gets_sums_and_component_lists(self):
        full, published = self.assemble()
        self.assertEqual((full, len(published)), ("0.1.0.77", 12))
        out = self.root / "out"
        sums = dict(reversed(line.split("  ")) for line in (out / "SHA256SUMS").read_text().splitlines())
        self.assertEqual(sorted(sums), sorted(p.name for p in published))
        for name, digest in sums.items():
            self.assertEqual(digest, hashlib.sha256((out / name).read_bytes()).hexdigest())
        document = json.loads((out / "satwebreceiver-0.1.0.77-windows-x86_64.cdx.json").read_text())
        self.assertEqual(document["bomFormat"], "CycloneDX")
        self.assertEqual([c["purl"] for c in document["components"]], [
            "pkg:generic/libusb@1.0.29", "pkg:cargo/old@0.3.0", "pkg:cargo/serde@1.0.0", "pkg:npm/%40a/b@1.2.3"])
        self.assertEqual(document["components"][1]["licenses"], [{"expression": "MIT OR Apache-2.0"}])
        self.assemble("again")
        self.assertEqual((out / "SHA256SUMS").read_text(), (self.root / "again/SHA256SUMS").read_text())

    def test_an_incomplete_or_different_set_is_refused(self):
        def missing(): next(self.files.glob("*_arm64.deb")).unlink()
        def no_sum(): next(self.files.glob("*.msi.sha256")).unlink()
        def changed(): next(self.files.glob("*_amd64.deb")).write_bytes(b"other")
        def other_commit(): self.write("linux-arm64", commit="b" * 40)
        def unknown_library(): self.write("linux-arm64", source="0" * 64)

        def other_number():
            for path in self.files.glob("*arm64*"):
                path.unlink()
            self.write("linux-arm64", full="0.1.0.78")

        def twice(): self.write("linux-arm64", full="0.1.0.78")

        def other_version():
            for path in self.files.iterdir():
                path.unlink()
            for platform in release.PLATFORMS:
                self.write(platform, full="0.2.0.77")

        reasons = {missing: "0 files end in _arm64.deb", no_sum: "sha256 is missing", changed: "differs from its checksum",
                   other_commit: "was built from", unknown_library: "unknown native source", other_number: "different versions",
                   twice: "2 files end in", other_version: "source is of 0.1.0"}
        for number, (damage, reason) in enumerate(reasons.items()):
            with self.subTest(damage.__name__):
                for path in self.files.iterdir():
                    path.unlink()
                for platform in release.PLATFORMS:
                    self.write(platform)
                damage()
                with self.assertRaisesRegex(release.ReleaseError, reason):
                    self.assemble(f"out{number}")
                self.assertFalse((self.root / f"out{number}").exists())

    def test_the_native_sources_are_the_ones_the_builds_pin(self):
        folder = Path(__file__).parent
        pinned = set()
        for script in ("build-linux.sh", "build-windows.ps1"):
            pinned |= {h.lower() for h in re.findall(r"\b[0-9a-fA-F]{64}\b", (folder / script).read_text(encoding="utf-8"))}
        self.assertLessEqual(set(release.NATIVE), pinned)
        linux = re.findall(r"^fetch \S+ ([0-9a-f]{64})", (folder / "build-linux.sh").read_text(encoding="utf-8"), re.M)
        windows = re.findall(r"^Get-Source '\S+' '([0-9A-F]{64})'", (folder / "build-windows.ps1").read_text(encoding="utf-8"), re.M)
        self.assertEqual((len(linux), len(windows)), (3, 4))
        self.assertLessEqual({h.lower() for h in linux + windows}, set(release.NATIVE))


if __name__ == "__main__":
    unittest.main()
