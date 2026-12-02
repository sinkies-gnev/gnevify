import AppKit
import Foundation
import WebKit

@MainActor
struct SmokeTest {
    private struct Failure: LocalizedError {
        let errorDescription: String?
        init(_ description: String) { errorDescription = description }
    }

    static func updateNotice(in browser: WKWebView, world: WKContentWorld) async throws {
        let feedURL = "https://raw.githubusercontent.com/sinkies-gnev/gnevify/main/updates/stable.json"
        guard let stable = URL(string: feedURL), let unrelated = URL(string: feedURL + ".test"),
              SoundCloudRequest.allows(stable), !SoundCloudRequest.allows(unrelated) else {
            throw Failure("Native transport did not restrict the stable update feed URL")
        }
        let page = try await javascript(browser, """
            return typeof window.GnevifyUpdates === 'undefined' &&
                   typeof window.webkit?.messageHandlers?.gnevifyOpenSparkle === 'undefined' &&
                   !document.getElementById('gnevify-macos-update');
            """)
        guard page as? Bool == true else { throw Failure("Updater leaked into the page content world") }
        let checked = try await browser.callAsyncJavaScript("""
            const node = () => document.getElementById('gnevify-macos-update');
            const url = 'https://github.com/sinkies-gnev/gnevify/releases/download/updates-v99/GNEVIFY-macOS.dmg';
            const feed = JSON.stringify({schema: 1, macos: {version: '9.0.0', url, notes: '<b>plain text</b>'}});
            if (window.GnevifyUpdates.fromFeed(feed, '9.0.0', false) !== 'current' || node()) return false;
            if (window.GnevifyUpdates.fromFeed(feed, '1.1.0', false) !== 'available') return false;
            const card = node();
            if (!card || getComputedStyle(card).backgroundColor !== 'rgb(23, 23, 23)' ||
                card.querySelector('a')?.href !== url || card.querySelector('b') ||
                !card.textContent.includes('<b>plain text</b>')) return false;
            card.querySelector('button').click();
            if (node()) return false;
            let opened = false;
            window.GnevifyUpdates.sparkle('9.0.0', () => { opened = true; });
            node().querySelector('button').click();
            window.GnevifyUpdates.clear();
            return opened && !node();
            """, arguments: [:], in: nil, contentWorld: world)
        guard checked as? Bool == true else { throw Failure("Bundled dark update notice did not work") }
    }

    static func vkPlaylist(in browser: WKWebView) async throws {
        let prefix = "https://vk.ru/music/playlist/"
        let allowed = [prefix + "-42_7", prefix + "42_7_PublicKey23"]
        let denied = [prefix + "0_7", prefix + "-42_07", prefix + "-42_7/", prefix + "-42_7?", prefix + "-42_7#",
                      prefix + "-42_7\n", prefix + "%2D42_7", prefix + "-42_7_key-extra",
                      "https://vk.ru:443/music/playlist/-42_7", "https://vk.ru@example.invalid/music/playlist/-42_7",
                      "https://m.vk.ru/audio?act=audio_playlist-42_7"]
        guard allowed.allSatisfy({ VKPublicPlaylist.allows($0) }),
              denied.allSatisfy({ !VKPublicPlaylist.allows($0) }) else {
            throw Failure("Native VK playlist URL policy accepted unexpected input")
        }
        let rejected = try await javascript(browser, """
            const reply = window.GnevifyReply;
            try {
                return await new Promise((resolve) => {
                    const timer = setTimeout(() => resolve(false), 3000);
                    window.GnevifyReply = (id, status, text) => {
                        clearTimeout(timer);
                        resolve(id === 'vk-smoke' && status === 0 && typeof JSON.parse(text).error === 'string');
                    };
                    window.GnevifyNative.vkPlaylist('vk-smoke', 'https://vk.ru/music/playlist/-42_7?redirect');
                });
            } finally { window.GnevifyReply = reply; }
            """)
        guard rejected as? Bool == true else { throw Failure("Native VK playlist bridge did not reject an invalid URL") }
    }

    static func run(in browser: WKWebView) async throws {
        let ready = try await javascript(browser, """
            return document.title === 'GNEVIFY' && typeof window.GnevifyBack === 'function' &&
                  typeof window.GnevifyNative?.request === 'function' &&
                  !document.getElementById('catalog-client');
            """)
        guard ready as? Bool == true else { throw Failure("Bundled UI or bridge did not initialize") }
        if ProcessInfo.processInfo.environment["GNEVIFY_VERIFY_CATALOG"] == "1" {
            let found = try await javascript(browser, """
                const rows = await window.GnevifyProvider.search('ONDA ANDAR');
                return Array.isArray(rows) && rows.length > 0;
                """)
            guard found as? Bool == true else { throw Failure("Configured catalog search returned no playable results") }
        }
        let bridge = try await javascript(browser, """
            const reply = window.GnevifyReply;
            try {
                return await new Promise((resolve) => {
                    setTimeout(() => resolve(false), 3000);
                    window.GnevifyReply = (id, status) => resolve(id === 'smoke' && status === 0);
                    window.GnevifyNative.request('smoke', 'https://example.invalid/');
                });
            } finally { window.GnevifyReply = reply; }
            """)
        guard bridge as? Bool == true else { throw Failure("Native bridge did not reject an unapproved host") }
        let audio = try await javascript(browser, """
            document.querySelector('button[data-view=library]').click();
            document.getElementById('playlist-new').click();
            document.getElementById('create-name').value = 'GNEVIFY CI';
            document.getElementById('create-form').requestSubmit();
            const list = JSON.parse(localStorage.getItem('gnevify.lists')).find(x => x.name === 'GNEVIFY CI');
            if (!list) throw new Error('Playlist was not created');
            list.tracks.push({id: 42, title: 'CI test tone', artist: 'Fixture', duration: 4});
            localStorage.setItem('gnevify.lists', JSON.stringify([list]));
            window.smokeBeforeReload = true;
            return true;
            """)
        guard audio as? Bool == true else { throw Failure("Playlist creation failed") }
        browser.reload()
        var loaded = false
        for _ in 0..<50 {
            try await Task.sleep(nanoseconds: 100_000_000)
            if let value = try? await javascript(browser, """
                return !window.smokeBeforeReload && typeof window.GnevifyBack === 'function';
                """), value as? Bool == true {
                loaded = true
                break
            }
        }
        guard loaded else { throw Failure("Player did not reload") }
        let played = try await javascript(browser, """
            document.querySelector('button[data-view=library]').click();
            const card = Array.from(document.querySelectorAll('.playlist-card'))
                .find(c => c.querySelector('strong')?.textContent === 'GNEVIFY CI');
            if (!card) throw new Error('Playlist did not survive a reload');
            card.click();
            const bytes = new ArrayBuffer(44 + 8000 * 4 * 2), d = new DataView(bytes);
            const tag = (offset, text) => [...text].forEach((letter, i) => d.setUint8(offset + i, letter.charCodeAt(0)));
            tag(0, 'RIFF'); d.setUint32(4, bytes.byteLength - 8, true); tag(8, 'WAVE'); tag(12, 'fmt ');
            d.setUint32(16, 16, true); d.setUint16(20, 1, true); d.setUint16(22, 1, true);
            d.setUint32(24, 8000, true); d.setUint32(28, 16000, true); d.setUint16(32, 2, true);
            d.setUint16(34, 16, true); tag(36, 'data'); d.setUint32(40, bytes.byteLength - 44, true);
            for (let i = 0; i < 32000; ++i) d.setInt16(44 + 2 * i, Math.sin(i * Math.PI * 880 / 8000) * 1200, true);
            const url = URL.createObjectURL(new Blob([bytes], {type: 'audio/wav'}));
            window.GnevifyProvider.stream = async () => ({url, hls: false});
            document.querySelector('.playlist-tools .primary').click();
            const media = document.getElementById('audio');
            try {
                for (let i = 0; i < 60; ++i) {
                    if (!media.paused && media.currentTime > 0.3) return true;
                    await new Promise(resolve => setTimeout(resolve, 100));
                }
                return false;
            } finally { media.pause(); URL.revokeObjectURL(url); }
            """)
        guard played as? Bool == true else { throw Failure("WebKit audio time did not advance") }
    }

    static func capture(in browser: WKWebView, to output: URL) async throws {
        let checked = try await javascript(browser, """
            const tab = name => document.querySelector(`button[data-view=${name}]`);
            tab('search').click();
            const input = document.getElementById('search-input');
            input.focus();
            const caret = getComputedStyle(input).getPropertyValue('caret-color');
            const highlight = getComputedStyle(tab('wave')).getPropertyValue('-webkit-tap-highlight-color');
            const canvas = document.createElement('canvas');
            const ctx = canvas.getContext('2d');
            const color = value => {
                ctx.fillStyle = '#ff00ff';
                ctx.fillStyle = value;
                return ctx.fillStyle.toLowerCase();
            };
            input.blur();
            tab('wave').click();
            return {
                neutral: color(caret) === '#ededed' &&
                    (highlight === '' || color(highlight).replace(/\\s/g, '') === 'rgba(0,0,0,0)'),
                visible: !document.getElementById('view-wave').hidden,
                caret, highlight
            };
            """)
        let values = checked as? [String: Any] ?? [:]
        guard values["neutral"] as? Bool == true, values["visible"] as? Bool == true else {
            throw Failure("WebKit interaction check: \(values)")
        }
        try await Task.sleep(nanoseconds: 350_000_000)
        let image: NSImage = try await withCheckedThrowingContinuation { continuation in
            browser.takeSnapshot(with: nil) { image, error in
                if let image { continuation.resume(returning: image) }
                else { continuation.resume(throwing: error ?? Failure("WebKit snapshot missing")) }
            }
        }
        guard let tiff = image.tiffRepresentation, let bitmap = NSBitmapImageRep(data: tiff),
              let png = bitmap.representation(using: .png, properties: [:]) else {
            throw Failure("Could not encode WebKit snapshot")
        }
        try png.write(to: output, options: .atomic)
    }

    private static func javascript(_ browser: WKWebView, _ script: String) async throws -> Any? {
        try await browser.callAsyncJavaScript(script, arguments: [:], in: nil, contentWorld: .page)
    }
}
