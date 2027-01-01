"""Exercise the Lite-only release boundary with isolated fixtures."""
from pathlib import Path
import tempfile
import unittest

from lite_release import GROUPS, collect, verify_group
from test_collect_release import write_zip

VERSION = "1.2.3"
IDENTITY = ("lite-v1.2.3-r7", "a" * 40, "42")


class LiteRelease(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.source = Path(temp.name) / "inputs"
        self.output = Path(temp.name) / "release"
        for group, (installer, package) in GROUPS.items():
            folder = self.source / group
            folder.mkdir(parents=True)
            (folder / installer).write_bytes(b"installer")
            write_zip(folder / package, "macos" in group)
            verify_group(folder, group, VERSION, IDENTITY, recorded=False)

    def test_only_expected_assets_and_checksums(self):
        collect(self.source, self.output, VERSION, IDENTITY)
        expected = {name for group in GROUPS.values() for name in group}
        self.assertEqual({p.name for p in self.output.iterdir()}, expected | {"SHA256SUMS.txt"})
        lines = (self.output / "SHA256SUMS.txt").read_text().splitlines()
        self.assertEqual(len(lines), 4)
        self.assertEqual({line.split()[1] for line in lines}, expected)

    def test_rejects_mixed_runs_or_revisions(self):
        for identity in [(IDENTITY[0], "b" * 40, "42"), (*IDENTITY[:2], "43")]:
            with self.assertRaisesRegex(ValueError, "receipt"):
                collect(self.source, self.output, VERSION, identity)
            self.assertFalse(self.output.exists())

    def test_rejects_missing_or_modified_installers_and_extra_files(self):
        folder = self.source / "lite-windows-x64"
        setup = next(folder.glob("*.exe"))
        setup.unlink()
        with self.assertRaises(ValueError):
            collect(self.source, self.output, VERSION, IDENTITY)
        setup.write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "receipt"):
            collect(self.source, self.output, VERSION, IDENTITY)
        (folder / "unexpected").touch()
        with self.assertRaisesRegex(ValueError, "Unexpected"):
            collect(self.source, self.output, VERSION, IDENTITY)

    def test_rejects_wrong_architecture(self):
        for group, (_, name) in GROUPS.items():
            folder = self.source / group
            write_zip(folder / name, "macos" not in group)
            with self.assertRaisesRegex(ValueError, "architecture"):
                verify_group(folder, group, VERSION, IDENTITY, recorded=True)


if __name__ == "__main__":
    unittest.main()
