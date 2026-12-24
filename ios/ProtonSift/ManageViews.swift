import SwiftUI

/// What waits, and what was done. People can go on meanwhile.
struct Waiting: View {
    let model: SiftModel

    var body: some View {
        let queue = model.queue
        if let notice = model.notice { said(notice) { model.notice = nil } }
        if !queue.waiting.isEmpty {
            Card {
                if !queue.paused { ProgressView().progressViewStyle(.linear) }
                Text(queue.waiting)
                if queue.paused {
                    Problem(text: queue.problem)
                    HStack(spacing: 20) {
                        Spacer()
                        Button("Leave as it was") { model.forgetWaiting() }
                        Button("Try again") { model.tryAgain() }
                    }
                    .disabled(model.working)
                } else { Note("You can go on meanwhile.") }
            }
        }
        if !queue.paused && !queue.problem.isEmpty { said(queue.problem) { model.dismiss() } }
        if !queue.said.isEmpty {
            said(queue.said, undo: queue.canUndo ? { model.undo() } : nil) { model.dismiss() }
        }
    }

    private func said(
        _ text: String, undo: (() -> Void)? = nil, close: @escaping () -> Void
    ) -> some View {
        Card {
            Text(text)
            HStack(spacing: 20) {
                Spacer()
                if let undo { Button("Undo", action: undo) }
                Button("Close", action: close)
            }
        }
    }
}

/// What can be done with the chosen file or the open folder.
struct ItemBar: View {
    private enum Naming { case rename, folder }

    let model: SiftModel
    @State private var naming: Naming?
    @State private var named = ""
    @State private var name = ""

    var body: some View {
        if let moving = model.moving {
            VStack(alignment: .leading, spacing: 8) {
                Note("Moving “\(model.item(moving)?.name ?? "")”. Open the folder it should go to.")
                HStack(spacing: 20) {
                    Button("Move here") {
                        if let folder = model.folder { model.ask(.move(id: moving, to: folder)) }
                    }
                    .disabled(!(model.folder.map { model.canMove(moving, to: $0) } ?? false))
                    Button("Cancel") { model.moving = nil }
                }
            }
        } else if let picked = model.picked {
            VStack(alignment: .leading, spacing: 8) {
                Text(model.said(ofPicked: picked)).font(.inter(15, semibold: true))
                HStack(spacing: 20) {
                    Button("Move to trash") { model.ask(.trash(ids: Array(picked))) }.disabled(picked.isEmpty)
                    Button("Cancel") { model.stopPicking() }
                }
            }
        } else if let item = (model.chosen ?? model.folder).flatMap({ model.item($0) }) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(item.name).font(.inter(15, semibold: true)).lineLimit(1)
                    Note(item.detail)
                }
                Spacer()
                if item.canPick || item.canHold || item.canChange || item.canTrash || item.computer {
                    Menu { actions(item) } label: { Label("Manage", systemImage: "slider.horizontal.3") }
                }
            }
            .alert(naming == .rename ? "Rename" : "New folder", isPresented: isNaming) {
                TextField("Name", text: $name)
                Button(naming == .rename ? "Rename" : "Create") { submit() }
                Button("Cancel", role: .cancel) {}
            }
        }
    }

    @ViewBuilder private func actions(_ item: Item) -> some View {
        if item.canPick {
            Button { model.startPicking() } label: { Label("Select", systemImage: "checkmark.circle") }
        }
        if item.canHold {
            Button { start(.folder, item.id, "") } label: { Label("New folder", systemImage: "folder.badge.plus") }
        }
        if item.canChange || item.computer {
            Button { start(.rename, item.id, item.name) } label: { Label("Rename", systemImage: "pencil") }
        }
        if item.canChange {
            Button {
                model.chosen = nil
                model.moving = item.id
            } label: { Label("Move", systemImage: "folder") }
        }
        if item.canChange && !item.folder {
            Button { model.findVersions(item.id) } label: {
                Label("Older versions", systemImage: "clock.arrow.circlepath")
            }
        }
        if item.canTrash {
            Button(role: .destructive) { model.ask(.trash(ids: [item.id])) } label: {
                Label("Move to trash", systemImage: "trash")
            }
        }
        if item.computer {
            Button(role: .destructive) { model.ask(.removeComputer(id: item.id)) } label: {
                Label("Remove computer", systemImage: "xmark.circle")
            }
        }
    }

    private var isNaming: Binding<Bool> {
        Binding { naming != nil } set: { if !$0 { naming = nil } }
    }

    private func start(_ what: Naming, _ id: String, _ old: String) {
        named = id
        name = old
        naming = what
    }

    private func submit() {
        model.ask(naming == .rename ? .rename(id: named, name: name) : .createFolder(parent: named, name: name))
    }
}

struct ChunksPage: View {
    let model: SiftModel
    let shown: Shown

    var body: some View {
        if shown.chunks.isEmpty {
            Card { Note("Nothing big that looks like it could go.") }
        } else {
            Note("What would free the most space and is least likely to be missed comes first. Nothing is counted twice.")
            Card { ForEach(shown.chunks, id: \.id) { ChunkRow(model: model, chunk: $0) } }
        }
        let empty = shown.emptyFolders
        if !empty.ids.isEmpty {
            Card(title: empty.ids.count == 1 ? "1 empty folder" : "\(empty.ids.count) empty folders") {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(Array(empty.examples.enumerated()), id: \.offset) { Note($0.element) }
                    if empty.ids.count > empty.examples.count {
                        Note("and \(empty.ids.count - empty.examples.count) more")
                    }
                }
                Button("Move to trash") { model.ask(.trash(ids: empty.ids)) }
            }
        }
    }
}

private struct ChunkRow: View {
    let model: SiftModel
    let chunk: BigChunk

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 12) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(chunk.name)
                    Note(chunk.why)
                }
                Spacer()
                Text(chunk.size).font(.inter(15, semibold: true))
            }
            HStack(spacing: 20) {
                Spacer()
                if chunk.folder && chunk.offer != .openTrash {
                    Button("Look inside") { model.enter(chunk.id) }
                }
                switch chunk.offer {
                case .trash: Button("Move to trash") { model.ask(.trash(ids: [chunk.id])) }
                case .versions: Button("Older versions") { model.findVersions(chunk.id) }.disabled(model.busy)
                case .openTrash: Button("Open trash") { model.tab = .trash }
                case .look: EmptyView()
                }
            }
        }
    }
}

struct DuplicatesPage: View {
    let model: SiftModel
    let duplicates: Duplicates

    var body: some View {
        let ticked = duplicates.sets.flatMap { $0.ticked(model.flipped) }
        Card {
            Text(duplicates.summary)
            if duplicates.unread {
                Note("Sift asks Proton for the checksums of these files. It does not download them. You can stop at any time and go on later.")
                Button("Compare files") { model.compare() }.buttonStyle(.pill).disabled(model.scanning != nil)
            }
            if !ticked.isEmpty {
                Button(ticked.count == 1 ? "Move 1 copy to the trash" : "Move \(ticked.count) copies to the trash") {
                    model.ask(.trashCopies(ids: ticked))
                }
                .buttonStyle(.pill)
            }
        }
        ForEach(duplicates.sets, id: \.copies.first?.id) { DuplicateCard(model: model, set: $0) }
        Note("Ticked copies go to the trash. Copies on computers, in Photos and shared ones are not ticked by themselves. Files under 1 MB, files with older versions and files without a checksum can be missing.")
    }
}

private extension DuplicateSet {
    /// The copies that go.
    func ticked(_ flipped: Set<String>) -> [String] {
        copies.filter { $0.suggested != flipped.contains($0.id) }.map(\.id)
    }
}

private struct DuplicateCard: View {
    let model: SiftModel
    let set: DuplicateSet

    var body: some View {
        let ticked = set.ticked(model.flipped)
        // One always stays, so the last one cannot be ticked.
        let last = ticked.count + 1 >= set.copies.count
        Card {
            HStack {
                Text(set.title).font(.inter(15, semibold: true))
                Spacer()
                Text("\(set.extra) extra")
            }
            ForEach(Array(set.copies.enumerated()), id: \.element.id) { n, copy in
                let goes = ticked.contains(copy.id)
                let stays = n == 0 && !goes && !ticked.isEmpty ? " stays. \(set.keep)" : ""
                Button { model.flip(copy.id) } label: {
                    HStack(spacing: 12) {
                        Image(systemName: goes ? "checkmark.square.fill" : "square")
                            .foregroundStyle(goes ? Palette.accentInk : Palette.muted)
                        Note("\(copy.place) › \(copy.name)\(stays)")
                    }
                    .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(!goes && last)
                .accessibilityAddTraits(goes ? .isSelected : [])
            }
        }
    }
}

struct TrashList: View {
    let model: SiftModel
    let trash: TrashPage

    var body: some View {
        Card {
            Text(trash.summary)
            if !trash.all.isEmpty {
                Button("Empty trash", role: .destructive) { model.ask(.delete(ids: trash.all)) }
                    .foregroundStyle(Palette.danger)
            }
        }
        if !trash.items.isEmpty {
            Card { ForEach(trash.items, id: \.id) { row($0) } }
        }
    }

    private func row(_ item: TrashedItem) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 12) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(item.name)
                    Note(item.since == 0 ? "In the trash" : "Trashed \(Date(timeIntervalSince1970: TimeInterval(item.since)).formatted(.relative(presentation: .named)))")
                }
                Spacer()
                Text(item.size).font(.inter(15, semibold: true))
            }
            HStack(spacing: 20) {
                Spacer()
                Button("Restore") { model.ask(.restore(ids: [item.id])) }
                Button("Delete") { model.ask(.delete(ids: [item.id])) }
            }
        }
    }
}
