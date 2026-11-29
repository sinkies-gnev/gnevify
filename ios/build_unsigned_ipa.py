#!/usr/bin/env python3
"""Build a device IPA without developer credentials; optionally seed AltStore entitlements."""

import argparse
import os
from pathlib import Path
import plistlib
import re
import stat
import struct
import subprocess
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parent
APP_NAME = "GNEVIFY"
WIDGET_NAME = "GNEVIFYWidget"
WIDGET_PATH = Path("PlugIns") / f"{WIDGET_NAME}.appex"
WIDGET_POINT = "com.apple.widgetkit-extension"
GROUP_ENTITLEMENT = "com.apple.security.application-groups"
GROUP_INFO_KEY = "GnevifyWidgetAppGroup"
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


def validate_device_bundle(bundle, name, package_type, ad_hoc):
    with (bundle / "Info.plist").open("rb") as handle:
        info = plistlib.load(handle)
    if info.get("CFBundleSupportedPlatforms") != ["iPhoneOS"] or info.get("CFBundlePackageType") != package_type:
        raise ValueError(f"Expected an iPhoneOS {package_type} bundle: {bundle.name}.")
    if info.get("CFBundleExecutable") != name:
        raise ValueError(f"Expected CFBundleExecutable {name}.")
    with (bundle / name).open("rb") as executable:
        if executable.read(8) != struct.pack("<II", 0xFEEDFACF, 0x0100000C):
            raise ValueError(f"Expected a thin arm64 Mach-O executable in {bundle.name}.")
    if (bundle / "embedded.mobileprovision").exists() or (not ad_hoc and (bundle / "_CodeSignature").exists()):
        raise ValueError(f"Unexpected signing or provisioning files in {bundle.name}.")
    if ad_hoc and not (bundle / "_CodeSignature" / "CodeResources").is_file():
        raise ValueError(f"Missing ad-hoc signature resources in {bundle.name}.")
    return info


def validate_app(app, *, ad_hoc=False):
    app_info = validate_device_bundle(app, APP_NAME, "APPL", ad_hoc)
    widget = app / WIDGET_PATH
    if not widget.is_dir():
        raise ValueError(f"Missing embedded {WIDGET_PATH.as_posix()}.")
    if set((app / "PlugIns").iterdir()) != {widget}:
        raise ValueError("Expected exactly one embedded plug-in: GNEVIFYWidget.appex.")
    widget_info = validate_device_bundle(widget, WIDGET_NAME, "XPC!", ad_hoc)
    host_id = app_info.get("CFBundleIdentifier")
    if not host_id or widget_info.get("CFBundleIdentifier") != f"{host_id}.widget":
        raise ValueError("Widget bundle identifier must be the app identifier plus .widget.")
    for key in ("CFBundleShortVersionString", "CFBundleVersion"):
        if not app_info.get(key) or app_info[key] != widget_info.get(key):
            raise ValueError(f"Widget {key} must match the app.")
    if widget_info.get("NSExtension", {}).get("NSExtensionPointIdentifier") != WIDGET_POINT:
        raise ValueError("Embedded extension is not a WidgetKit extension.")
    group = app_info.get(GROUP_INFO_KEY)
    if (not isinstance(group, str) or not re.fullmatch(r"group(?:\.[A-Za-z0-9-]+)+", group)
            or group != widget_info.get(GROUP_INFO_KEY)):
        raise ValueError("App and widget must declare the same App Group in their Info.plists.")
    return group


def resolved_altstore_entitlements(app, group):
    source = ROOT / "GNEVIFY" / "WidgetAppGroup.entitlements"
    with source.open("rb") as handle:
        entitlements = plistlib.load(handle)
    def resolve(value):
        if isinstance(value, str):
            return value.replace("$(GNEVIFY_APP_GROUP)", group)
        if isinstance(value, list):
            return [resolve(item) for item in value]
        if isinstance(value, dict):
            return {key: resolve(item) for key, item in value.items()}
        return value
    expected = resolve(entitlements)
    if expected != {GROUP_ENTITLEMENT: [group]}:
        raise ValueError("Signing entitlement did not resolve to the built App Group.")
    return expected


def seed_altstore_entitlements(app):
    group = validate_app(app)
    # Xcode expands this source token, but standalone codesign does not. Resolve it
    # from the verified built Info.plists before creating the temporary plist.
    expected = resolved_altstore_entitlements(app, group)
    codesign = "/usr/bin/codesign"
    # Sign inside out. A dash is a local ad-hoc signature, not a developer identity.
    with tempfile.TemporaryDirectory(dir=app.parent) as scratch:
        entitlements = Path(scratch) / "WidgetAppGroup.entitlements"
        entitlements.write_bytes(plistlib.dumps(expected))
        for bundle in (app / WIDGET_PATH, app):
            subprocess.run([codesign, "--force", "--sign", "-", "--timestamp=none",
                            "--entitlements", str(entitlements), str(bundle)], check=True)
    subprocess.run([codesign, "--verify", "--deep", "--strict", str(app)], check=True)
    for bundle in (app / WIDGET_PATH, app):
        signed = subprocess.run([codesign, "-d", "--entitlements", "-", "--xml", str(bundle)],
                                check=True, stdout=subprocess.PIPE).stdout
        if plistlib.loads(signed) != expected:
            raise ValueError(f"Unexpected code-signing entitlements in {bundle.name}.")
        print(f"Verified {bundle.name} code-signature XML entitlements: {GROUP_ENTITLEMENT} = {group}")


def package_ipa(app, web, output, *, ad_hoc=False):
    files = regular_files(app)
    validate_app(app, ad_hoc=ad_hoc)
    executable_paths = {Path(APP_NAME), WIDGET_PATH / WIDGET_NAME}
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
                executable = rel in executable_paths or (os.name == "posix" and mode & stat.S_IXUSR)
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
    parser.add_argument("--altstore", action="store_true",
                        help="also write an ad-hoc IPA with App Group entitlements for AltStore Classic")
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
            app = products / f"{APP_NAME}.app"
            package_ipa(app, web, output)
            print(f"Unsigned IPA: {output}")
            if args.altstore:
                altstore_output = output.with_name(f"{APP_NAME}-AltStore.ipa")
                seed_altstore_entitlements(app)
                package_ipa(app, web, altstore_output, ad_hoc=True)
                print(f"Ad-hoc IPA for AltStore re-signing: {altstore_output}")
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"Build error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
