import SwiftUI

struct OverviewPage: View {
    let overview: Overview
    let enter: (String) -> Void

    var body: some View {
        Total(overview: overview)
        Card(title: "Places") {
            ForEach(overview.places, id: \.id) { place in
                Button { enter(place.id) } label: { UsageRow(usage: place.usage, icon: place.kind.icon) }
                    .buttonStyle(.plain)
                    .accessibilityHint("Shows it on the map")
            }
        }
        Card(title: "File types") {
            ForEach(overview.types, id: \.name) { UsageRow(usage: $0) }
        }
        Note("Updated \(Date(timeIntervalSince1970: TimeInterval(overview.scannedAt)).formatted(.relative(presentation: .named)))")
    }
}

struct Card<Content: View>: View {
    var title: String?
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            if let title { Text(title).font(.inter(17, semibold: true)) }
            content
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.card, in: RoundedRectangle(cornerRadius: 12))
    }
}

struct ScanCard: View {
    let model: SiftModel
    let scanning: (text: String, fraction: Float)

    var body: some View {
        Card {
            if model.shown == nil {
                Note("Reading your Drive for the first time. This takes a while with many files. Keep Sift open meanwhile. Later, only what changed is read.")
            }
            if scanning.fraction < 0 { ProgressView().progressViewStyle(.linear) } else {
                ProgressView(value: min(scanning.fraction, 1))
            }
            HStack {
                Text(scanning.text)
                Spacer()
                Button("Stop") { model.stopScan() }
            }
        }
    }
}

private struct Total: View {
    let overview: Overview

    var body: some View {
        Card {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(overview.drive).font(.display(34))
                Note("in Drive")
            }
            Bar(share: overview.usedShare)
            Note("Your Proton account uses \(overview.used) of \(overview.quota), with mail and everything else.")
            if !overview.incomplete.isEmpty {
                Text(overview.incomplete).font(.inter(14)).foregroundStyle(Palette.copper)
            }
        }
    }
}

private struct UsageRow: View {
    let usage: Usage
    var icon: String?

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            if let icon { Image(systemName: icon).foregroundStyle(Palette.accentInk).frame(width: 24) }
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text(usage.name)
                    Spacer()
                    Text(usage.size).font(.inter(15, semibold: true))
                }
                Bar(share: usage.share)
                Note(usage.detail)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

/// What a bar shows stands next to it as text, so VoiceOver skips it.
private struct Bar: View {
    let share: Float

    var body: some View {
        GeometryReader { space in
            Capsule().fill(Palette.track)
            Capsule().fill(Palette.accent).frame(width: space.size.width * CGFloat(min(max(share, 0), 1)))
        }
        .frame(height: 6)
        .accessibilityHidden(true)
    }
}

private extension PlaceKind {
    var icon: String {
        switch self {
        case .myFiles: "folder"
        case .photos: "photo"
        case .windows, .linux: "desktopcomputer"
        case .mac: "laptopcomputer"
        case .trash: "trash"
        }
    }
}
