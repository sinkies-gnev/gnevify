"""Check native media controls and uninterrupted playback on an unlocked emulator.

Start a playable track with at least 20 seconds left, then open the in-app full
player before running: python tests/android_media_shade.py [--adb PATH].
"""
import argparse
import os
from pathlib import Path
import re
import subprocess
import time
import xml.etree.ElementTree as ET


PACKAGE = "com.gnevify.app"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sdk = Path(os.environ.get("LOCALAPPDATA", "")) / "GnevifyAndroidBuild/sdk"
    parser.add_argument("--adb", default=sdk / "platform-tools/adb.exe")
    parser.add_argument("--serial", default="emulator-5554")
    args = parser.parse_args()

    def adb(*command):
        return subprocess.check_output([args.adb, "-s", args.serial, *command],
                                       encoding="utf-8", timeout=30)

    def statusbar(command):
        adb("shell", "cmd", "statusbar", command)

    def nodes():
        adb("shell", "uiautomator", "dump", "/data/local/tmp/gnevify-media-test.xml")
        return list(ET.fromstring(adb("exec-out", "cat", "/data/local/tmp/gnevify-media-test.xml")).iter("node"))

    def full_player():
        fields = {n.get("resource-id"): n.get("text") for n in nodes() if n.get("package") == PACKAGE}
        assert fields.get("now-title") and fields.get("now-elapsed"), "Open the in-app full player first"
        elapsed = 0
        for part in fields["now-elapsed"].split(":"):
            elapsed = 60 * elapsed + int(part)
        return fields["now-title"], elapsed

    statusbar("collapse")
    title, before = full_player()
    try:
        statusbar("expand-settings")
        time.sleep(6)
        window = adb("shell", "dumpsys", "window")
        session = adb("shell", "dumpsys", "media_session")
        systemui = adb("shell", "dumpsys", "activity", "service",
                       "com.android.systemui/.SystemUIService")
    finally:
        statusbar("collapse")
        time.sleep(0.8)
    current_title, after = full_player()
    assert current_title == title and after - before >= 5, f"Track stopped or changed: {before}s -> {after}s"
    print(f"PASS: same track advanced from {before}s to {after}s across expanded Quick Settings")
    assert re.search(r"package=com\.gnevify\.app\b", session), "GNEVIFY has no platform media session"
    assert re.search(r"mCurrentFocus=.*NotificationShade", window), "SystemUI shade did not open"
    assert f"mMediaNotificationKey=0|{PACKAGE}|" in systemui, "SystemUI has no active GNEVIFY media card"
    assert any(title in line for line in systemui.splitlines() if "mMediaMetadata=" in line), (
        "SystemUI media card has stale metadata"
    )
    print("PASS: GNEVIFY platform media session and live track title in SystemUI")


if __name__ == "__main__":
    main()
