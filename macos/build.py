#!/usr/bin/env python3
"""Package GNEVIFY as a universal, ad-hoc signed macOS disk image."""
import argparse
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory


MACOS = Path(__file__).resolve().parent
IOS = MACOS.parent / "ios"
WEB_ASSETS = (
    "index.html", "style.css", "app.js", "engine.js", "provider-api.js",
    "import-api.js", "authorized-import.js", "visual-eq.js", "catalog.css", "hls.js", "hls.LICENSE.txt", "equalizer.js", "loudness.js",
    "SourceSans3-Regular.ttf", "SourceSans3-Semibold.ttf", "SourceSans3-OFL.txt",
    "logo.png", "wave.png",
)
EMPTY_PROVIDER = 'window.GnevifyPublicClient ??= "";\n'
ICON_SOURCE = IOS / "GNEVIFY/Assets.xcassets/AppIcon.appiconset/AppIcon.png"
REQUEST_SOURCE = IOS / "GNEVIFY/SoundCloudRequest.swift"
ARCHITECTURES = ("arm64", "x86_64")


def run(*args):
    return subprocess.run(args, check=True)


def check_files(root, names):
    invalid = [name for name in names if not (root / name).is_file() or (root / name).is_symlink()]
    if invalid:
        raise ValueError(f"Missing or invalid inputs in {root}: {', '.join(invalid)}")


def stage_web(source, target):
    check_files(source, WEB_ASSETS)
    target.mkdir(parents=True)
    for name in WEB_ASSETS:
        shutil.copyfile(source / name, target / name)
    # A developer's configured provider.js must never enter the public app bundle.
    (target / "provider.js").write_text(EMPTY_PROVIDER, encoding="utf-8")


def make_icon(icon, resources, work):
    iconset = work / "GNEVIFY.iconset"
    iconset.mkdir()
    for size in (16, 32, 128, 256, 512):
        for scale in (1, 2):
            pixels = str(size * scale)
            suffix = "@2x" if scale == 2 else ""
            run("sips", "-z", pixels, pixels, icon, "--out", iconset / f"icon_{size}x{size}{suffix}.png")
    run("iconutil", "-c", "icns", "-o", resources / "GNEVIFY.icns", iconset)


def build(output, web_source, request_source, icon_source):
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
        stage_web(web_source, resources / "web")
        shutil.copyfile(MACOS / "Info.plist", contents / "Info.plist")
        shutil.copyfile(MACOS / "ShellBridge.js", resources / "ShellBridge.js")
        make_icon(icon_source, resources, work)
        with (contents / "Info.plist").open("rb") as info:
            minimum = plistlib.load(info)["LSMinimumSystemVersion"]
        binaries = []
        for arch in ARCHITECTURES:
            binary = work / f"GNEVIFY-{arch}"
            run("xcrun", "--sdk", "macosx", "swiftc", "-swift-version", "5", "-O", "-parse-as-library",
                "-target", f"{arch}-apple-macosx{minimum}", "-framework", "AppKit", "-framework", "WebKit",
                "-framework", "UniformTypeIdentifiers", MACOS / "App.swift", MACOS / "SmokeTest.swift",
                request_source, "-o", binary)
            binaries.append(binary)
        run("lipo", "-create", *binaries, "-output", executable)
        executable.chmod(0o755)
        run("lipo", "-verify_arch", *ARCHITECTURES, executable)
        run("codesign", "--force", "--sign", "-", app)
        run("codesign", "--verify", "--strict", app)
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
    args = parser.parse_args()
    try:
        check_files(args.web_source, WEB_ASSETS)
        for path in (args.request_source, args.icon_source):
            check_files(path.parent, (path.name,))
        check_files(MACOS, ("Info.plist", "App.swift", "SmokeTest.swift", "ShellBridge.js"))
        with (MACOS / "Info.plist").open("rb") as info:
            plistlib.load(info)
        if args.check:
            print("macOS build inputs OK")
        elif sys.platform != "darwin":
            parser.error("building requires macOS with Xcode or the Xcode Command Line Tools")
        elif args.output.suffix.lower() != ".dmg":
            parser.error("--output must name a .dmg file")
        else:
            build(args.output, args.web_source, args.request_source, args.icon_source)
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"macOS build failed: {error}\n")


if __name__ == "__main__":
    main()
