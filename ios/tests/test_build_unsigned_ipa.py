import hashlib
from pathlib import Path
import plistlib
import shutil
import stat
import struct
import tempfile
import unittest
from unittest.mock import patch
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
                     "CFBundleSupportedPlatforms": ["iPhoneOS"],
                     "GnevifyWidgetAppGroup": "group.com.gnevify.ios"}
        self._write_plist()
        # Minimal synthetic arm64 device Mach-O header for the packaging tests, not a runnable app.
        (self.app / "GNEVIFY").write_bytes(struct.pack("<8I", 0xFEEDFACF, 0x100000C, 0, 2, 0, 0, 0, 0))
        self.output = self.root / "GNEVIFY-unsigned.ipa"
        self.info.update(CFBundleIdentifier="com.gnevify.ios", CFBundleVersion="4", CFBundleShortVersionString="1.3")
        self._write_plist()
        self.widget = self.app / "PlugIns" / "GNEVIFYWidget.appex"
        self.widget.mkdir(parents=True)
        self.widget_info = dict(self.info, CFBundleExecutable="GNEVIFYWidget", CFBundlePackageType="XPC!",
                                CFBundleIdentifier="com.gnevify.ios.widget",
                                NSExtension={"NSExtensionPointIdentifier": "com.apple.widgetkit-extension"})
        self._write_widget_plist()
        (self.widget / "GNEVIFYWidget").write_bytes((self.app / "GNEVIFY").read_bytes())

    def _write_widget_plist(self):
        (self.widget / "Info.plist").write_bytes(plistlib.dumps(self.widget_info))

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
                "Payload/GNEVIFY.app/Info.plist", "Payload/GNEVIFY.app/PlugIns/GNEVIFYWidget.appex/GNEVIFYWidget",
                "Payload/GNEVIFY.app/PlugIns/GNEVIFYWidget.appex/Info.plist", "Payload/GNEVIFY.app/web/index.html"])
            for name in ("GNEVIFY", "PlugIns/GNEVIFYWidget.appex/GNEVIFYWidget"):
                mode = archive.getinfo(f"Payload/GNEVIFY.app/{name}").external_attr >> 16
                self.assertEqual(stat.S_IMODE(mode), 0o755)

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

    def test_rejects_missing_widget(self):
        shutil.rmtree(self.widget)
        with self.assertRaisesRegex(ValueError, "Missing.*GNEVIFYWidget.appex"):
            ipa.package_ipa(self.app, self.web, self.output)
        self.assertFalse(self.output.exists())

    def test_rejects_non_device_or_mismatched_widget(self):
        cases = {
            "CFBundleSupportedPlatforms": (["iPhoneSimulator"], "iPhoneOS"),
            "GnevifyWidgetAppGroup": ("group.com.other", "same App Group"),
            "CFBundleIdentifier": ("com.other.widget", "bundle identifier"),
            "CFBundleShortVersionString": ("9.9", "CFBundleShortVersionString"),
            "CFBundleVersion": ("99", "CFBundleVersion"),
            "NSExtension": ({"NSExtensionPointIdentifier": "com.apple.share-services"}, "WidgetKit"),
        }
        for key, (value, error) in cases.items():
            with self.subTest(key=key):
                old = self.widget_info[key]
                self.widget_info[key] = value
                self._write_widget_plist()
                with self.assertRaisesRegex(ValueError, error):
                    ipa.package_ipa(self.app, self.web, self.output)
                self.widget_info[key] = old

    def test_resolves_source_entitlement_to_verified_group(self):
        expected = ipa.resolved_altstore_entitlements(self.app, "group.com.gnevify.ios")
        self.assertEqual(expected, {"com.apple.security.application-groups": ["group.com.gnevify.ios"]})

    def test_rejects_source_entitlement_that_does_not_match_verified_group(self):
        source = self.root / "GNEVIFY" / "WidgetAppGroup.entitlements"
        source.parent.mkdir()
        source.write_bytes(plistlib.dumps({"com.apple.security.application-groups": ["group.other"]}))
        with patch.object(ipa, "ROOT", self.root):
            with self.assertRaisesRegex(ValueError, "did not resolve"):
                ipa.resolved_altstore_entitlements(self.app, "group.com.gnevify.ios")

    def test_rejects_unexpanded_group_even_when_plists_agree(self):
        for info in (self.info, self.widget_info):
            info["GnevifyWidgetAppGroup"] = "group.$(GNEVIFY_BUNDLE_IDENTIFIER)"
        self._write_plist()
        self._write_widget_plist()
        with self.assertRaisesRegex(ValueError, "same App Group"):
            ipa.package_ipa(self.app, self.web, self.output)

    def test_rejects_non_arm64_widget(self):
        (self.widget / "GNEVIFYWidget").write_bytes(struct.pack("<II", 0xFEEDFACF, 0x01000007))
        with self.assertRaisesRegex(ValueError, "thin arm64"):
            ipa.package_ipa(self.app, self.web, self.output)

    def test_unsigned_rejects_signed_widget(self):
        (self.widget / "_CodeSignature").mkdir()
        with self.assertRaisesRegex(ValueError, "signing or provisioning"):
            ipa.package_ipa(self.app, self.web, self.output)

    def _add_signature_resources(self):
        for bundle in (self.app, self.widget):
            signature = bundle / "_CodeSignature"
            signature.mkdir()
            (signature / "CodeResources").write_bytes(b"signature fixture")

    def test_altstore_package_requires_signatures_in_both_bundles(self):
        self._add_signature_resources()
        (self.widget / "_CodeSignature" / "CodeResources").unlink()
        with self.assertRaisesRegex(ValueError, "Missing ad-hoc signature.*GNEVIFYWidget"):
            ipa.package_ipa(self.app, self.web, self.output, ad_hoc=True)

    def test_altstore_package_keeps_signature_resources(self):
        self._add_signature_resources()
        ipa.package_ipa(self.app, self.web, self.output, ad_hoc=True)
        with zipfile.ZipFile(self.output) as archive:
            for rel in ("_CodeSignature", "PlugIns/GNEVIFYWidget.appex/_CodeSignature"):
                self.assertEqual(archive.read(f"Payload/GNEVIFY.app/{rel}/CodeResources"), b"signature fixture")

    def test_altstore_package_rejects_provisioned_widget(self):
        self._add_signature_resources()
        (self.widget / "embedded.mobileprovision").write_bytes(b"test")
        with self.assertRaisesRegex(ValueError, "signing or provisioning"):
            ipa.package_ipa(self.app, self.web, self.output, ad_hoc=True)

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
