#!/usr/bin/env python3
"""Build a device .app with Xcode and package it without developer signing."""

import argparse
import os
from pathlib import Path
import plistlib
import stat
import struct
import subprocess
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parent
APP_NAME = "GNEVIFY"
WEB_ENTRY = "index.html"
FIXED_TIMESTAMP = (1980, 1, 1, 0, 0, 0)


def regular_files(root):
    def fail(error):
        raise error

    files = []
    for directory, dirs, names in os.walk(root, onerror=fail):
        for name in dirs + names:
            path = Path(directory) / name
            if path.is_symlink():
                raise ValueError(f"Symbolic links are not supported: {path}")
        for name in names:
            path = Path(directory) / name
            if not path.is_file():
                raise ValueError(f"Not a regular file: {path}")
            if name != ".DS_Store":
                files.append(path.relative_to(root))
    return sorted(files, key=lambda path: path.as_posix())



def validate_web(web):
    entry = web / WEB_ENTRY
    if web.is_symlink() or not entry.is_file() or not entry.stat().st_size:
        raise ValueError("Missing or empty web/index.html. Put the shared web build in web/.")
    return regular_files(web)


def files_match(left, right):
    if not right.is_file() or left.stat().st_size != right.stat().st_size:
        return False
    with left.open("rb") as source, right.open("rb") as bundled:
        while chunk := source.read(1024 * 1024):
            if chunk != bundled.read(len(chunk)):
                return False
    return True


def package_ipa(app, web, output):
    files = regular_files(app)
    with (app / "Info.plist").open("rb") as handle:
        info = plistlib.load(handle)
    if info.get("CFBundleSupportedPlatforms") != ["iPhoneOS"] or info.get("CFBundlePackageType") != "APPL":
        raise ValueError("Expected an iPhoneOS application, not a simulator build.")
    if info.get("CFBundleExecutable") != APP_NAME:
        raise ValueError(f"Expected CFBundleExecutable {APP_NAME}.")
    with (app / APP_NAME).open("rb") as executable:
        if executable.read(8) != struct.pack("<II", 0xFEEDFACF, 0x0100000C):
            raise ValueError("Expected a thin arm64 Mach-O executable.")
    if (app / "_CodeSignature").exists() or (app / "embedded.mobileprovision").exists():
        raise ValueError("The app bundle unexpectedly contains signing or provisioning files.")
    for rel in validate_web(web):
        bundled = Path("web") / rel
        if not files_match(web / rel, app / bundled):
            raise ValueError(f"App is missing or changed bundled asset {bundled.as_posix()}.")

    # Explicit timestamps, order and permissions make this step deterministic for
    # identical input bytes with the same Python/zlib toolchain.
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        archive_path = Path(tmp) / output.name
        with zipfile.ZipFile(archive_path, "w", compression=zipfile.ZIP_DEFLATED) as archive:
            for rel in files:
                entry = zipfile.ZipInfo(f"Payload/{APP_NAME}.app/{rel.as_posix()}", FIXED_TIMESTAMP)
                entry.create_system = 3  # UNIX permission semantics on every host
                mode = (app / rel).stat().st_mode
                executable = rel == Path(APP_NAME) or (os.name == "posix" and mode & stat.S_IXUSR)
                entry.external_attr = (stat.S_IFREG | (0o755 if executable else 0o644)) << 16
                entry.compress_type = zipfile.ZIP_DEFLATED
                with (app / rel).open("rb") as source, archive.open(entry, "w") as dest:
                    while chunk := source.read(1024 * 1024):
                        dest.write(chunk)
        with zipfile.ZipFile(archive_path) as archive:
            failed = archive.testzip()
            if failed:
                raise ValueError(f"IPA ZIP integrity check failed: {failed}")
        archive_path.replace(output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="validate the web input only (any OS)")
    args = parser.parse_args()
    web = ROOT / "web"
    try:
        if args.check:
            print(f"Web input OK: {len(validate_web(web))} files.")
            return 0
        if sys.platform != "darwin":
            raise ValueError("Building the iOS executable requires macOS with full Xcode and the iPhoneOS SDK.")
        validate_web(web)
        probe = subprocess.run(["/usr/bin/xcrun", "--sdk", "iphoneos", "--show-sdk-path"], check=False)
        if probe.returncode:
            raise ValueError("iPhoneOS SDK unavailable. Select full Xcode and complete its first-launch setup.")
        output = ROOT / "dist" / f"{APP_NAME}-unsigned.ipa"
        with tempfile.TemporaryDirectory(prefix=".ios-build-", dir=ROOT) as derived:
            products = Path(derived) / "Products"
            subprocess.run([
                "/usr/bin/xcodebuild", "-project", str(ROOT / "GNEVIFY.xcodeproj"),
                "-scheme", APP_NAME, "-configuration", "Release", "-sdk", "iphoneos",
                "-destination", "generic/platform=iOS", "-derivedDataPath", derived,
                f"CONFIGURATION_BUILD_DIR={products}", "ARCHS=arm64", "ONLY_ACTIVE_ARCH=NO",
                "CODE_SIGNING_ALLOWED=NO", "CODE_SIGNING_REQUIRED=NO", "CODE_SIGN_IDENTITY=",
                "OTHER_LDFLAGS=$(inherited) -Wl,-no_adhoc_codesign",
                "DEVELOPMENT_TEAM=", "PROVISIONING_PROFILE_SPECIFIER=", "build",
            ], cwd=ROOT, check=True)
            package_ipa(products / f"{APP_NAME}.app", web, output)
        print(f"Unsigned IPA: {output}")
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"Build error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
