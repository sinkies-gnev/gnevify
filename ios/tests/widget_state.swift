import Foundation

@main
struct WidgetStateTests {
    static func main() throws {
        let now = Date(timeIntervalSince1970: 10000)
        let group = "group.com.gnevify.ios"
        precondition(WidgetState.groupIdentifier(base: group, provisioned: ["group.other", group + ".TEAM"]) == group + ".TEAM")
        precondition(WidgetState.groupIdentifier(base: group, provisioned: ["group.other"]) == group)

        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: directory) }
        let file = directory.appendingPathComponent("now-playing.json")
        let playing = #"{"title":"  Track  ","artist":"Artist","playing":true,"art":"https://example.test/a"}"#
        let heartbeat = #"{"title":"Track","artist":"Artist","playing":true,"art":null}"#
        let paused = #"{"title":"Track","artist":"Artist","playing":false}"#
        let invalid = #"{"title":"Track","artist":"Artist","playing":1}"#
        let clear = #"{"title":null,"artist":"","playing":false,"art":null}"#

        let initial = try WidgetState.update(playing, at: file, now: now)
        precondition(initial)
        precondition(WidgetState.read(at: file, now: now)?.track == .init(title: "Track", artist: "Artist", playing: true))
        let duplicate = try WidgetState.update(heartbeat, at: file, now: now.addingTimeInterval(1))
        precondition(!duplicate)
        let malformed = try WidgetState.update(invalid, at: file, now: now)
        precondition(!malformed && WidgetState.read(at: file, now: now)?.track.playing == true)
        let pause = try WidgetState.update(paused, at: file, now: now)
        precondition(pause && WidgetState.read(at: file, now: now)?.track.playing == false)
        precondition(WidgetState.read(at: file, now: now.addingTimeInterval(WidgetState.lifetime)) == nil)
        let refresh = try WidgetState.update(paused, at: file, now: now.addingTimeInterval(WidgetState.heartbeatInterval))
        precondition(refresh && WidgetState.read(at: file, now: now.addingTimeInterval(WidgetState.lifetime)) != nil)
        let cleared = try WidgetState.update(clear, at: file, now: now)
        precondition(cleared && WidgetState.read(at: file, now: now) == nil)
        let redundantClear = try WidgetState.update(clear, at: file, now: now)
        precondition(!redundantClear)
        print("Widget state shares snapshots, deduplicates, expires, and clears.")
    }
}
