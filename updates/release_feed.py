#!/usr/bin/env python3
"""Generate and verify GNEVIFY's release feeds; never publish to GitHub."""

import argparse
import hashlib
import http.client
import io
import json
import os
import plistlib
import re
import struct
import sys
import tempfile
import time
import zipfile
import zlib
from datetime import datetime
from pathlib import Path
from urllib.error import URLError
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, ProxyHandler, Request, build_opener
from xml.parsers.expat import ExpatError

REPO = 'sinkies-gnev/gnevify'
GITHUB = f'https://github.com/{REPO}'
RAW = f'https://raw.githubusercontent.com/{REPO}/main'
ICON = f'{RAW}/ios/web/logo.png'
API = f'https://api.github.com/repos/{REPO}/releases/tags'
DL = f'{GITHUB}/releases/download/'
ASSETS = {
    'windows': 'gnevify-windows.exe',
    'android': 'GNEVIFY-android.apk',
    'ios': 'GNEVIFY-AltStore.ipa',
    'macos': 'GNEVIFY-macOS.dmg',
}
TAG = re.compile(r'updates-v[1-9][0-9]{0,8}')
NUM = r'(?:0|[1-9][0-9]{0,8})'
VERSION = re.compile(rf'{NUM}\.{NUM}\.{NUM}')
BUILD = re.compile(rf'[1-9][0-9]{{0,8}}(?:\.{NUM}){{0,2}}')
OS_VERSION = re.compile(rf'{NUM}\.{NUM}(?:\.{NUM})?')
SHA256 = re.compile(r'[a-f0-9]{64}')
PUBLISHED = re.compile(r'[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z')
ROOT = Path(__file__).resolve().parent
MAX_JSON = 1024 * 1024
MAX_ASSET = 512 * 1024 * 1024
MAX_IPA = 64 * 1024 * 1024
MAX_PLIST = 256 * 1024
MAX_EXECUTABLE = 32 * 1024 * 1024
BLOCK = 128 * 1024
SOCKET_TIMEOUT = 15
TRANSFER_TIMEOUT = 180
BUNDLE = 'com.gnevify.ios'
GROUP = 'com.apple.security.application-groups'
APP = 'Payload/GNEVIFY.app/'
WIDGET = APP + 'PlugIns/GNEVIFYWidget.appex/'


class FeedError(ValueError):
    """Inputs, live release or local outputs do not satisfy the feed policy."""


def require(condition, reason):
    if not condition:
        raise FeedError(reason)


def matches(pattern, value):
    return isinstance(value, str) and pattern.fullmatch(value) is not None


def encode(value):
    return (json.dumps(value, indent=2, ensure_ascii=False, allow_nan=False) + '\n').encode('utf-8')


def decode(data):
    def unique(pairs):
        result = {}
        for key, value in pairs:
            require(key not in result, 'duplicate JSON key')
            result[key] = value
        return result

    def bad_constant(_value):
        raise FeedError('non-standard JSON constant')

    try:
        return json.loads(data.decode('utf-8'), object_pairs_hook=unique, parse_constant=bad_constant)
    except (UnicodeError, json.JSONDecodeError, RecursionError) as exc:
        raise FeedError('invalid UTF-8 JSON') from exc


def read_local(path):
    with path.open('rb') as stream:
        data = stream.read(MAX_JSON + 1)
    require(len(data) <= MAX_JSON, f'{path.name}: JSON too large')
    return data


class ReleaseRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        target = urlsplit(newurl)
        require(req.full_url.startswith(DL) and target.scheme == 'https'
                and target.netloc == 'release-assets.githubusercontent.com'
                and target.path.startswith('/github-production-release-asset/')
                and not target.fragment and '\\' not in newurl
                and all(32 < ord(char) < 127 for char in newurl),
                'unexpected GitHub redirect')
        return super().redirect_request(req, fp, code, msg, headers, newurl)


# No credentials, cookies, proxies/netrc, configurable hosts, or API redirects.
OPENER = build_opener(ProxyHandler({}), ReleaseRedirect())


def request(url, limit, *, api=False, expected_size=None, keep=True):
    headers = {'User-Agent': 'GNEVIFY-release-feed/1', 'Accept-Encoding': 'identity'}
    if api:
        headers.update({'Accept': 'application/vnd.github+json', 'X-GitHub-Api-Version': '2022-11-28'})
    digest = hashlib.sha256()
    out = bytearray()
    total = 0
    deadline = time.monotonic() + TRANSFER_TIMEOUT
    with OPENER.open(Request(url, headers=headers, method='GET'), timeout=SOCKET_TIMEOUT) as response:
        require(response.status == 200, 'expected HTTP 200')
        require(response.headers.get('Content-Encoding', 'identity').lower() == 'identity',
                'unexpected HTTP content encoding')
        content_length = response.headers.get('Content-Length')
        if content_length is not None:
            require(re.fullmatch(r'[0-9]{1,12}', content_length) is not None
                    and int(content_length) <= limit
                    and (expected_size is None or int(content_length) == expected_size), 'HTTP size mismatch')
        while True:
            require(time.monotonic() < deadline, 'transfer deadline exceeded')
            block = response.read1(min(BLOCK, limit - total + 1))
            if not block:
                break
            total += len(block)
            require(total <= limit, 'download exceeds expected size')
            digest.update(block)
            if keep:
                out.extend(block)
    require(expected_size is None or total == expected_size, 'download size mismatch')
    return bytes(out), digest.hexdigest()


def validate_plan(plan):
    require(isinstance(plan, dict) and plan.keys() == ASSETS.keys(),
            'plan must contain exactly windows, android, ios and macos')
    for platform, row in plan.items():
        keys = {'version', 'tag', 'notes', 'sha256'}
        if platform == 'ios':
            keys |= {'buildVersion', 'minOSVersion'}
        require(isinstance(row, dict) and row.keys() == keys, f'{platform}: unexpected plan fields')
        require(matches(VERSION, row['version']), f'{platform}: expected a numeric x.y.z version')
        require(matches(TAG, row['tag']), f'{platform}: expected an explicit updates-vN tag')
        require(matches(SHA256, row['sha256']), f'{platform}: expected a reviewed lowercase SHA-256')
        notes = row['notes']
        require(isinstance(notes, str) and len(notes) <= 2000 and all(
            char in '\n\t' or (char.isprintable() and char not in '<>') for char in notes),
            f'{platform}: expected plain-text notes (at most 2000 characters, no HTML)')
        if platform == 'ios':
            require(matches(BUILD, row['buildVersion']), 'ios: invalid buildVersion')
            require(matches(OS_VERSION, row['minOSVersion']), 'ios: invalid minOSVersion')


def release_for(tag):
    try:
        raw, _ = request(f'{API}/{tag}', MAX_JSON, api=True)
        release = decode(raw)
        require(isinstance(release, dict) and release.get('tag_name') == tag
                and release.get('draft') is False and release.get('prerelease') is False
                and release.get('immutable') is True, 'expected a published stable immutable release at the exact tag')
        when = release.get('published_at')
        require(matches(PUBLISHED, when), 'missing or invalid publication timestamp')
        published = datetime.strptime(when, '%Y-%m-%dT%H:%M:%SZ').date().isoformat()
        assets = release.get('assets')
        require(isinstance(assets, list) and all(isinstance(asset, dict) for asset in assets),
                'invalid release assets')
        return published, assets
    except (ValueError, OSError, URLError, http.client.HTTPException) as exc:
        raise FeedError(f'{tag}: {safe_reason(exc)}') from exc


def select_asset(platform, row, assets):
    name = ASSETS[platform]
    url = f'{DL}{row["tag"]}/{name}'
    candidates = [asset for asset in assets if isinstance(asset.get('name'), str)
                  and asset['name'].casefold() == name.casefold()]
    require(len(candidates) == 1, f'{platform}: expected a unique {name} release asset')
    asset, = candidates
    require(asset['name'] == name and asset.get('browser_download_url') == url
            and asset.get('state') == 'uploaded', f'{platform}: unexpected asset name, URL or state')
    size = asset.get('size')
    require(type(size) is int and 0 < size <= (MAX_IPA if platform == 'ios' else MAX_ASSET),
            f'{platform}: invalid asset size')
    require(asset.get('digest') == 'sha256:' + row['sha256'],
            f'{platform}: GitHub SHA-256 does not match the reviewed digest')
    return url, size


def embedded_entitlements(data):
    """Read XML entitlements of the project's thin ARM64 Mach-O without executing it."""
    require(len(data) >= 32, 'truncated Mach-O')
    magic, cpu, _, kind, commands, cmdsize, _, _ = struct.unpack_from('<8I', data)
    require((magic, cpu, kind) == (0xfeedfacf, 0x100000c, 2) and 0 < commands <= 8192
            and 32 + cmdsize <= len(data), 'expected a thin ARM64 Mach-O executable')
    pos, end, signatures = 32, 32 + cmdsize, []
    for _ in range(commands):
        require(pos + 8 <= end, 'truncated Mach-O command')
        cmd, length = struct.unpack_from('<2I', data, pos)
        require(length >= 8 and length % 8 == 0 and pos + length <= end, 'invalid Mach-O command size')
        if cmd == 0x1d:  # LC_CODE_SIGNATURE
            require(length == 16, 'invalid signature command')
            signatures.append(struct.unpack_from('<2I', data, pos + 8))
        pos += length
    require(pos == end and len(signatures) == 1, 'expected one embedded code signature')
    offset, size = signatures[0]
    require(end <= offset and 12 <= size <= len(data) - offset, 'invalid code-signature range')
    magic, length, count = struct.unpack_from('>3I', data, offset)
    index_end = 12 + 8 * count
    require(magic == 0xfade0cc0 and 0 < count <= 128 and index_end <= length <= size,
            'invalid signature superblob')
    slots = [struct.unpack_from('>2I', data, offset + i) for i in range(12, index_end, 8)]
    xml = [pos for kind, pos in slots if kind == 5]  # CSSLOT_ENTITLEMENTS
    require(len(xml) == 1, 'expected one embedded XML entitlement blob')
    pos, = xml
    require(index_end <= pos <= length - 8, 'invalid entitlement offset')
    magic, size = struct.unpack_from('>2I', data, offset + pos)
    require(magic == 0xfade7171 and 8 < size <= min(MAX_PLIST, length - pos), 'invalid entitlement range')
    return plistlib.loads(data[offset + pos + 8:offset + pos + size], fmt=plistlib.FMT_XML)


def verify_ipa(data, row):
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        entries = archive.infolist()
        names = {item.filename for item in entries}
        require(len(entries) <= 4096 and len(names) == len(entries), 'bad or duplicate IPA entries')
        paths = {}
        bundles = set()
        for item in entries:
            name = item.filename
            parts = name.removesuffix('/').split('/')
            mode = (item.external_attr >> 16) & 0o170000
            require('\\' not in name and '\x00' not in item.orig_filename and ':' not in name
                    and not any(part in ('', '.', '..') for part in parts)
                    and mode in (0, 0o040000 if item.is_dir() else 0o100000)
                    and (name == 'Payload/' or name.startswith(APP)), 'unexpected IPA path or entry type')
            for i, part in enumerate(parts, 1):
                prefix = '/'.join(parts[:i])
                require(paths.setdefault(prefix.casefold(), prefix) == prefix, 'ambiguous case in IPA entries')
                if part.lower().endswith(('.app', '.appex')):
                    bundles.add(prefix)
                if i < len(parts):
                    require(prefix not in names, 'IPA file shadows a directory')
        require(bundles == {APP.rstrip('/'), WIDGET.rstrip('/')},
                'expected only GNEVIFY.app and its WidgetKit extension')
        for folder, bundle_id, executable in ((APP, BUNDLE, 'GNEVIFY'), (WIDGET, BUNDLE + '.widget', 'GNEVIFYWidget')):
            meta = plistlib.loads(read_member(archive, folder + 'Info.plist', MAX_PLIST))
            require(isinstance(meta, dict) and meta.get('CFBundleIdentifier') == bundle_id
                    and meta.get('CFBundleExecutable') == executable, 'unexpected bundle or executable identity')
            require(meta.get('CFBundleShortVersionString') == row['version']
                    and meta.get('CFBundleVersion') == row['buildVersion'], 'version/build does not match the plan')
            require(meta.get('MinimumOSVersion') == row['minOSVersion'], 'minimum iOS version does not match the plan')
            require(not any(re.fullmatch(r'NS.*UsageDescription.*', key) for key in meta),
                    'unexpected privacy permission; review the source permission policy')
            if folder == WIDGET:
                extension = meta.get('NSExtension')
                require(isinstance(extension, dict) and extension.get('NSExtensionPointIdentifier') ==
                        'com.apple.widgetkit-extension', 'expected a WidgetKit extension')
            requests = embedded_entitlements(read_member(archive, folder + executable, MAX_EXECUTABLE))
            require(requests == {GROUP: [f'group.{BUNDLE}']},
                    'unexpected entitlement request; both targets must request only the GNEVIFY App Group')


def read_member(archive, name, limit):
    info = archive.getinfo(name)
    require(0 < info.file_size <= limit and info.compress_type in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED),
            f'invalid IPA member size or compression: {name}')
    return archive.read(info)


def make_source(versions=()):
    apps = []
    if versions:
        apps.append({
            'name': 'GNEVIFY', 'bundleIdentifier': BUNDLE, 'developerName': 'sinkies-gnev',
            'localizedDescription': 'GNEVIFY music player for iPhone.', 'iconURL': ICON,
            'versions': list(versions), 'appPermissions': {'entitlements': [GROUP], 'privacy': {}},
        })
    return {
        'name': 'GNEVIFY', 'identifier': 'com.gnevify.altstore', 'website': GITHUB,
        'iconURL': ICON, 'apps': apps, 'news': [],
    }


def safe_reason(exc):
    # Don't log HTTP URLs, signed storage queries, raw server content, or request headers.
    if isinstance(exc, URLError):
        status = getattr(exc, 'code', None)
        return f'HTTP {status}' if status is not None else 'network or TLS request failed'
    if isinstance(exc, FeedError):
        return str(exc)
    return type(exc).__name__


def build(plan):
    validate_plan(plan)
    releases = {}
    selected = {}
    for platform in ASSETS:
        row = plan[platform]
        tag = row['tag']
        if tag not in releases:
            releases[tag] = release_for(tag)
        published, assets = releases[tag]
        url, size = select_asset(platform, row, assets)
        selected[platform] = url, size, published

    stable = {'schema': 1}
    for platform, (url, size, published) in selected.items():
        row = plan[platform]
        try:
            data, digest = request(url, size, expected_size=size, keep=platform == 'ios')
            require(digest == row['sha256'], 'download SHA-256 mismatch')
            if platform == 'ios':
                verify_ipa(data, row)
                ios_version = {
                    'version': row['version'], 'buildVersion': row['buildVersion'], 'date': published,
                    'localizedDescription': row['notes'], 'downloadURL': url, 'size': size,
                    'sha256': digest, 'minOSVersion': row['minOSVersion'],
                }
        except (ValueError, OSError, URLError, http.client.HTTPException, zipfile.BadZipFile, KeyError,
                RuntimeError, struct.error, plistlib.InvalidFileException, ExpatError, zlib.error) as exc:
            raise FeedError(f'{platform}: {safe_reason(exc)}') from exc
        stable[platform] = {'version': row['version'], 'url': url, 'notes': row['notes']}
    return stable, make_source([ios_version])



def version_tuple(version, pattern=VERSION):
    require(matches(pattern, version), 'existing output has an invalid version')
    parts = tuple(map(int, version.split('.')))
    return parts + (0,) * (3 - len(parts))


def old_output(root, name):
    path = root / name
    require(not path.is_symlink(), f'{name}: refusing symbolic link')
    if not path.exists():
        return None
    require(path.is_file(), f'{name}: expected a regular file')
    value = decode(read_local(path))
    require(isinstance(value, dict), f'{name}: expected a JSON object')
    return value


def protect_existing(root, stable, source):
    previous = old_output(root, 'stable.json')
    if previous is not None:
        require(type(previous.get('schema')) is int and previous['schema'] == 1
                and previous.keys() == stable.keys(), 'stable.json: unexpected baseline schema')
        for platform in ASSETS:
            old, new = previous[platform], stable[platform]
            require(isinstance(old, dict) and old.keys() == new.keys(), f'{platform}: invalid baseline entry')
            was, now = version_tuple(old['version']), version_tuple(new['version'])
            require(now >= was, f'{platform}: version rollback')
            require(was != now or old['url'] == new['url'], f'{platform}: same-version download URL changed')
            require(was == now or old['url'] != new['url'], f'{platform}: new version needs a new download URL')

    previous = old_output(root, 'altstore.json')
    if previous is None or previous == make_source():
        return
    apps = previous.get('apps')
    require(isinstance(apps, list) and len(apps) == 1 and isinstance(apps[0], dict)
            and apps[0].get('bundleIdentifier') == BUNDLE, 'altstore.json: invalid baseline app')
    versions = apps[0].get('versions')
    require(isinstance(versions, list) and len(versions) == 1 and isinstance(versions[0], dict),
            'altstore.json: invalid baseline version')
    old, new = versions[0], source['apps'][0]['versions'][0]
    fixed = {'version', 'buildVersion', 'downloadURL', 'sha256', 'size', 'minOSVersion'}
    require(fixed <= old.keys(), 'altstore.json: missing baseline fields')
    was = version_tuple(old['version']), version_tuple(old['buildVersion'], BUILD)
    now = version_tuple(new['version']), version_tuple(new['buildVersion'], BUILD)
    require(now >= was, 'ios: AltStore version/build rollback')
    if was == now:
        require(all(new[key] == old[key] for key in fixed), 'ios: same version/build changed artifact metadata')
    else:
        require(new['downloadURL'] != old['downloadURL'] and new['sha256'] != old['sha256'],
                'ios: new version/build requires a different IPA on a new URL')


def pairs(stable, source):
    return {'stable.json': encode(stable), 'altstore.json': encode(source)}.items()


def publish(root, stable, source):
    protect_existing(root, stable, source)
    # Stage both files first; each replacement is atomic, the pair is not.
    with tempfile.TemporaryDirectory(prefix='.feeds-', dir=root) as directory:
        staging = Path(directory)
        for name, data in pairs(stable, source):
            with (staging / name).open('wb') as handle:
                handle.write(data)
                handle.flush()
                os.fsync(handle.fileno())
        for name, _ in pairs(stable, source):
            os.replace(staging / name, root / name)


def check_outputs(root, stable, source):
    for name, data in pairs(stable, source):
        path = root / name
        require(not path.is_symlink() and path.is_file(), f'{name}: missing or not a regular file')
        require(read_local(path) == data, f'{name}: does not match verified release data; regenerate and review')


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('command', choices=('generate', 'verify'))
    parser.add_argument('--plan', type=Path, default=ROOT / 'release-plan.json',
                        help='reviewed release plan (default: updates/release-plan.json)')
    args = parser.parse_args(argv)
    try:
        if not args.plan.is_file():
            raise FeedError('release plan is missing; see updates/README.md')
        stable, source = build(decode(read_local(args.plan)))
        if args.command == 'generate':
            publish(ROOT, stable, source)
            print('Generated stable.json and altstore.json locally; nothing published.')
        else:
            check_outputs(ROOT, stable, source)
            print('Both feed files match verified release assets and the release plan.')
    except (ValueError, OSError) as exc:
        print(f'release feed: {safe_reason(exc)}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
