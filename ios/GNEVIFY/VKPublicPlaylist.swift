import Foundation
import WebKit

@MainActor
final class VKPublicPlaylist: NSObject, WKNavigationDelegate {
    static let bridgeName = "gnevifyVKPlaylist"

    private struct Target {
        let url: URL
        let path: String
        let owner: String
        let playlist: String
    }

    private struct Snapshot: Decodable {
        struct Playlist: Codable {
            struct Track: Codable {
                let title: String
                let artists: [String]
                let duration: Int?
            }
            let owner_id: String
            let id: String
            let title: String
            let total: Int
            let tracks: [Track]
        }
        let clicked: Bool
        let playlist: Playlist
    }

    private static let canonical = try! NSRegularExpression(
        pattern: #"\Ahttps://vk\.ru(/music/playlist/(-?[1-9][0-9]{0,14})_([1-9][0-9]{0,14})(?:_[A-Za-z0-9]{1,128})?)\z"#
    )
    private static let world = WKContentWorld.world(name: "GNEVIFY VK public metadata")
    private static let source = Bundle.main.url(forResource: "VKPublicPlaylistDOM", withExtension: "js")
        .flatMap { try? String(contentsOf: $0, encoding: .utf8) }

    private var target: Target?
    private var browser: WKWebView?
    private var completion: ((Int, String) -> Void)?
    private var polling: Task<Void, Never>?
    private var timeout: Task<Void, Never>?
    private var didRequestNavigation = false

    static func allows(_ value: String) -> Bool { parse(value) != nil }

    private static func parse(_ value: String) -> Target? {
        guard value.utf8.count <= 200,
              let match = canonical.firstMatch(in: value, range: NSRange(value.startIndex..., in: value)),
              let path = Range(match.range(at: 1), in: value),
              let owner = Range(match.range(at: 2), in: value),
              let playlist = Range(match.range(at: 3), in: value),
              let url = URL(string: value), url.absoluteString == value else { return nil }
        return Target(url: url, path: String(value[path]), owner: String(value[owner]), playlist: String(value[playlist]))
    }

    func start(_ value: Any?, reply: @escaping (Int, String) -> Void) {
        guard let value = value as? String, let target = Self.parse(value) else {
            reply(0, #"{"error":"Invalid public VK playlist URL"}"#)
            return
        }
        guard browser == nil, Self.source != nil else {
            reply(0, #"{"error":"Public VK playlist resolver unavailable"}"#)
            return
        }

        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.userContentController = WKUserContentController()
        configuration.mediaTypesRequiringUserActionForPlayback = .all
        #if os(iOS)
        configuration.defaultWebpagePreferences.preferredContentMode = .desktop
        #endif
        let view = WKWebView(frame: CGRect(x: 0, y: 0, width: 1024, height: 768), configuration: configuration)
        #if os(iOS)
        view.customUserAgent = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.4 Safari/605.1.15"
        #endif
        view.navigationDelegate = self
        self.target = target
        browser = view
        completion = reply
        didRequestNavigation = false
        view.load(URLRequest(url: target.url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 24))
        timeout = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 27_000_000_000)
            guard !Task.isCancelled else { return }
            self?.fail()
        }
    }

    func cancel() {
        let view = browser
        browser = nil
        target = nil
        completion = nil
        polling?.cancel()
        polling = nil
        timeout?.cancel()
        timeout = nil
        view?.navigationDelegate = nil
        view?.stopLoading()
    }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard webView === browser, action.targetFrame?.isMainFrame == true else {
            decisionHandler(.cancel)
            return
        }
        guard !didRequestNavigation, action.request.url?.absoluteString == target?.url.absoluteString else {
            decisionHandler(.cancel)
            return
        }
        didRequestNavigation = true
        decisionHandler(.allow)
    }

    func webView(_ webView: WKWebView, didReceiveServerRedirectForProvisionalNavigation navigation: WKNavigation!) {
        if webView === browser { fail() }
    }

    func webView(_ webView: WKWebView, decidePolicyFor response: WKNavigationResponse,
                 decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void) {
        guard webView === browser, response.isForMainFrame else {
            decisionHandler(.cancel)
            return
        }
        guard response.response.url?.absoluteString == target?.url.absoluteString,
              let http = response.response as? HTTPURLResponse else {
            decisionHandler(.cancel)
            fail()
            return
        }
        guard http.statusCode == 200, response.canShowMIMEType, http.mimeType == "text/html" else {
            decisionHandler(.cancel)
            fail((400...599).contains(http.statusCode) ? http.statusCode : 0)
            return
        }
        decisionHandler(.allow)
    }

    func webView(_ webView: WKWebView, didReceive challenge: URLAuthenticationChallenge,
                 completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        let tls = challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust
        completionHandler(tls ? .performDefaultHandling : .cancelAuthenticationChallenge, nil)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        guard webView === browser, let target, let source = Self.source, polling == nil else { return }
        polling = Task { [weak self, weak webView] in
            var expandedAt: Int?
            var latest: Snapshot.Playlist?
            for attempt in 0..<24 {
                guard !Task.isCancelled, let webView, webView.url?.absoluteString == target.url.absoluteString else { break }
                let result = try? await webView.callAsyncJavaScript(source,
                    arguments: ["path": target.path, "owner": target.owner, "playlist": target.playlist,
                                "mayExpand": expandedAt == nil],
                    in: nil, contentWorld: Self.world)
                guard !Task.isCancelled else { return }
                if let text = result as? String, text.utf8.count <= 2_000_000,
                   let snapshot = try? JSONDecoder().decode(Snapshot.self, from: Data(text.utf8)),
                   snapshot.playlist.owner_id == target.owner, snapshot.playlist.id == target.playlist,
                   snapshot.playlist.total >= snapshot.playlist.tracks.count {
                    let playlist = snapshot.playlist
                    if snapshot.clicked { expandedAt = attempt }
                    if latest == nil || playlist.tracks.count >= (latest?.tracks.count ?? 0) { latest = playlist }
                    if playlist.tracks.count == playlist.total { break }
                    // Give VK's own expand event time to render the next public rows.
                    if let expandedAt, attempt >= expandedAt + 12 { break }
                }
                try? await Task.sleep(nanoseconds: 250_000_000)
            }
            guard !Task.isCancelled, let self else { return }
            if webView?.url?.absoluteString == target.url.absoluteString,
               let latest, let json = try? JSONEncoder().encode(latest) {
                self.finish(200, String(decoding: json, as: UTF8.self))
            } else {
                self.fail()
            }
        }
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        if webView === browser { fail() }
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        if webView === browser { fail() }
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        if webView === browser { fail() }
    }

    private func fail(_ status: Int = 0) {
        finish(status, #"{"error":"Public VK playlist could not be read"}"#)
    }

    private func finish(_ status: Int, _ text: String) {
        let reply = completion
        cancel()
        reply?(status, text)
    }
}
