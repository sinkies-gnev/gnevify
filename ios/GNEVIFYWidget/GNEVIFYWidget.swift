import SwiftUI
import WidgetKit

private struct NowPlayingEntry: TimelineEntry {
    let date: Date
    let track: WidgetTrack?
}

private struct NowPlayingProvider: TimelineProvider {
    func placeholder(in context: Context) -> NowPlayingEntry {
        NowPlayingEntry(date: Date(), track: nil)
    }

    func getSnapshot(in context: Context, completion: @escaping (NowPlayingEntry) -> Void) {
        let now = Date()
        completion(NowPlayingEntry(date: now, track: current(at: now)?.track))
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<NowPlayingEntry>) -> Void) {
        let now = Date()
        guard let snapshot = current(at: now) else {
            completion(Timeline(entries: [NowPlayingEntry(date: now, track: nil)], policy: .never))
            return
        }
        completion(Timeline(entries: [
            NowPlayingEntry(date: now, track: snapshot.track),
            NowPlayingEntry(date: snapshot.expiry, track: nil),
        ], policy: .never))
    }

    private func current(at date: Date) -> WidgetSnapshot? {
        guard let file = WidgetState.sharedFile else { return nil }
        return WidgetState.read(at: file, now: date)
    }
}

private struct NowPlayingView: View {
    let entry: NowPlayingEntry
    private let background = Color(.sRGB, white: 10.0 / 255.0, opacity: 1)
    private let secondary = Color(white: 0.68)

    var body: some View {
        Group {
            if #available(iOS 17, *) {
                content.containerBackground(for: .widget) { background }
            } else {
                content.padding(16).background(background)
            }
        }
        .widgetURL(WidgetState.openURL)
    }

    private var content: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 5) {
                Image(systemName: "waveform")
                    .accessibilityHidden(true)
                Text("GNEVIFY").fontWeight(.semibold)
            }
            .font(.caption2)
            .foregroundStyle(secondary)
            Spacer(minLength: 0)
            if let track = entry.track {
                Text(verbatim: track.title)
                    .font(.headline).lineLimit(2).minimumScaleFactor(0.8)
                if !track.artist.isEmpty {
                    Text(verbatim: track.artist)
                        .font(.caption).foregroundStyle(secondary).lineLimit(1)
                }
                Label {
                    Text(track.playing ? "Играет" : "Пауза")
                } icon: {
                    Image(systemName: track.playing ? "play.fill" : "pause.fill")
                        .accessibilityHidden(true)
                }
                .font(.caption2)
                .foregroundStyle(secondary)
                .lineLimit(1)
            } else {
                Text("Нет данных о треке")
                    .font(.headline).lineLimit(2).minimumScaleFactor(0.8)
                Text("Открыть плеер")
                    .font(.caption).foregroundStyle(secondary).lineLimit(1)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        .foregroundStyle(.white)
        .accessibilityElement(children: .combine)
    }
}

@main
struct GNEVIFYWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: WidgetState.kind, provider: NowPlayingProvider()) { entry in
            NowPlayingView(entry: entry)
        }
        .configurationDisplayName("GNEVIFY")
        .description("Трек и состояние воспроизведения.")
        .supportedFamilies([.systemSmall, .systemMedium])
    }
}
