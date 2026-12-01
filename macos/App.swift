import AppKit
import UniformTypeIdentifiers
import WebKit

@main
@MainActor
final class GnevifyApp: NSObject, NSApplicationDelegate, WKNavigationDelegate, WKUIDelegate, WKDownloadDelegate {
    private static let clientKey = "CatalogClientID"
    private static let bridgeName = "gnevifyRequest"
    private static let updateBridge = "gnevifyOpenSparkle"
    private static let updateWorld = WKContentWorld.world(name: "GNEVIFY Updates")
    private lazy var updates = Updates { [weak self] in self?.presentUpdate($0) }
    private var checkedAtLaunch = false
    private var pendingUpdate: Updates.Notice?
    private var updatePageReady = false
    private let smoke = CommandLine.arguments.contains("--smoke-test")
    private var window: NSWindow!
    private var browser: WKWebView!
    private var entry: URL!
    private var generation = 0
    private var requests: [UUID: Task<Void, Never>] = [:]
    private let vkPlaylist = VKPublicPlaylist()
    private var downloads: [WKDownload: (temporary: URL, destination: URL)] = [:]
    private var runningSmoke = false

    static func main() {
        let app = NSApplication.shared
        let delegate = GnevifyApp()
        app.setActivationPolicy(.regular)
        app.delegate = delegate
        withExtendedLifetime(delegate) { app.run() }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        installMenus()
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 720),
                          styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        window.title = "GNEVIFY"
        window.contentMinSize = NSSize(width: 380, height: 480)
        window.backgroundColor = NSColor(white: 10.0 / 255, alpha: 1)
        window.isReleasedWhenClosed = false
        window.center()
        guard let root = Bundle.main.resourceURL,
              let shellURL = Bundle.main.url(forResource: "ShellBridge", withExtension: "js"),
              let shell = try? String(contentsOf: shellURL, encoding: .utf8),
              let noticeURL = Bundle.main.url(forResource: "UpdateNotice", withExtension: "js"),
              let notice = try? String(contentsOf: noticeURL, encoding: .utf8) else {
            alert("Не удалось найти файлы приложения.")
            exit(1)
        }
        entry = canonical(root.appendingPathComponent("web/index.html"))
        let config = WKWebViewConfiguration()
        config.websiteDataStore = smoke ? .nonPersistent() : .default()
        // A click resolves the stream asynchronously before asking WebKit to play.
        config.mediaTypesRequiringUserActionForPlayback = []
        config.userContentController.addUserScript(WKUserScript(source: shell, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        config.userContentController.add(RequestHandler(self), name: Self.bridgeName)
        config.userContentController.add(RequestHandler(self), name: VKPublicPlaylist.bridgeName)
        config.userContentController.add(RequestHandler(self), contentWorld: Self.updateWorld, name: Self.updateBridge)
        config.userContentController.addUserScript(WKUserScript(source: notice, injectionTime: .atDocumentEnd,
                                                               forMainFrameOnly: true, in: Self.updateWorld))
        installCatalogConfig(on: config.userContentController)
        browser = WKWebView(frame: .zero, configuration: config)
        browser.navigationDelegate = self
        browser.uiDelegate = self
        browser.underPageBackgroundColor = window.backgroundColor
        window.contentView = browser
        showWindow()
        if smoke {
            guard updates.verifyEmbeddedUpdater() else { alert("Updater bundle configuration is invalid."); return }
        } else {
            updates.start()
        }
        loadPlayer()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    private func installCatalogConfig(on controller: WKUserContentController) {
        let bundledScripts = controller.userScripts.prefix(2)
        controller.removeAllUserScripts()
        for script in bundledScripts { controller.addUserScript(script) }
        let id = smoke ? "" : (UserDefaults.standard.string(forKey: Self.clientKey) ?? "")
        // Only validated ASCII IDs are written to preferences or injected.
        if Self.validClient(id) {
            controller.addUserScript(WKUserScript(source: "window.GnevifyPublicClient = '\(id)';",
                                                  injectionTime: .atDocumentStart, forMainFrameOnly: true))
        }
    }

    private static func validClient(_ id: String) -> Bool {
        id.utf8.count == 32 && id.utf8.allSatisfy { (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0) }
    }

    private func loadPlayer() {
        browser.loadFileURL(entry, allowingReadAccessTo: entry.deletingLastPathComponent())
    }

    private func canonical(_ url: URL) -> URL { url.resolvingSymlinksInPath().standardizedFileURL }

    private func isPlayer(_ url: URL?) -> Bool {
        guard let url, url.isFileURL, let entry else { return false }
        return canonical(url).path == entry.path
    }

    private func inPlayer(_ frame: WKFrameInfo) -> Bool { frame.isMainFrame && isPlayer(frame.request.url) }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard let url = action.request.url else { decisionHandler(.cancel); return }
        if action.targetFrame?.isMainFrame == true, isPlayer(url) {
            decisionHandler(.allow)
        } else if inPlayer(action.sourceFrame), action.shouldPerformDownload, url.scheme == "blob" {
            decisionHandler(.download)
        } else {
            if inPlayer(action.sourceFrame), action.navigationType == .linkActivated, url.scheme == "https" {
                NSWorkspace.shared.open(url)
            }
            decisionHandler(.cancel)
        }
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        updatePageReady = false
        resetRequests()
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        guard isPlayer(webView.url) else { return }
        updatePageReady = true
        if !smoke {
            if let pendingUpdate { presentUpdate(pendingUpdate) }
            if !checkedAtLaunch {
                checkedAtLaunch = true
                updates.check(interactive: false)
            }
            return
        }
        guard !runningSmoke else { return }
        runningSmoke = true
        Task {
            do {
                if let path = ProcessInfo.processInfo.environment["GNEVIFY_CI_PREVIEW"], !path.isEmpty {
                    try await SmokeTest.capture(in: browser, to: URL(fileURLWithPath: path))
                }
                try await SmokeTest.updateNotice(in: browser, world: Self.updateWorld)
                try await SmokeTest.vkPlaylist(in: browser)
                try await SmokeTest.run(in: browser)
                print("GNEVIFY smoke test passed: player loaded, bridge replied, playlist persisted across reload, audio advanced, update notice worked.")
                exit(0)
            } catch {
                fputs("GNEVIFY smoke test failed: \(error.localizedDescription)\n", stderr)
                exit(1)
            }
        }
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        pageError(error)
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        pageError(error)
    }

    private func pageError(_ error: Error) {
        guard (error as NSError).code != NSURLErrorCancelled else { return }
        alert("Не удалось открыть плеер. Попробуй перезапустить GNEVIFY.")
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        updatePageReady = false
        resetRequests()
        if smoke { exit(1) }
        loadPlayer()
    }

    private func resetRequests() {
        vkPlaylist.cancel()
        generation += 1
        for request in requests.values { request.cancel() }
        requests.removeAll()
    }

    fileprivate func request(_ message: WKScriptMessage) {
        guard message.webView === browser, inPlayer(message.frameInfo) else { return }
        if message.name == Self.updateBridge {
            if !smoke, updatePageReady, message.body as? String == "open" { updates.openSparkle() }
            return
        }
        guard let body = message.body as? [String: Any], let id = body["id"] as? String,
              id.utf8.count <= 64 else { return }
        if message.name == VKPublicPlaylist.bridgeName {
            guard !id.isEmpty else { return }
            let current = generation
            vkPlaylist.start(body["url"]) { [weak self] status, text in
                guard let self, self.generation == current else { return }
                self.reply(id, status, text)
            }
            return
        }
        guard message.name == Self.bridgeName else { return }
        guard let value = body["url"] as? String, value.utf8.count <= 16_384,
              let url = URL(string: value), SoundCloudRequest.allows(url), requests.count < 16 else {
            reply(id, 0, "Request not allowed")
            return
        }
        let key = UUID(), current = generation
        requests[key] = Task { [weak self] in
            let result: (Int, String)
            do { result = try await SoundCloudRequest.response(for: url) }
            catch { result = (0, "Network request failed") }
            guard let self, current == self.generation, !Task.isCancelled else { return }
            self.requests.removeValue(forKey: key)
            self.reply(id, result.0, result.1)
        }
    }

    private func reply(_ id: String, _ status: Int, _ text: String) {
        guard isPlayer(browser.url) else { return }
        browser.callAsyncJavaScript("window.GnevifyReply?.(id, status, text);",
                                   arguments: ["id": id, "status": status, "text": text],
                                   in: nil, in: .page, completionHandler: nil)
    }

    // The shared web player imports playlist JSON via an ordinary file input.
    func webView(_ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters,
                 initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping ([URL]?) -> Void) {
        guard inPlayer(frame), window.attachedSheet == nil else { completionHandler(nil); return }
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.json, UTType(filenameExtension: "gnevify") ?? .json]
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.beginSheetModal(for: window) { result in completionHandler(result == .OK ? panel.urls : nil) }
    }

    func webView(_ webView: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) {
        download.delegate = self
    }

    // Export is a user-requested blob download from the bundled page, not general browsing.
    func download(_ download: WKDownload, decideDestinationUsing response: URLResponse,
                  suggestedFilename: String, completionHandler: @escaping (URL?) -> Void) {
        guard window.attachedSheet == nil else { completionHandler(nil); return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.json]
        panel.nameFieldStringValue = (suggestedFilename as NSString).lastPathComponent
        panel.beginSheetModal(for: window) { [weak self] result in
            guard let self, result == .OK, let destination = panel.url else { completionHandler(nil); return }
            let temporary = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            self.downloads[download] = (temporary, destination)
            completionHandler(temporary)
        }
    }

    func downloadDidFinish(_ download: WKDownload) {
        guard let paths = downloads.removeValue(forKey: download) else { return }
        defer { try? FileManager.default.removeItem(at: paths.temporary) }
        do {
            let data = try Data(contentsOf: paths.temporary)
            try data.write(to: paths.destination, options: .atomic)
        } catch { alert("Не удалось сохранить плейлист.") }
    }

    func download(_ download: WKDownload, didFailWithError error: Error, resumeData: Data?) {
        guard let paths = downloads.removeValue(forKey: download) else { return }
        try? FileManager.default.removeItem(at: paths.temporary)
        if (error as NSError).code != NSURLErrorCancelled { alert("Не удалось сохранить плейлист.") }
    }

    private func alert(_ message: String) {
        if smoke { fputs("\(message)\n", stderr); exit(1) }
        let alert = NSAlert()
        alert.messageText = "GNEVIFY"
        alert.informativeText = message
        alert.addButton(withTitle: "OK")
        if let window, window.attachedSheet == nil { alert.beginSheetModal(for: window, completionHandler: nil) }
    }

    @objc private func showWindow() {
        window.makeKeyAndOrderFront(nil)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    @objc private func configureCatalog() {
        guard window.attachedSheet == nil else { return }
        showWindow()
        let dialog = NSAlert()
        dialog.messageText = "Каталог"
        dialog.informativeText = "Введи разрешённый публичный Client ID каталога. Оставь поле пустым, чтобы отключить каталог. Плеер будет перезагружен."
        dialog.addButton(withTitle: "Сохранить")
        dialog.addButton(withTitle: "Отмена")
        let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 300, height: 24))
        field.stringValue = UserDefaults.standard.string(forKey: Self.clientKey) ?? ""
        dialog.accessoryView = field
        dialog.window.initialFirstResponder = field
        dialog.beginSheetModal(for: window) { [weak self] response in
            guard let self, response == .alertFirstButtonReturn else { return }
            let id = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            guard id.isEmpty || Self.validClient(id) else {
                self.alert("Client ID должен содержать 32 латинские буквы или цифры.")
                return
            }
            UserDefaults.standard.set(id, forKey: Self.clientKey)
            self.installCatalogConfig(on: self.browser.configuration.userContentController)
            self.loadPlayer()
        }
    }

    private func presentUpdate(_ notice: Updates.Notice) {
        guard updatePageReady, isPlayer(browser.url) else { pendingUpdate = notice; return }
        pendingUpdate = nil
        let script: String
        let arguments: [String: Any]
        switch notice {
        case let .feed(json, interactive):
            script = "window.GnevifyUpdates?.fromFeed(json, version, interactive);"
            arguments = ["json": json, "interactive": interactive,
                         "version": Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""]
        case let .sparkle(version):
            script = """
                window.GnevifyUpdates?.sparkle(version, () => {
                    window.webkit.messageHandlers.gnevifyOpenSparkle.postMessage('open');
                });
                """
            arguments = ["version": version]
        case .clear:
            script = "window.GnevifyUpdates?.clear();"
            arguments = [:]
        }
        browser.callAsyncJavaScript(script, arguments: arguments, in: nil, in: Self.updateWorld, completionHandler: nil)
    }

    @objc private func checkForUpdates() {
        if !smoke { updates.check(interactive: true) }
    }

    private func playerAction(_ script: String) {
        guard browser != nil, isPlayer(browser.url) else { return }
        browser.evaluateJavaScript(script, completionHandler: nil)
    }

    @objc private func search() { playerAction("document.querySelector('button[data-view=search]')?.click(); document.getElementById('search-input')?.focus();") }
    @objc private func player() { playerAction("window.GnevifyWidgetCommand?.('open');") }
    @objc private func toggle() { playerAction("window.GnevifyWidgetCommand?.('toggle');") }
    @objc private func next() { playerAction("window.GnevifyWidgetCommand?.('next');") }
    @objc private func previous() { playerAction("document.getElementById('now-prev')?.click();") }

    private func installMenus() {
        let app = NSApplication.shared
        let main = NSMenu()
        func menu(_ name: String) -> NSMenu {
            let holder = NSMenuItem(title: name, action: nil, keyEquivalent: "")
            let child = NSMenu(title: name)
            main.addItem(holder)
            holder.submenu = child
            return child
        }
        func item(_ menu: NSMenu, _ title: String, _ action: Selector, _ key: String = "", target: AnyObject? = nil) {
            menu.addItem(withTitle: title, action: action, keyEquivalent: key).target = target
        }
        let application = menu("GNEVIFY")
        item(application, "О GNEVIFY", #selector(NSApplication.orderFrontStandardAboutPanel(_:)), target: app)
        item(application, "Проверить обновления…", #selector(checkForUpdates), target: self)
        item(application, "Настроить каталог…", #selector(configureCatalog), ",", target: self)
        application.addItem(.separator())
        item(application, "Скрыть GNEVIFY", #selector(NSApplication.hide(_:)), "h", target: app)
        item(application, "Завершить GNEVIFY", #selector(NSApplication.terminate(_:)), "q", target: app)
        let edit = menu("Правка")
        item(edit, "Вырезать", #selector(NSText.cut(_:)), "x")
        item(edit, "Копировать", #selector(NSText.copy(_:)), "c")
        item(edit, "Вставить", #selector(NSText.paste(_:)), "v")
        item(edit, "Выделить всё", #selector(NSText.selectAll(_:)), "a")
        let playback = menu("Плеер")
        item(playback, "Найти музыку", #selector(search), "f", target: self)
        item(playback, "Открыть плеер", #selector(player), "l", target: self)
        item(playback, "Воспроизвести / пауза", #selector(toggle), "p", target: self)
        item(playback, "Предыдущий трек", #selector(previous), "[", target: self)
        item(playback, "Следующий трек", #selector(next), "]", target: self)
        let windows = menu("Окно")
        item(windows, "Свернуть", #selector(NSWindow.performMiniaturize(_:)), "m")
        item(windows, "Закрыть", #selector(NSWindow.performClose(_:)), "w")
        app.windowsMenu = windows
        app.mainMenu = main
    }
}

@MainActor
private final class RequestHandler: NSObject, WKScriptMessageHandler {
    private weak var owner: GnevifyApp?

    init(_ owner: GnevifyApp) { self.owner = owner }

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        owner?.request(message)
    }
}
