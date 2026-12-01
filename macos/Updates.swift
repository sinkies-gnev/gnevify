import Foundation
#if GNEVIFY_SPARKLE
import Sparkle
#endif

@MainActor
final class Updates: NSObject {
    enum Notice {
        case feed(String, interactive: Bool)
        case sparkle(String)
        case clear
    }

    private static let stableFeed = URL(string: "https://raw.githubusercontent.com/sinkies-gnev/gnevify/main/updates/stable.json")!
    private var checking = false
    private var foreground = false
    private var sparklePending = false
    private let present: (Notice) -> Void
    #if GNEVIFY_SPARKLE
    private var controller: SPUStandardUpdaterController?
    #endif

    init(present: @escaping (Notice) -> Void) {
        self.present = present
    }

    func start() {
        #if GNEVIFY_SPARKLE
        let updater = SPUStandardUpdaterController(startingUpdater: false, updaterDelegate: self, userDriverDelegate: self)
        do {
            try updater.updater.start()
            controller = updater
        } catch {
            NSLog("Sparkle could not start: %@", error.localizedDescription)
        }
        #endif
    }

    // CI exercises framework loading in the mounted bundle without starting a
    // network check or requiring any private key. The test bundle has scheduled checks off.
    func verifyEmbeddedUpdater() -> Bool {
        #if GNEVIFY_SPARKLE
        let probe = SPUStandardUpdaterController(startingUpdater: false, updaterDelegate: self, userDriverDelegate: self)
        guard let feed = probe.updater.feedURL,
              feed.absoluteString == (Bundle.main.object(forInfoDictionaryKey: "SUFeedURL") as? String) else { return false }
        do {
            try probe.updater.start()
            return probe.updater.canCheckForUpdates
        } catch {
            return false
        }
        #else
        return Bundle.main.object(forInfoDictionaryKey: "SUFeedURL") == nil
        #endif
    }

    func check(interactive: Bool) {
        #if GNEVIFY_SPARKLE
        if let controller {
            if controller.updater.canCheckForUpdates {
                if interactive { controller.checkForUpdates(nil) }
                else { controller.updater.checkForUpdatesInBackground() }
            }
            return
        }
        #endif
        if interactive { foreground = true }
        guard !checking else { return }
        checking = true
        Task {
            var feed = ""
            if let (status, body) = try? await SoundCloudRequest.response(for: Self.stableFeed),
               status == 200, body.utf8.count <= 65_536 {
                feed = body
            }
            checking = false
            let interactive = foreground
            foreground = false
            present(.feed(feed, interactive: interactive))
        }
    }

    func openSparkle() {
        guard sparklePending else { return }
        check(interactive: true)
    }
}

#if GNEVIFY_SPARKLE
extension Updates: SPUUpdaterDelegate, SPUStandardUserDriverDelegate {
    // Use the build-pinned appcast, not Sparkle's legacy SUFeedURL user default.
    func feedURLString(for updater: SPUUpdater) -> String? {
        Bundle.main.object(forInfoDictionaryKey: "SUFeedURL") as? String
    }

    var supportsGentleScheduledUpdateReminders: Bool { true }

    func standardUserDriverShouldHandleShowingScheduledUpdate(_ update: SUAppcastItem, andInImmediateFocus immediateFocus: Bool) -> Bool {
        false
    }

    func standardUserDriverWillHandleShowingUpdate(_ handleShowingUpdate: Bool, forUpdate update: SUAppcastItem, state: SPUUserUpdateState) {
        guard !handleShowingUpdate else { return }
        sparklePending = true
        present(.sparkle(update.displayVersionString))
    }

    func standardUserDriverDidReceiveUserAttention(forUpdate update: SUAppcastItem) {
        clearPendingUpdate()
    }

    func standardUserDriverWillFinishUpdateSession() {
        clearPendingUpdate()
    }

    private func clearPendingUpdate() {
        sparklePending = false
        present(.clear)
    }
}
#endif
