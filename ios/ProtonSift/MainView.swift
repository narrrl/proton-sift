import SwiftUI

struct MainView: View {
    @Bindable var model: SiftModel

    var body: some View {
        TabView(selection: $model.tab) {
            Page(model: model, title: "Overview") { shown in
                OverviewPage(overview: shown.overview, enter: model.enter)
            }
            .tabItem { Label("Overview", systemImage: "chart.pie") }.tag(Tab.overview)
            MapPage(model: model)
                .tabItem { Label("Space map", systemImage: "square.grid.2x2") }.tag(Tab.map)
            Page(model: model, title: "Big chunks") { shown in
                ChunksPage(chunks: shown.chunks, enter: model.enter)
            }
            .tabItem { Label("Big chunks", systemImage: "sparkles") }.tag(Tab.chunks)
            Page(model: model, title: "Duplicates") { shown in
                DuplicatesPage(duplicates: shown.duplicates, idle: model.scanning == nil, compare: model.compare)
            }
            .tabItem { Label("Duplicates", systemImage: "doc.on.doc") }.tag(Tab.duplicates)
        }
        // A first scan can take longer than the screen stays on.
        .onChange(of: model.scanning != nil, initial: true) { _, on in
            UIApplication.shared.isIdleTimerDisabled = on
        }
        .onDisappear { UIApplication.shared.isIdleTimerDisabled = false }
    }
}

/// Everything that is not the map: a scrolling column under the bar.
private struct Page<Content: View>: View {
    let model: SiftModel
    let title: String
    @ViewBuilder let content: (Shown) -> Content

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 12) {
                    if let scanning = model.scanning { ScanCard(model: model, scanning: scanning) }
                    if let problem = model.problem {
                        Problem(text: problem).frame(maxWidth: .infinity, alignment: .leading)
                    }
                    if let shown = model.shown { content(shown) } else if model.scanning == nil {
                        Button("Read my Drive") { model.scan(fromStart: false) }.buttonStyle(.pill)
                    }
                }
                .frame(maxWidth: 640)
                .padding(16)
                .frame(maxWidth: .infinity)
            }
            .refreshable { model.scan(fromStart: false) }
            .background(Palette.page)
            .navigationTitle(title)
            .toolbar { Actions(model: model) }
        }
    }
}

private struct Actions: View {
    let model: SiftModel
    @State private var leaving = false

    var body: some View {
        Button { model.lock() } label: { Label("Lock", systemImage: "lock") }
        Menu {
            Button { model.scan(fromStart: true) } label: {
                Label("Read everything again", systemImage: "arrow.clockwise")
            }
            .disabled(model.scanning != nil)
            Button { model.lockAndWipe() } label: {
                Label("Lock and erase index", systemImage: "lock.trianglebadge.exclamationmark")
            }
            Button(role: .destructive) { leaving = true } label: {
                Label("Sign out", systemImage: "rectangle.portrait.and.arrow.right")
            }
        } label: { Label("More", systemImage: "ellipsis.circle") }
            .confirmationDialog("Sign out?", isPresented: $leaving, titleVisibility: .visible) {
                Button("Sign out", role: .destructive) { model.signOut() }
            } message: {
                Text("This erases the index, its key and your session from this device. Your Drive stays as it is.")
            }
    }
}

private struct MapPage: View {
    let model: SiftModel

    var body: some View {
        let trail = model.folder.map(model.trail) ?? []
        NavigationStack {
            VStack(alignment: .leading, spacing: 8) {
                if let scanning = model.scanning { ScanCard(model: model, scanning: scanning) }
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 4) {
                        Button("Drive") { model.enter(nil) }.disabled(trail.isEmpty)
                        ForEach(trail, id: \.id) { crumb in
                            Image(systemName: "chevron.right").font(.caption).foregroundStyle(Palette.muted)
                            Button(crumb.name) { model.enter(crumb.id) }.disabled(crumb.id == model.folder)
                        }
                    }
                    .frame(minHeight: 44)
                }
                .defaultScrollAnchor(.trailing)
                GeometryReader { space in
                    if model.shown != nil {
                        ForEach(Array(model.map(space.size).enumerated()), id: \.offset) { _, tile in
                            TileView(tile: tile, enter: model.enter)
                        }
                    }
                }
            }
            .padding(.horizontal, 16).padding(.bottom, 12)
            .background(Palette.page)
            .navigationTitle("Space map").navigationBarTitleDisplayMode(.inline)
            .toolbar { Actions(model: model) }
        }
    }
}

private struct TileView: View {
    let tile: MapTile
    let enter: (String?) -> Void

    var body: some View {
        Button { enter(tile.folder) } label: {
            VStack(alignment: .leading, spacing: 2) {
                // Half a line of text helps nobody.
                if tile.width > 44 && tile.height > 26 {
                    Text(tile.name).font(.inter(12, semibold: true)).lineLimit(tile.height > 80 ? 2 : 1)
                    if tile.height > 48 { Text(tile.size).font(.inter(11)).lineLimit(1) }
                }
            }
            .padding(.horizontal, 6).padding(.vertical, 4)
            .frame(width: CGFloat(max(tile.width - 2, 1)), height: CGFloat(max(tile.height - 2, 1)),
                   alignment: .topLeading)
            .background(tile.folder == nil ? Palette.track : Palette.accentDim, in: RoundedRectangle(cornerRadius: 4))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(tile.folder == nil)
        .offset(x: CGFloat(tile.x), y: CGFloat(tile.y))
        .accessibilityLabel("\(tile.name), \(tile.size)")
    }
}

private struct ChunksPage: View {
    let chunks: [BigChunk]
    let enter: (String) -> Void

    var body: some View {
        if chunks.isEmpty {
            Card { Note("Nothing big that looks like it could go.") }
        } else {
            Note("What would free the most space and is least likely to be missed comes first. Nothing is counted twice.")
            Card {
                ForEach(chunks, id: \.id) { chunk in
                    HStack(spacing: 12) {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(chunk.name)
                            Note(chunk.why)
                        }
                        Spacer()
                        Text(chunk.size).font(.inter(15, semibold: true))
                        if chunk.folder {
                            Button { enter(chunk.id) } label: { Image(systemName: "chevron.right") }
                                .accessibilityLabel("Show \(chunk.name) on the map")
                        }
                    }
                }
            }
        }
    }
}

private struct DuplicatesPage: View {
    let duplicates: Duplicates
    let idle: Bool
    let compare: () -> Void

    var body: some View {
        Card {
            Text(duplicates.summary)
            if duplicates.unread {
                Note("Sift asks Proton for the checksums of these files. It does not download them. You can stop at any time and go on later.")
                Button("Compare files", action: compare).buttonStyle(.pill).disabled(!idle)
            }
        }
        ForEach(duplicates.sets, id: \.copies.first?.id) { set in
            Card {
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text(set.copies.first?.name ?? "").font(.inter(15, semibold: true))
                        Spacer()
                        Text("\(set.extra) extra")
                    }
                    ForEach(Array(set.copies.enumerated()), id: \.element.id) { n, copy in
                        Note(n == 0 ? "Keep: \(copy.place). \(set.keep)" : "Copy: \(copy.place) › \(copy.name)")
                    }
                }
            }
        }
        Note("Files under 1 MB, files with older versions and files without a checksum can be missing.")
    }
}
