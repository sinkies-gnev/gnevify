import hashlib
from pathlib import Path
import plistlib
import stat
import struct
import tempfile
import unittest
import zipfile

import build_unsigned_ipa as ipa


class PackagingTests(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory(dir=ipa.ROOT)
        self.addCleanup(self.scratch.cleanup)
        self.root = Path(self.scratch.name)
        self.web = self.root / "shared web"
        self.web.mkdir()
        (self.web / "index.html").write_bytes(b"<!doctype html><title>test</title>")
        self.app = self.root / "GNEVIFY.app"
        self.app.mkdir()
        (self.app / "web").mkdir()
        (self.app / "web" / "index.html").write_bytes((self.web / "index.html").read_bytes())
        self.info = {"CFBundleExecutable": "GNEVIFY", "CFBundlePackageType": "APPL",
                     "CFBundleSupportedPlatforms": ["iPhoneOS"]}
        self._write_plist()
        # Minimal synthetic arm64 device Mach-O header for the packaging tests, not a runnable app.
        (self.app / "GNEVIFY").write_bytes(struct.pack("<8I", 0xFEEDFACF, 0x100000C, 0, 2, 0, 0, 0, 0))
        self.output = self.root / "GNEVIFY-unsigned.ipa"

    def _write_plist(self):
        (self.app / "Info.plist").write_bytes(plistlib.dumps(self.info))

    def test_payload_layout_permissions_and_repeatability(self):
        ipa.package_ipa(self.app, self.web, self.output)
        first = hashlib.sha256(self.output.read_bytes()).digest()
        (self.app / "GNEVIFY").touch()
        ipa.package_ipa(self.app, self.web, self.output)
        self.assertEqual(first, hashlib.sha256(self.output.read_bytes()).digest())
        with zipfile.ZipFile(self.output) as archive:
            self.assertIsNone(archive.testzip())
            self.assertEqual(archive.namelist(), ["Payload/GNEVIFY.app/GNEVIFY",
                "Payload/GNEVIFY.app/Info.plist", "Payload/GNEVIFY.app/web/index.html"])
            main = archive.getinfo("Payload/GNEVIFY.app/GNEVIFY")
            self.assertTrue((main.external_attr >> 16) & stat.S_IXUSR)

    def test_rejects_simulator_product(self):
        self.info["CFBundleSupportedPlatforms"] = ["iPhoneSimulator"]
        self._write_plist()
        with self.assertRaisesRegex(ValueError, "iPhoneOS"):
            ipa.package_ipa(self.app, self.web, self.output)
        self.assertFalse(self.output.exists())

    def test_rejects_altered_web_input(self):
        (self.app / "web" / "index.html").write_text("changed", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "web/index.html"):
            ipa.package_ipa(self.app, self.web, self.output)

    def test_rejects_missing_web_entry(self):
        (self.web / "index.html").unlink()
        with self.assertRaisesRegex(ValueError, "web/index.html"):
            ipa.validate_web(self.web)

    def test_rejects_provisioned_product(self):
        (self.app / "embedded.mobileprovision").write_bytes(b"test")
        with self.assertRaisesRegex(ValueError, "signing or provisioning"):
            ipa.package_ipa(self.app, self.web, self.output)


if __name__ == "__main__":
    unittest.main()
