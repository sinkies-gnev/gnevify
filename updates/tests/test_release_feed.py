import copy
import hashlib
import io
import json
import plistlib
import struct
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch
from urllib.request import Request

import release_feed as f


def executable(groups=('group.com.gnevify.ios',)):
    if groups is None:
        return struct.pack('<8I', 0xfeedfacf, 0x100000c, 0, 2, 0, 0, 0, 0)
    xml = plistlib.dumps({'com.apple.security.application-groups': list(groups)})
    entitlements = struct.pack('>2I', 0xfade7171, 8 + len(xml)) + xml
    signature = struct.pack('>5I', 0xfade0cc0, 20 + len(entitlements), 1, 5, 20) + entitlements
    return (struct.pack('<8I', 0xfeedfacf, 0x100000c, 0, 2, 1, 16, 0, 0)
            + struct.pack('<4I', 0x1d, 16, 48, len(signature)) + signature)


def ipa(groups=('group.com.gnevify.ios',), **changes):
    metadata = dict(CFBundleIdentifier='com.gnevify.ios', CFBundleShortVersionString='1.4.3',
                    CFBundleVersion='8', MinimumOSVersion='16.0', CFBundleExecutable='GNEVIFY')
    metadata.update(changes)
    widget = dict(metadata, CFBundleIdentifier='com.gnevify.ios.widget', CFBundleExecutable='GNEVIFYWidget',
                  NSExtension={'NSExtensionPointIdentifier': 'com.apple.widgetkit-extension'})
    out = io.BytesIO()
    app = 'Payload/GNEVIFY.app/'
    extension = app + 'PlugIns/GNEVIFYWidget.appex/'
    with zipfile.ZipFile(out, 'w') as archive:
        for prefix, info in [(app, metadata), (extension, widget)]:
            archive.writestr(prefix + 'Info.plist', plistlib.dumps(info))
            archive.writestr(prefix + info['CFBundleExecutable'], executable(groups))
    return out.getvalue()


class FakeGitHub:
    """Offline fixture at the HTTP boundary; production policy and hashing still run."""

    def __init__(self, ios=None):
        self.tag = 'updates-v1'
        self.calls = []
        self.files = {}
        self.config = {}
        self.release = dict(tag_name=self.tag, draft=False, prerelease=False, immutable=True,
                            published_at='2026-12-01T19:35:17Z', assets=[])
        names = dict(windows='gnevify-windows.exe', android='GNEVIFY-android.apk',
                     ios='GNEVIFY-AltStore.ipa', macos='GNEVIFY-macOS.dmg')
        for platform, version in zip(names, ['2.2.0', '1.4.3', '1.4.3', '1.1.0']):
            data = (ipa() if ios is None else ios) if platform == 'ios' else platform.encode()
            digest = hashlib.sha256(data).hexdigest()
            url = f'https://github.com/sinkies-gnev/gnevify/releases/download/{self.tag}/{names[platform]}'
            self.config[platform] = dict(version=version, tag=self.tag, notes='updates', sha256=digest)
            self.release['assets'].append(dict(name=names[platform], browser_download_url=url,
                                               size=len(data), digest=f'sha256:{digest}', state='uploaded'))
            self.files[url] = data
        self.config['ios'].update(buildVersion='8', minOSVersion='16.0')

    def open(self, request, timeout):
        self.calls.append(request.full_url)
        if request.full_url == f'https://api.github.com/repos/sinkies-gnev/gnevify/releases/tags/{self.tag}':
            body = json.dumps(self.release).encode()
        else:
            body = self.files[request.full_url]
        response = io.BytesIO(body)
        response.status = 200
        response.headers = {}
        return response


class ReleaseTests(unittest.TestCase):
    def build(self, github):
        with patch.object(f.OPENER, 'open', github.open):
            return f.build(github.config)

    def test_stable_schema_and_altstore_match_verified_ipa(self):
        github = FakeGitHub()
        stable, source = self.build(github)
        self.assertEqual(set(stable), {'schema', 'windows', 'android', 'ios', 'macos'})
        self.assertEqual(stable['schema'], 1)
        self.assertEqual(stable['windows'], {'version': '2.2.0', 'notes': 'updates',
                                            'url': github.release['assets'][0]['browser_download_url']})
        app, = source['apps']
        self.assertEqual(app['bundleIdentifier'], 'com.gnevify.ios')
        self.assertEqual(app['appPermissions'], {'entitlements': ['com.apple.security.application-groups'], 'privacy': {}})
        ver, = app['versions']
        self.assertEqual(ver['version'], '1.4.3')
        self.assertEqual(ver['buildVersion'], '8')
        self.assertEqual(ver['minOSVersion'], '16.0')
        self.assertEqual(ver['date'], '2026-12-01')
        self.assertEqual(ver['downloadURL'], stable['ios']['url'])
        self.assertEqual(ver['sha256'], github.config['ios']['sha256'])
        self.assertEqual(ver['size'], len(github.files[ver['downloadURL']]))
        self.assertEqual(len(github.calls), 5)
        self.assertEqual(f.encode(stable), f.encode(self.build(FakeGitHub())[0]))

    def test_rejects_unpublishable_release_metadata(self):
        for change in [dict(draft=True), dict(prerelease=True), dict(immutable=False),
                       dict(published_at=None), dict(tag_name='other')]:
            with self.subTest(change=change):
                github = FakeGitHub()
                github.release.update(change)
                with self.assertRaises(f.FeedError):
                    self.build(github)
                self.assertEqual(len(github.calls), 1)

    def test_rejects_missing_ambiguous_or_untrusted_assets(self):
        for case in ['missing', 'duplicate', 'wrong URL', 'missing digest', 'wrong digest', 'bad size',
                     'not uploaded', 'unsigned name']:
            with self.subTest(case=case):
                github = FakeGitHub()
                assets = github.release['assets']
                if case == 'missing':
                    assets.pop(2)
                elif case == 'duplicate':
                    assets.append(copy.deepcopy(assets[2]))
                else:
                    changes = {'wrong URL': {'browser_download_url': 'https://github.com/other/repo/releases/download/a/b'},
                               'missing digest': {'digest': None}, 'wrong digest': {'digest': 'sha256:' + '0' * 64},
                               'bad size': {'size': True}, 'not uploaded': {'state': 'starter'},
                               'unsigned name': {'name': 'GNEVIFY-unsigned.ipa'}}
                    assets[2].update(changes[case])
                with self.assertRaises(f.FeedError):
                    self.build(github)
                self.assertEqual(len(github.calls), 1)

    def test_rejects_substituted_or_truncated_download(self):
        for replacement in [b'WINDOWS', b'win', b'windows extra']:
            with self.subTest(replacement=replacement):
                github = FakeGitHub()
                url = github.release['assets'][0]['browser_download_url']
                github.files[url] = replacement
                with self.assertRaisesRegex(f.FeedError, 'windows.*(SHA-256|size)'):
                    self.build(github)

    def test_rejects_ipa_mismatch_even_with_matching_hash(self):
        for changes in [dict(CFBundleIdentifier='com.other.app'), dict(CFBundleShortVersionString='1.4.4'),
                        dict(CFBundleVersion='7'), dict(MinimumOSVersion='17.0'),
                        dict(NSCameraUsageDescription='camera'), dict(groups=None), dict(groups=('group.other',))]:
            with self.subTest(changes=changes):
                with self.assertRaises(f.FeedError):
                    self.build(FakeGitHub(ios=ipa(**changes)))

    def test_rejects_bad_config_before_network(self):
        for changes in [dict(tag='../invalid'), dict(tag='latest'), dict(tag='v1.1'), dict(version='01.4.3'),
                        dict(sha256='deadbeef'), dict(url='https://other.invalid')]:
            with self.subTest(changes=changes):
                github = FakeGitHub()
                github.config['ios'].update(changes)
                with self.assertRaises(f.FeedError):
                    self.build(github)
                self.assertEqual(github.calls, [])

    def test_redirect_allowlist_excludes_api_redirects_and_other_hosts(self):
        req = Request('https://github.com/sinkies-gnev/gnevify/releases/download/updates-v1/GNEVIFY-AltStore.ipa')
        handler = f.ReleaseRedirect()
        valid = 'https://release-assets.githubusercontent.com/github-production-release-asset/123/id?sig=value'
        self.assertEqual(handler.redirect_request(req, None, 302, '', {}, valid).full_url, valid)
        for invalid in [valid.replace('https://', 'http://'), valid.replace('.com/', '.com.evil.test/'),
                        valid.replace('.com/', '.com:443/'), valid.replace('://', '://user@'),
                        'https://github.com/sinkies-gnev/gnevify/releases/latest', valid + '#fragment']:
            with self.subTest(invalid=invalid), self.assertRaises(f.FeedError):
                handler.redirect_request(req, None, 302, '', {}, invalid)
        with self.assertRaises(f.FeedError):
            handler.redirect_request(Request('https://api.github.com/repos/old'), None, 302, '', {}, valid)

    def test_regeneration_and_verification_are_separate(self):
        stable, source = self.build(FakeGitHub())
        with tempfile.TemporaryDirectory(dir=Path(__file__).resolve().parents[1]) as directory:
            root = Path(directory)
            (root / 'altstore.json').write_bytes(f.encode(f.make_source()))
            f.publish(root, stable, source)
            f.check_outputs(root, stable, source)
            original = (root / 'stable.json').read_bytes()
            (root / 'altstore.json').write_bytes(b'{}\n')
            with self.assertRaisesRegex(f.FeedError, 'altstore.json'):
                f.check_outputs(root, stable, source)
            self.assertEqual((root / 'altstore.json').read_bytes(), b'{}\n')
            self.assertEqual((root / 'stable.json').read_bytes(), original)

    def test_prevents_version_rollback_and_same_version_retargeting(self):
        stable, source = self.build(FakeGitHub())
        with tempfile.TemporaryDirectory(dir=Path(__file__).resolve().parents[1]) as directory:
            root = Path(directory)
            f.publish(root, stable, source)
            for change in [dict(version='2.1.0'), dict(url=stable['windows']['url'].replace('updates-v1', 'updates-v2'))]:
                modified = copy.deepcopy(stable)
                modified['windows'].update(change)
                with self.assertRaises(f.FeedError):
                    f.publish(root, modified, source)
            f.check_outputs(root, stable, source)

    def test_bootstrap_source_advertises_no_download(self):
        root = Path(__file__).resolve().parents[1]
        bootstrap = f.make_source()
        self.assertEqual(bootstrap['apps'], [])
        self.assertEqual(bootstrap['news'], [])
        if not (root / 'stable.json').exists():
            self.assertEqual((root / 'altstore.json').read_bytes(), f.encode(bootstrap))

    def test_independent_platform_tags_are_not_inferred_from_versions(self):
        github = FakeGitHub()
        android = github.release['assets'].pop(1)
        old_url = android['browser_download_url']
        android['browser_download_url'] = old_url.replace('updates-v1', 'updates-v2')
        github.files[android['browser_download_url']] = github.files.pop(old_url)
        github.config['android']['tag'] = 'updates-v2'
        original = github.open

        def open_request(request, timeout):
            if request.full_url.endswith('/tags/updates-v2'):
                github.calls.append(request.full_url)
                payload = dict(github.release, tag_name='updates-v2', assets=[android])
                response = io.BytesIO(json.dumps(payload).encode())
                response.status, response.headers = 200, {}
                return response
            return original(request, timeout)

        github.open = open_request
        stable, _ = self.build(github)
        self.assertEqual(stable['android']['url'], android['browser_download_url'])
        self.assertEqual(len(github.calls), 6)

    def test_rejects_nested_app_and_path_collisions_in_ipa(self):
        for name in [f.APP + 'PlugIns/Unexpected.app/Info.plist', f.APP + '../other',
                     f.APP + 'info.plist', f.APP.lower() + 'resource.txt']:
            with self.subTest(name=name):
                out = io.BytesIO(ipa())
                with zipfile.ZipFile(out, 'a') as archive:
                    archive.writestr(name, b'other')
                with self.assertRaises(f.FeedError):
                    self.build(FakeGitHub(ios=out.getvalue()))

    def test_malformed_ipa_plist_reports_platform_error(self):
        out = io.BytesIO()
        with zipfile.ZipFile(io.BytesIO(ipa())) as original, zipfile.ZipFile(out, 'w') as archive:
            for name in original.namelist():
                data = b'<?xml version="1.0"?><plist><dict></plist>' if name == f.APP + 'Info.plist' else original.read(name)
                archive.writestr(name, data)
        with self.assertRaisesRegex(f.FeedError, '^ios:'):
            self.build(FakeGitHub(ios=out.getvalue()))

    def test_cli_rejects_bad_plan_and_does_not_write(self):
        github = FakeGitHub()
        with tempfile.TemporaryDirectory(dir=Path(__file__).resolve().parents[1]) as directory:
            root = Path(directory)
            plan = root / 'release-plan.json'
            plan.write_bytes(f.encode(github.config))
            github.release['immutable'] = False
            error = io.StringIO()
            with patch.object(f, 'ROOT', root), patch.object(f.OPENER, 'open', github.open), patch('sys.stderr', error):
                self.assertEqual(f.main(['generate']), 1)
            self.assertIn('immutable', error.getvalue())
            self.assertEqual(set(x.name for x in root.iterdir()), {'release-plan.json'})

    def test_cli_verifies_via_full_download_without_rewriting(self):
        github = FakeGitHub()
        with tempfile.TemporaryDirectory(dir=Path(__file__).resolve().parents[1]) as directory:
            root = Path(directory)
            (root / 'release-plan.json').write_bytes(f.encode(github.config))
            with patch.object(f, 'ROOT', root), patch.object(f.OPENER, 'open', github.open), patch('sys.stdout', io.StringIO()):
                self.assertEqual(f.main(['generate']), 0)
                before = {x.name: x.stat().st_mtime_ns for x in root.iterdir()}
                self.assertEqual(f.main(['verify']), 0)
            self.assertEqual(len(github.calls), 10)
            self.assertEqual(before, {x.name: x.stat().st_mtime_ns for x in root.iterdir()})

    def test_duplicate_json_keys_fail_closed(self):
        with self.assertRaises(f.FeedError):
            f.decode(b'{"foo": 1, "foo": 2}')


if __name__ == '__main__':
    unittest.main()
