import Foundation

struct WidgetTrack: Codable, Equatable {
    let title: String
    let artist: String
    let playing: Bool
}

struct WidgetSnapshot: Codable {
    let track: WidgetTrack
    let updatedAt: Date

    var expiry: Date { updatedAt.addingTimeInterval(WidgetState.lifetime) }
}

enum WidgetState {
    static let kind = "GNEVIFY.NowPlaying"
    static let openURL = URL(string: "gnevify://now-playing")!
    static let lifetime: TimeInterval = 30 * 60
    static let heartbeatInterval: TimeInterval = 5 * 60

    private struct Message: Decodable {
        let title: String?
        let artist: String
        let playing: Bool

        private enum CodingKeys: String, CodingKey { case title, artist, playing }

        init(from decoder: Decoder) throws {
            let values = try decoder.container(keyedBy: CodingKeys.self)
            guard values.contains(.title) else {
                throw DecodingError.keyNotFound(CodingKeys.title, .init(codingPath: decoder.codingPath, debugDescription: "Missing title"))
            }
            title = try values.decodeIfPresent(String.self, forKey: .title)
            artist = try values.decode(String.self, forKey: .artist)
            playing = try values.decode(Bool.self, forKey: .playing)
        }
    }

    static func groupIdentifier(base: String, provisioned: [String]) -> String {
        // AltStore rewrites both provisioned group identifiers and ALTAppGroups.
        provisioned.first { $0 == base || $0.hasPrefix(base + ".") } ?? base
    }

    #if os(iOS)
    static var sharedFile: URL? {
        guard let base = Bundle.main.object(forInfoDictionaryKey: "GnevifyWidgetAppGroup") as? String,
              base.hasPrefix("group.") else { return nil }
        let provisioned = Bundle.main.object(forInfoDictionaryKey: "ALTAppGroups") as? [String] ?? []
        let group = groupIdentifier(base: base, provisioned: provisioned)
        return FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)?
            .appendingPathComponent("gnevify-now-playing.json")
    }
    #endif

    static func read(at file: URL, now: Date = Date()) -> WidgetSnapshot? {
        guard let data = try? Data(contentsOf: file),
              let snapshot = try? JSONDecoder().decode(WidgetSnapshot.self, from: data),
              snapshot.expiry > now else { return nil }
        return snapshot
    }

    // Atomic replacement keeps the extension from seeing half-written snapshots.
    static func update(_ json: String, at file: URL, now: Date = Date()) throws -> Bool {
        guard json.utf8.count <= 16_384,
              let message = try? JSONDecoder().decode(Message.self, from: Data(json.utf8)) else { return false }
        let title = (message.title ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty else { return try clear(at: file) }
        let artist = message.artist.trimmingCharacters(in: .whitespacesAndNewlines)
        let track = WidgetTrack(title: String(title.prefix(160)), artist: String(artist.prefix(160)), playing: message.playing)
        if let old = read(at: file, now: now), old.track == track,
           now.timeIntervalSince(old.updatedAt) < heartbeatInterval { return false }
        let snapshot = WidgetSnapshot(track: track, updatedAt: now)
        try JSONEncoder().encode(snapshot).write(to: file, options: .atomic)
        return true
    }

    static func clear(at file: URL) throws -> Bool {
        do {
            try FileManager.default.removeItem(at: file)
            return true
        } catch let error as CocoaError where error.code == .fileNoSuchFile {
            return false
        }
    }
}
