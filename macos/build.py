#!/usr/bin/env python3
"""Package GNEVIFY as a universal, ad-hoc signed macOS disk image."""
import argparse
import base64
import binascii
import hashlib
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from urllib.parse import urlsplit


MACOS = Path(__file__).resolve().parent
IOS = MACOS.parent / "ios"
WEB_ASSETS = (
    "index.html", "style.css", "app.js", "engine.js", "provider-api.js", "updater.js",
    "import-api.js", "authorized-import.js", "visual-eq.js", "catalog.css", "hls.js", "hls.LICENSE.txt", "equalizer.js", "loudness.js",
    "SourceSans3-Regular.ttf", "SourceSans3-Semibold.ttf", "SourceSans3-OFL.txt",
    "logo.png", "wave.png",
)
EMPTY_PROVIDER = 'window.GnevifyPublicClient ??= "";\n'
ICON_SOURCE = IOS / "GNEVIFY/Assets.xcassets/AppIcon.appiconset/AppIcon.png"
REQUEST_SOURCE = IOS / "GNEVIFY/SoundCloudRequest.swift"
ARCHITECTURES = ("arm64", "x86_64")
SPARKLE_VERSION = "2.10.1"
SPARKLE_SHA256 = "1a856d2a9edb8e628de88121d7be04cf0e2167f8641650b78fca00b14244cf27"


def bundle_metadata(version=None, build_number=None, feed_url=None, public_key=None, *, local=False):
    with (MACOS / "Info.plist").open("rb") as info:
        metadata = plistlib.load(info)
    for value, key in ((version, "CFBundleShortVersionString"), (build_number, "CFBundleVersion")):
        if value is not None:
            pattern = r"(?:0|[1-9][0-9]{0,8})(?:\.(?:0|[1-9][0-9]{0,8})){2}" if key == "CFBundleShortVersionString" else r"[1-9][0-9]*(?:\.[0-9]+){0,2}"
            if not re.fullmatch(pattern, value):
                raise ValueError(f"Invalid {key}: expected a numeric version such as 1.2.3")
            metadata[key] = value
    if feed_url is None and public_key is None and not local:
        return metadata
    if not feed_url or not public_key:
        raise ValueError("Sparkle requires both an appcast URL and an Ed25519 public key")
    parsed = urlsplit(feed_url)
    # Deliberately no credentials, query tokens, fragments, or broad ATS exception.
    port = parsed.port  # Reject malformed or out-of-range ports even in HTTPS mode.
    if (not parsed.hostname or parsed.username is not None or parsed.query or parsed.fragment
            or not parsed.path or any(c.isspace() or ord(c) < 32 for c in feed_url)):
        raise ValueError("Invalid Sparkle appcast URL")
    if local:
        if parsed.scheme != "http" or parsed.hostname != "localhost" or not port:
            raise ValueError("Local Sparkle testing requires http://localhost:<port>/<appcast>")
        metadata["NSAppTransportSecurity"] = {"NSAllowsLocalNetworking": True}
        # Keep local update preferences/installation separate from the production bundle.
        metadata["CFBundleIdentifier"] += ".updatertest"
    elif parsed.scheme != "https":
        raise ValueError("Sparkle appcast URL must use HTTPS")
    try:
        key = base64.b64decode(public_key, validate=True)
    except binascii.Error as error:
        raise ValueError("Sparkle requires a base64-encoded Ed25519 public key") from error
    if len(key) != 32 or base64.b64encode(key).decode() != public_key:
        raise ValueError("Sparkle requires a base64-encoded 32-byte Ed25519 public key")
    metadata.update(SUFeedURL=feed_url, SUPublicEDKey=public_key, SUVerifyUpdateBeforeExtraction=True,
                    SUEnableAutomaticChecks=False, SUAllowsAutomaticUpdates=False, SUShowReleaseNotes=False)
    return metadata


def verify_sparkle_archive(archive):
    digest = hashlib.sha256()
    with archive.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(block)
    if digest.hexdigest() != SPARKLE_SHA256:
        raise ValueError(f"Sparkle {SPARKLE_VERSION} archive SHA-256 mismatch")


def embed_sparkle(archive, contents, work):
    verify_sparkle_archive(archive)
    unpacked = work / "sparkle"
    unpacked.mkdir()
    run("tar", "-xf", archive.resolve(), "-C", unpacked, "./Sparkle.framework", "./LICENSE")
    frameworks = contents / "Frameworks"
    frameworks.mkdir()
    framework = frameworks / "Sparkle.framework"
    shutil.copytree(unpacked / "Sparkle.framework", framework, symlinks=True)
    resources = contents / "Resources"
    shutil.copyfile(unpacked / "LICENSE", resources / "Sparkle-LICENSE.txt")
    current = framework / "Versions/Current"
    with (current / "Resources/Info.plist").open("rb") as info:
        if plistlib.load(info)["CFBundleShortVersionString"] != SPARKLE_VERSION:
            raise ValueError("Unexpected Sparkle framework version")
    for binary in ("Sparkle", "Autoupdate", "Updater.app/Contents/MacOS/Updater"):
        run("lipo", current / binary, "-verify_arch", *ARCHITECTURES)
    # This app is not sandboxed: XPC helpers are not used. Keep and sign the
    # actual installer and relaunch helpers before sealing the framework/app.
    (framework / "XPCServices").unlink(missing_ok=True)
    xpc = current / "XPCServices"
    if xpc.is_dir():
        shutil.rmtree(xpc)
    for code in (current / "Autoupdate", current / "Updater.app", framework):
        run("codesign", "--force", "--sign", "-", code)
    return frameworks


def run(*args):
    return subprocess.run(args, check=True)


def check_files(root, names):
    invalid = [name for name in names if not (root / name).is_file() or (root / name).is_symlink()]
    if invalid:
        raise ValueError(f"Missing or invalid inputs in {root}: {', '.join(invalid)}")


def provider_script(catalog_client):
    if not catalog_client:
        return EMPTY_PROVIDER
    if not re.fullmatch(r"[A-Za-z0-9]{32}", catalog_client):
        raise ValueError("Invalid catalog Client ID")
    return f'window.GnevifyPublicClient = "{catalog_client}";\n'


def stage_web(source, target, *, catalog_client=""):
    provider = provider_script(catalog_client)
    check_files(source, WEB_ASSETS)
    target.mkdir(parents=True)
    for name in WEB_ASSETS:
        shutil.copyfile(source / name, target / name)
    (target / "provider.js").write_text(provider, encoding="utf-8")


def vk_playlist_inputs(ios_sources):
    return ios_sources / "VKPublicPlaylist.swift", ios_sources / "VKPublicPlaylistDOM.js"


def stage_shell(resources, vk_dom):
    for script in (MACOS / "ShellBridge.js", MACOS / "UpdateNotice.js", vk_dom):
        shutil.copyfile(script, resources / script.name)


def make_icon(icon, resources, work):
    iconset = work / "GNEVIFY.iconset"
    iconset.mkdir()
    for size in (16, 32, 128, 256, 512):
        for scale in (1, 2):
            pixels = str(size * scale)
            suffix = "@2x" if scale == 2 else ""
            run("sips", "-z", pixels, pixels, icon, "--out", iconset / f"icon_{size}x{size}{suffix}.png")
    run("iconutil", "-c", "icns", "-o", resources / "GNEVIFY.icns", iconset)


def build(output, web_source, request_source, icon_source, metadata, sparkle_archive, catalog_client):
    output = output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(prefix="gnevify-", dir=output.parent) as temporary:
        work = Path(temporary)
        stage = work / "image"
        app = stage / "GNEVIFY.app"
        contents = app / "Contents"
        resources = contents / "Resources"
        executable = contents / "MacOS" / "GNEVIFY"
        executable.parent.mkdir(parents=True)
        stage_web(web_source, resources / "web", catalog_client=catalog_client)
        with (contents / "Info.plist").open("wb") as info:
            plistlib.dump(metadata, info)
        vk_swift, vk_dom = vk_playlist_inputs(request_source.parent)
        stage_shell(resources, vk_dom)
        make_icon(icon_source, resources, work)
        minimum = metadata["LSMinimumSystemVersion"]
        sparkle_flags = []
        if sparkle_archive is not None:
            frameworks = embed_sparkle(sparkle_archive, contents, work)
            sparkle_flags = ["-D", "GNEVIFY_SPARKLE", "-F", frameworks, "-framework", "Sparkle",
                             "-Xlinker", "-rpath", "-Xlinker", "@executable_path/../Frameworks"]
        binaries = []
        for arch in ARCHITECTURES:
            binary = work / f"GNEVIFY-{arch}"
            run("xcrun", "--sdk", "macosx", "swiftc", "-swift-version", "5", "-O", "-parse-as-library",
                "-target", f"{arch}-apple-macosx{minimum}", "-framework", "AppKit", "-framework", "WebKit",
                "-framework", "UniformTypeIdentifiers", MACOS / "App.swift", MACOS / "SmokeTest.swift",
                MACOS / "Updates.swift", request_source, vk_swift, *sparkle_flags, "-o", binary)
            binaries.append(binary)
        run("lipo", "-create", *binaries, "-output", executable)
        executable.chmod(0o755)
        run("lipo", executable, "-verify_arch", *ARCHITECTURES)
        run("codesign", "--force", "--sign", "-", app)
        run("codesign", "--verify", "--deep", "--strict", app)
        (stage / "Applications").symlink_to("/Applications", target_is_directory=True)
        image = work / "GNEVIFY.dmg"
        run("hdiutil", "create", "-srcfolder", stage, "-volname", "GNEVIFY", "-format", "UDZO", image)
        run("hdiutil", "verify", image)
        image.replace(output)
    print(f"Built {output}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="validate inputs on any OS")
    parser.add_argument("--web-source", type=Path, default=IOS / "web")
    parser.add_argument("--request-source", type=Path, default=REQUEST_SOURCE)
    parser.add_argument("--icon-source", type=Path, default=ICON_SOURCE)
    parser.add_argument("--output", type=Path, default=MACOS / "dist/GNEVIFY-macOS.dmg")
    parser.add_argument("--version", help="override CFBundleShortVersionString")
    parser.add_argument("--build-number", help="override CFBundleVersion (increase for each update)")
    parser.add_argument("--sparkle-archive", type=Path, help=f"official Sparkle-{SPARKLE_VERSION}.tar.xz")
    parser.add_argument("--sparkle-feed", help="HTTPS Sparkle appcast URL")
    parser.add_argument("--sparkle-public-key", help="base64 Ed25519 public key (never the private key)")
    parser.add_argument("--sparkle-local-test", action="store_true", help="isolated bundle ID with a localhost HTTP appcast")
    args = parser.parse_args()
    try:
        catalog_client = os.environ.get("GNEVIFY_SC_CLIENT_ID", "")
        provider_script(catalog_client)
        check_files(args.web_source, WEB_ASSETS)
        for path in (args.request_source, args.icon_source, *vk_playlist_inputs(args.request_source.parent)):
            check_files(path.parent, (path.name,))
        check_files(MACOS, ("Info.plist", "App.swift", "SmokeTest.swift", "ShellBridge.js", "Updates.swift", "UpdateNotice.js"))
        metadata = bundle_metadata(args.version, args.build_number, args.sparkle_feed,
                                   args.sparkle_public_key, local=args.sparkle_local_test)
        if (args.sparkle_archive is not None) != ("SUFeedURL" in metadata):
            raise ValueError("Supply --sparkle-archive, --sparkle-feed and --sparkle-public-key together")
        if args.sparkle_archive is not None:
            check_files(args.sparkle_archive.parent, (args.sparkle_archive.name,))
        if args.check:
            if args.sparkle_archive is not None:
                verify_sparkle_archive(args.sparkle_archive)
            print("macOS build inputs OK")
        elif sys.platform != "darwin":
            parser.error("building requires macOS with Xcode or the Xcode Command Line Tools")
        elif args.output.suffix.lower() != ".dmg":
            parser.error("--output must name a .dmg file")
        else:
            build(args.output, args.web_source, args.request_source, args.icon_source, metadata, args.sparkle_archive, catalog_client)
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"macOS build failed: {error}\n")


if __name__ == "__main__":
    main()
