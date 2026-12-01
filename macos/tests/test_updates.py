import base64
import plistlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import build


class UpdateBuildTests(unittest.TestCase):
    def test_default_build_keeps_mobile_updater_asset_and_has_no_sparkle_feed(self):
        self.assertIn("updater.js", build.WEB_ASSETS)
        config = build.bundle_metadata()
        with (build.MACOS / "Info.plist").open("rb") as source:
            self.assertEqual(config["CFBundleShortVersionString"], plistlib.load(source)["CFBundleShortVersionString"])
        self.assertRegex(config["CFBundleShortVersionString"], r"^[0-9]+\.[0-9]+\.[0-9]+$")
        self.assertNotIn("SUFeedURL", config)
        self.assertNotIn("SUPublicEDKey", config)

    def test_sparkle_metadata_pins_key_and_verifies_archive_before_extraction(self):
        public = base64.b64encode(bytes(range(32))).decode()
        config = build.bundle_metadata("1.2.0", "3", "https://example.invalid/appcast.xml", public)
        self.assertEqual(config["SUFeedURL"], "https://example.invalid/appcast.xml")
        self.assertEqual(config["SUPublicEDKey"], public)
        self.assertTrue(config["SUVerifyUpdateBeforeExtraction"])
        self.assertFalse(config["SUAllowsAutomaticUpdates"])
        self.assertEqual(config["CFBundleVersion"], "3")
        self.assertEqual(config["CFBundleShortVersionString"], "1.2.0")

    def test_loopback_requires_explicit_test_mode_and_keeps_ats_narrow(self):
        public = base64.b64encode(bytes(range(32))).decode()
        url = "http://localhost:8765/appcast.xml"
        with self.assertRaises(ValueError):
            build.bundle_metadata(feed_url=url, public_key=public)
        config = build.bundle_metadata(feed_url=url, public_key=public, local=True)
        self.assertEqual(config["NSAppTransportSecurity"], {"NSAllowsLocalNetworking": True})
        with self.assertRaises(ValueError):
            build.bundle_metadata(feed_url="http://example.invalid/appcast.xml", public_key=public, local=True)

    def test_sparkle_build_rejects_an_unsafe_or_incomplete_config(self):
        public = base64.b64encode(bytes(range(32))).decode()
        for url, key in ((None, public), ("https://example.invalid/appcast.xml", None),
                         ("http://example.invalid/appcast.xml", public),
                         ("https://user:pass@example.invalid/appcast.xml", public),
                         ("https://example.invalid/appcast.xml", "not-a-key"),
                         ("https://example.invalid/appcast.xml", base64.b64encode(b"short").decode())):
            with self.subTest(url=url, key=key), self.assertRaises(ValueError):
                build.bundle_metadata(feed_url=url, public_key=key)

    def test_unpinned_sparkle_archive_is_rejected_before_extraction(self):
        with tempfile.TemporaryDirectory() as temporary:
            work = Path(temporary)
            archive = work / "Sparkle.tar.xz"
            archive.write_bytes(b"not the pinned archive")
            with patch.object(build, "run") as run, self.assertRaisesRegex(ValueError, "SHA-256"):
                build.embed_sparkle(archive, work / "Contents", work)
            run.assert_not_called()
