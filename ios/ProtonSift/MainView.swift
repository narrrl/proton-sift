import SwiftUI

struct MainView: View {
    @Bindable var model: SiftModel

    private var asking: Binding<Bool> {
        Binding { model.asked != nil } set: { if !$0 { model.asked = nil } }
    }

    var body: some View {
        TabView(selection: $model.tab) {
            Page(model: model, title: "Overview") { shown in
                OverviewPage(overview: shown.overview, enter: model.enter)
            }
            .tabItem { Label("Overview", systemImage: "chart.pie") }.tag(Tab.overview)
            MapPage(model: model)
                .tabItem { Label("Space map", systemImage: "square.grid.2x2") }.tag(Tab.map)
            Page(model: model, title: "Big chunks") { shown in
                ChunksPage(model: model, shown: shown)
            }
            .tabItem { Label("Big chunks", systemImage: "sparkles") }.tag(Tab.chunks)
            Page(model: model, title: "Duplicates") { shown in
                DuplicatesPage(model: model, duplicates: shown.duplicates)
            }
            .tabItem { Label("Duplicates", systemImage: "doc.on.doc") }.tag(Tab.duplicates)
            Page(model: model, title: "Trash") { shown in
                TrashList(model: model, trash: shown.trash)
            }
            .tabItem { Label("Trash", systemImage: "trash") }.tag(Tab.trash)
        }
        .alert(model.asked?.question.title ?? "", isPresented: asking, presenting: model.asked) { asked in
            Button(asked.question.confirm, role: asked.question.permanent ? .destructive : nil) {
                model.perform(asked.action)
            }
            Button("Cancel", role: .cancel) {}
        } message: { Text($0.question.text) }
        // A first scan can take longer than the screen stays on.
        .onChange(of: model.scanning != nil || model.working, initial: true) { _, on in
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
                    Waiting(model: model)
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
        let trail = model.folder.map { model.trail($0) } ?? []
        NavigationStack {
            VStack(alignment: .leading, spacing: 8) {
                if let scanning = model.scanning { ScanCard(model: model, scanning: scanning) }
                Problem(text: model.problem)
                Waiting(model: model)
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
                ItemBar(model: model)
                GeometryReader { space in
                    if model.shown != nil {
                        ForEach(Array(model.map(space.size).enumerated()), id: \.offset) { _, tile in
                            TileView(tile: tile, chosen: tile.id != nil && tile.id == model.chosen) {
                                if tile.folder { model.enter(tile.id) } else {
                                    model.chosen = model.chosen == tile.id ? nil : tile.id
                                }
                            }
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
    let chosen: Bool
    let press: () -> Void

    var body: some View {
        Button(action: press) {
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
            .background(tile.folder ? Palette.accentDim : Palette.track, in: RoundedRectangle(cornerRadius: 4))
            .overlay { if chosen { RoundedRectangle(cornerRadius: 4).strokeBorder(Palette.accent, lineWidth: 2) } }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        // The many small ones shown as one.
        .disabled(tile.id == nil)
        .offset(x: CGFloat(tile.x), y: CGFloat(tile.y))
        .accessibilityLabel("\(tile.name), \(tile.size)")
    }
}
