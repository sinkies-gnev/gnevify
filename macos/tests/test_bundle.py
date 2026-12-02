import plistlib
from pathlib import Path
import tempfile
import unittest

import build


class BundleTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.source = self.root / "shared"
        self.source.mkdir()
        for name in build.WEB_ASSETS:
            (self.source / name).write_bytes(name.encode())
        (self.source / "provider.js").write_text("window.GnevifyPublicClient='LOCAL_ONLY';")
        (self.source / ".env").write_text("LOCAL_ONLY")
        self.target = self.root / "Resources" / "web"

    def test_only_shared_assets_are_bundled_and_provider_credentials_are_not_copied(self):
        build.stage_web(self.source, self.target)
        self.assertEqual({f.name for f in self.target.iterdir()}, set(build.WEB_ASSETS) | {"provider.js"})
        for name in build.WEB_ASSETS:
            self.assertEqual((self.target / name).read_bytes(), (self.source / name).read_bytes())
        self.assertNotIn("LOCAL_ONLY", (self.target / "provider.js").read_text())

    def test_explicit_release_client_is_validated_and_bundled(self):
        client = "A" * 32
        with self.assertRaisesRegex(ValueError, "Client ID"):
            build.stage_web(self.source, self.target, catalog_client="bad")
        self.assertFalse(self.target.exists())
        build.stage_web(self.source, self.target, catalog_client=client)
        self.assertEqual((self.target / "provider.js").read_text(),
                         f'window.GnevifyPublicClient = "{client}";\n')
        self.assertNotIn("LOCAL_ONLY", (self.target / "provider.js").read_text())

    def test_staging_rejects_missing_assets(self):
        (self.source / "index.html").unlink()
        with self.assertRaisesRegex(ValueError, "index.html"):
            build.stage_web(self.source, self.target)
        self.assertFalse(self.target.exists())

    def test_bundle_metadata_describes_a_macos_application(self):
        with (build.MACOS / "Info.plist").open("rb") as file:
            metadata = plistlib.load(file)
        self.assertEqual(metadata["CFBundleExecutable"], "GNEVIFY")
        self.assertEqual(metadata["CFBundlePackageType"], "APPL")
        self.assertEqual(metadata["CFBundleIconFile"], "GNEVIFY")
        self.assertEqual(metadata["LSMinimumSystemVersion"], "13.0")
        self.assertNotIn("NSAppTransportSecurity", metadata)


if __name__ == "__main__":
    unittest.main()
