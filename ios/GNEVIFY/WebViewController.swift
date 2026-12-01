import UIKit
import WebKit
import WidgetKit

final class WebViewController: UIViewController, WKNavigationDelegate, WKUIDelegate {
    static let background = UIColor(white: 10.0 / 255.0, alpha: 1)
    private static let bridgeName = "gnevifyRequest"
    private static let widgetBridgeName = "gnevifyWidget"
    private let vkPlaylist = VKPublicPlaylist()
    private var pageReady = false
    private var pendingPlayerOpen = false
    private let webRoot = Bundle.main.resourceURL?.appendingPathComponent("web", isDirectory: true)
    private var webView: WKWebView?
    private var errorLabel: UILabel?
    private var insetsPageCommitted = false
    private var generation = 0
    private var requests: [UUID: Task<Void, Never>] = [:]

    override var preferredStatusBarStyle: UIStatusBarStyle { .lightContent }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = Self.background
        guard let webRoot,
              FileManager.default.fileExists(atPath: webRoot.appendingPathComponent("index.html").path),
              let scriptURL = Bundle.main.url(forResource: "ShellBridge", withExtension: "js"),
              let script = try? String(contentsOf: scriptURL, encoding: .utf8) else {
            showError("The bundled web app is missing. Rebuild GNEVIFY with web/index.html.")
            return
        }

        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .default()
        configuration.allowsInlineMediaPlayback = true
        // The player resolves the stream URL asynchronously after the user chooses a track.
        configuration.mediaTypesRequiringUserActionForPlayback = []
        configuration.userContentController.addUserScript(
            WKUserScript(source: script, injectionTime: .atDocumentStart, forMainFrameOnly: true)
        )
        let handler = BridgeHandler(owner: self)
        configuration.userContentController.add(handler, name: Self.bridgeName)
        configuration.userContentController.add(handler, name: VKPublicPlaylist.bridgeName)
        configuration.userContentController.add(handler, name: Self.widgetBridgeName)

        let browser = WKWebView(frame: .zero, configuration: configuration)
        browser.navigationDelegate = self
        browser.uiDelegate = self
        browser.isOpaque = false
        browser.backgroundColor = Self.background
        browser.tintColor = UIColor(white: 0.80, alpha: 1)
        browser.underPageBackgroundColor = Self.background
        browser.scrollView.backgroundColor = Self.background
        browser.scrollView.contentInsetAdjustmentBehavior = .never
        browser.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(browser)
        NSLayoutConstraint.activate([
            browser.topAnchor.constraint(equalTo: view.topAnchor),
            browser.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            browser.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            browser.trailingAnchor.constraint(equalTo: view.trailingAnchor),
        ])
        webView = browser
        loadEntryPoint()
    }

    override func viewSafeAreaInsetsDidChange() {
        super.viewSafeAreaInsetsDidChange()
        publishSafeAreaInsets()
    }

    private func publishSafeAreaInsets() {
        guard insetsPageCommitted, let webView, isBundled(webView.url) else { return }
        let insets = view.safeAreaInsets
        // UIKit points match CSS pixels at the bundled page's initial viewport scale.
        // safeAreaInsets excludes the keyboard; let WebKit handle its visual viewport.
        webView.evaluateJavaScript("""
            (() => {
                const root = document.documentElement;
                if (!root) return;
                root.style.setProperty('--native-top', '\(insets.top)px');
                root.style.setProperty('--native-right', '\(insets.right)px');
                root.style.setProperty('--native-bottom', '\(insets.bottom)px');
                root.style.setProperty('--native-left', '\(insets.left)px');
            })();
            """, completionHandler: nil)
    }

    func openPlayer() {
        pendingPlayerOpen = true
        openPlayerIfReady()
    }

    private func openPlayerIfReady() {
        guard pendingPlayerOpen, pageReady, let webView, isBundled(webView.url) else { return }
        pendingPlayerOpen = false
        webView.evaluateJavaScript("window.GnevifyWidget.openPlayer();", completionHandler: nil)
    }

    private func updateWidget(_ json: String) {
        guard let file = WidgetState.sharedFile else { return }
        do {
            if try WidgetState.update(json, at: file) {
                WidgetCenter.shared.reloadTimelines(ofKind: WidgetState.kind)
            }
        } catch {
            NSLog("GNEVIFY could not write widget state: %@", error.localizedDescription)
        }
    }

    private func loadEntryPoint() {
        guard let webRoot, let webView else { return }
        // A freshly loaded player has no queue, including after a WebKit crash.
        updateWidget(#"{"title":null,"artist":"","playing":false}"#)
        webView.loadFileURL(webRoot.appendingPathComponent("index.html"), allowingReadAccessTo: webRoot)
    }

    private func isBundled(_ url: URL?) -> Bool {
        guard let url, url.isFileURL, let webRoot else { return false }
        let root = webRoot.resolvingSymlinksInPath().standardizedFileURL.pathComponents
        let path = url.resolvingSymlinksInPath().standardizedFileURL.pathComponents
        return path.count > root.count && path.starts(with: root)
    }

    private func showError(_ message: String) {
        errorLabel?.removeFromSuperview()
        let label = UILabel()
        label.text = message
        label.textColor = .white
        label.numberOfLines = 0
        label.textAlignment = .center
        label.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(label)
        let safe = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            label.centerYAnchor.constraint(equalTo: safe.centerYAnchor),
            label.leadingAnchor.constraint(equalTo: safe.leadingAnchor, constant: 24),
            label.trailingAnchor.constraint(equalTo: safe.trailingAnchor, constant: -24),
        ])
        errorLabel = label
    }

    func webView(
        _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
        decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
        guard let url = action.request.url else { decisionHandler(.cancel); return }
        if isBundled(url), action.targetFrame != nil {
            decisionHandler(.allow)
            return
        }
        if isBundled(action.sourceFrame.request.url), action.sourceFrame.isMainFrame,
           action.navigationType == .linkActivated,
           (["https", "http"].contains(url.scheme?.lowercased() ?? "") ||
            url.absoluteString == "altstore://source?url=https%3A%2F%2Fraw.githubusercontent.com%2Fsinkies-gnev%2Fgnevify%2Fmain%2Fupdates%2Faltstore.json") {
            UIApplication.shared.open(url)
        }
        decisionHandler(.cancel)
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        pageReady = false
        insetsPageCommitted = false
        resetRequests()
        errorLabel?.removeFromSuperview()
    }

    func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
        insetsPageCommitted = true
        publishSafeAreaInsets()
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        publishSafeAreaInsets()
        pageReady = true
        openPlayerIfReady()
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        if (error as NSError).code != NSURLErrorCancelled {
            showError("Could not load the bundled GNEVIFY page.")
        }
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        if (error as NSError).code != NSURLErrorCancelled {
            showError("Could not load the bundled GNEVIFY page.")
        }
    }

    func webView(
        _ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String,
        initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping (Bool) -> Void
    ) {
        guard frame.isMainFrame, isBundled(frame.request.url),
              viewIfLoaded?.window != nil, presentedViewController == nil else {
            completionHandler(false)
            return
        }
        let alert = UIAlertController(title: "GNEVIFY", message: message, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Отмена", style: .cancel) { _ in completionHandler(false) })
        alert.addAction(UIAlertAction(title: "OK", style: .default) { _ in completionHandler(true) })
        present(alert, animated: true)
    }

    func webView(
        _ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String,
        defaultText: String?, initiatedByFrame frame: WKFrameInfo,
        completionHandler: @escaping (String?) -> Void
    ) {
        guard frame.isMainFrame, isBundled(frame.request.url),
              viewIfLoaded?.window != nil, presentedViewController == nil else {
            completionHandler(nil)
            return
        }
        let alert = UIAlertController(title: "GNEVIFY", message: prompt, preferredStyle: .alert)
        alert.addTextField { $0.text = defaultText }
        alert.addAction(UIAlertAction(title: "Отмена", style: .cancel) { _ in completionHandler(nil) })
        alert.addAction(UIAlertAction(title: "OK", style: .default) { [weak alert] _ in
            completionHandler(alert?.textFields?.first?.text)
        })
        present(alert, animated: true)
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        pageReady = false
        insetsPageCommitted = false
        resetRequests()
        loadEntryPoint()
    }

    private func resetRequests() {
        vkPlaylist.cancel()
        generation += 1
        for task in requests.values { task.cancel() }
        requests.removeAll()
    }

    fileprivate func handle(_ message: WKScriptMessage) {
        guard message.webView === webView, message.frameInfo.isMainFrame,
              isBundled(message.frameInfo.request.url) else { return }
        if message.name == Self.widgetBridgeName {
            if let json = message.body as? String { updateWidget(json) }
            return
        }
        if message.name == VKPublicPlaylist.bridgeName {
            guard let body = message.body as? [String: Any], let id = body["id"] as? String,
                  !id.isEmpty, id.utf8.count <= 64 else { return }
            let current = generation
            vkPlaylist.start(body["url"]) { [weak self] status, text in
                guard let self, self.generation == current else { return }
                self.reply(id, status, text)
            }
            return
        }
        guard message.name == Self.bridgeName,
              let body = message.body as? [String: Any], let id = body["id"],
              (id is NSNumber || id is String) else { return }
        guard let value = body["url"] as? String, let url = URL(string: value),
              SoundCloudRequest.allows(url) else {
            reply(id, 0, "URL is not allowed")
            return
        }
        guard requests.count < 16 else {
            reply(id, 0, "Too many requests")
            return
        }
        let key = UUID()
        let current = generation
        requests[key] = Task { [weak self] in
            let response: (Int, String)
            do {
                response = try await SoundCloudRequest.response(for: url)
            } catch {
                response = (0, "Network request failed")
            }
            guard let self, self.generation == current, !Task.isCancelled else { return }
            self.requests.removeValue(forKey: key)
            self.reply(id, response.0, response.1)
        }
    }

    private func reply(_ id: Any, _ status: Int, _ text: String) {
        guard let webView, isBundled(webView.url) else { return }
        webView.callAsyncJavaScript(
            "if (typeof window.GnevifyReply === 'function') window.GnevifyReply(id, status, text);",
            arguments: ["id": id, "status": status, "text": text],
            in: nil, in: .page, completionHandler: nil
        )
    }
}

@MainActor
private final class BridgeHandler: NSObject, WKScriptMessageHandler {
    private weak var owner: WebViewController?

    init(owner: WebViewController) { self.owner = owner }

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        owner?.handle(message)
    }
}
