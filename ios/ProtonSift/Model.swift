import Foundation
import Observation
import UIKit

enum Screen: Equatable {
    case starting, signIn(SignIn), locked, open
}

enum Tab: Hashable { case overview, map, chunks, duplicates, trash }

/// What the pages show of the index.
struct Shown: Sendable {
    let overview: Overview
    let chunks: [BigChunk]
    let duplicates: Duplicates
    let trash: TrashPage
    let emptyFolders: EmptyFolders
}

/// An action that waits for an answer.
struct Asked {
    let action: Action
    let question: Question
}

let nothingWaits = Queue(waiting: "", said: "", canUndo: false, problem: "", paused: false)

/// What the screens show. Every call into Rust that can wait runs on a queue.
@MainActor @Observable
final class SiftModel {
    private(set) var screen = Screen.starting
    private(set) var shown: Shown?
    var tab = Tab.overview
    /// The folder on the map, or `nil` for the whole Drive.
    private(set) var folder: String?
    /// `nil` when no scan runs. A negative fraction means the end is not known.
    private(set) var scanning: (text: String, fraction: Float)?
    private(set) var busy = false
    var problem: String?

    /// The question on screen.
    var asked: Asked?
    /// The actions that wait, and what was done.
    private(set) var queue = nothingWaits
    /// Whether waiting actions are being done.
    private(set) var working = false
    /// An answer that is not about an action.
    var notice: String?
    /// The file chosen on the map.
    var chosen: String?
    /// What was picked on the map to go together, or `nil` when nothing is
    /// being picked.
    private(set) var picked: Set<String>?
    /// What is on its way to another folder.
    var moving: String?
    /// Copies whose tick was changed by hand.
    private(set) var flipped: Set<String> = []

    private let secrets = KeychainSecretStore()
    private var sift: Sift?
    private var leftAt: Date?
    /// The folders down to the one on the map, itself included.
    private var way: [String] = []
    /// Asks iOS for the time to finish what waits after the app left.
    private var finishing = UIBackgroundTaskIdentifier.invalid
    /// So that an older state never replaces a newer one.
    private nonisolated static let inOrder = DispatchQueue(label: "io.narl.protonsift.read", qos: .userInitiated)

    /// How long the app may be away before it locks.
    private static let grace: TimeInterval = 60

    func start() {
        guard sift == nil else { return }
        let secrets = secrets
        act {
            let sift = try Sift(dataDir: Self.dataDirectory(), secrets: secrets)
            return (sift, try sift.status())
        } then: { (started: (Sift, Status)) in
            self.sift = started.0
            #if DEBUG
            // What the launch check in scripts/mobile.sh waits for.
            FileHandle.standardError.write(Data("Sift started\n".utf8))
            #endif
            switch started.1 {
            case .signedOut: self.screen = .signIn(.done)
            case .locked:
                self.screen = .locked
                self.unlock()
            case .open: self.opened()
            }
        }
    }

    /// Private to the app, in no backup, and unreadable while the device is
    /// locked.
    private nonisolated static func dataDirectory() throws -> String {
        var url = try FileManager.default.url(
            for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
        ).appendingPathComponent("Index", isDirectory: true)
        try FileManager.default.createDirectory(
            at: url, withIntermediateDirectories: true, attributes: [.protectionKey: FileProtectionType.complete])
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try url.setResourceValues(values)
        return url.path
    }

    func signIn(username: String, password: String, answer: String, withoutPasscode: Bool) {
        guard let sift else { return }
        secrets.allowWithoutPasscode = withoutPasscode
        act {
            try sift.signIn(username: username, password: password, answer: answer)
        } then: { next in
            if next == .done { self.opened() } else { self.screen = .signIn(next) }
        } failed: {
            // A code is used up by a try. A mailbox password is not.
            if self.screen != .signIn(.mailboxPassword) { self.screen = .signIn(.done) }
        }
    }

    func cancelSignIn() {
        sift?.cancelSignIn()
        problem = nil
        screen = .signIn(.done)
    }

    func unlock() {
        guard let sift else { return start() }
        act { try sift.unlock() } then: { self.opened() }
    }

    private func opened() {
        // The keys are in memory now. The next unlock asks again.
        secrets.forgetPresence()
        screen = .open
        scan(fromStart: false)
    }

    func scan(fromStart: Bool) {
        work { sift, listener in try sift.scan(fromStart: fromStart, listener: listener) }
    }

    /// Read the checksums that duplicates are found by.
    func compare() {
        work { sift, listener in try sift.compare(listener: listener) }
    }

    /// Do it, after a question where one is needed.
    func ask(_ action: Action) {
        guard let sift else { return }
        if let question = sift.question(action: action) {
            asked = Asked(action: action, question: question)
        } else {
            perform(action)
        }
    }

    func perform(_ action: Action) {
        chosen = nil
        picked = nil
        if case .move = action { moving = nil }
        change { try $0.add(action: action) }
    }

    func undo() { change { try $0.undo() } }

    func dismiss() { change { $0.dismiss() } }

    func forgetWaiting() { change { $0.forgetWaiting() } }

    func tryAgain() { change { _ in } }

    /// Change what waits, show it at once, and see that it gets done.
    private func change(_ what: @escaping @Sendable (Sift) throws -> Void) {
        guard let sift else { return }
        notice = nil
        Task {
            if case .failure(let error) = await Self.run(on: Self.inOrder, { try what(sift) }) {
                problem = Self.said(error)
            }
            await show(sift)
            guard !working, screen == .open else { return }
            working = true
            var failed = false
            var again = true
            while again {
                let step = await Self.run { try sift.work() }
                await show(sift)
                switch step {
                case .success(let more):
                    failed = false
                    again = more || !queue.waiting.isEmpty
                case .failure:
                    // Something new can have been added since it failed. That
                    // is worth one more try.
                    again = !failed && !queue.paused
                    failed = true
                }
                again = again && screen == .open
            }
            working = false
            finished()
        }
    }

    /// Look for older versions of a file, and ask whether they can go.
    func findVersions(_ file: String) {
        guard let sift else { return }
        act { try sift.findVersions(file: file) } then: { found in
            guard self.screen == .open else { return }
            if let found { self.ask(found) } else {
                self.notice = "This file has no older versions."
            }
        }
    }

    /// Pick several things on the map, starting with the chosen file.
    func startPicking() {
        picked = chosen.map { [$0] } ?? []
        chosen = nil
    }

    func stopPicking() { picked = nil }

    /// Pick this one too, or no longer.
    func pick(_ id: String) {
        if picked == nil { startPicking() } else if picked?.contains(id) == true {
            picked?.remove(id)
            return
        }
        picked?.insert(id)
    }

    /// What was picked, in words.
    func said(ofPicked ids: Set<String>) -> String { sift?.picked(picked: Array(ids)) ?? "" }

    func flip(_ copy: String) {
        if flipped.remove(copy) == nil { flipped.insert(copy) }
    }

    func item(_ id: String) -> Item? { sift?.item(id: id) }

    func canMove(_ id: String, to folder: String) -> Bool { sift?.canMove(id: id, to: folder) ?? false }

    private func work(_ run: @escaping @Sendable (Sift, ScanListener) throws -> Void) {
        guard let sift, scanning == nil else { return }
        scanning = ("Starting", -1)
        problem = nil
        let listener = Listener { [weak self] text, fraction in
            Task { @MainActor in
                if self?.scanning != nil { self?.scanning = (text, fraction) }
            }
        }
        Task {
            // What is known already shows while the scan runs.
            await show(sift)
            let result = await Self.run { try run(sift, listener) }
            scanning = nil
            guard screen == .open else { return }
            if case .failure(let error) = result {
                if case SiftError.Stopped = error {} else { problem = Self.said(error) }
            }
            await show(sift)
        }
    }

    private func show(_ sift: Sift) async {
        let read = await Self.run(on: Self.inOrder) { () -> (Queue, Shown?) in
            let queue = sift.queue()
            guard let overview = try sift.overview(), let duplicates = try sift.duplicates(),
                  let trash = try sift.trash() else {
                return (queue, nil)
            }
            let chunks = sift.chunks(now: Int64(Date.now.timeIntervalSince1970))
            return (queue, Shown(overview: overview, chunks: chunks, duplicates: duplicates, trash: trash,
                                 emptyFolders: sift.emptyFolders()))
        }
        // Not after a lock that came in between.
        guard case .success(let (queue, found)) = read, screen == .open else { return }
        self.queue = queue
        guard let found else { return }
        shown = found
        // The folder on the map can be gone after an update, or in the trash.
        let next = sift.nearest(way: way)
        if next != folder {
            folder = next
            chosen = nil
            picked = nil
        }
        way = next.map { trail($0).map(\.id) } ?? []
        picked = picked?.filter { item($0)?.canTrash == true }
    }

    func map(_ size: CGSize) -> [MapTile] {
        sift?.map(folder: folder, width: Float(size.width), height: Float(size.height)) ?? []
    }

    func trail(_ folder: String) -> [Crumb] { sift?.trail(folder: folder) ?? [] }

    /// Show a folder on the map, or the whole Drive.
    func enter(_ next: String?) {
        folder = next
        way = next.map { trail($0).map(\.id) } ?? []
        chosen = nil
        picked = nil
        tab = .map
    }

    func stopScan() { sift?.stopScan() }

    private func closed(_ next: Screen) {
        shown = nil
        folder = nil
        way = []
        asked = nil
        queue = nothingWaits
        notice = nil
        chosen = nil
        picked = nil
        moving = nil
        flipped = []
        tab = .overview
        screen = next
    }

    func lock() {
        guard let sift, screen == .open else { return }
        closed(.locked)
        sift.lock()
    }

    func lockAndWipe() {
        guard let sift else { return }
        closed(.locked)
        act { try sift.lockAndWipe() } then: {}
    }

    func signOut() {
        guard let sift else { return }
        closed(.locked)
        act { try sift.signOut() } then: { self.screen = .signIn(.done) }
    }

    /// iOS suspends the app soon after it leaves, so a timer would not run.
    /// Without a scan or waiting actions to finish it locks at once.
    func left() {
        if scanning != nil {
            leftAt = .now
        } else if working {
            leftAt = .now
            finishing = UIApplication.shared.beginBackgroundTask { [weak self] in
                MainActor.assumeIsolated { self?.finished() }
            }
        } else {
            lock()
        }
    }

    /// What waited is done, or iOS gives it no more time.
    private func finished() {
        guard finishing != .invalid else { return }
        if leftAt != nil { lock() }
        UIApplication.shared.endBackgroundTask(finishing)
        finishing = .invalid
    }

    func returned() {
        if let leftAt, Date.now.timeIntervalSince(leftAt) >= Self.grace { lock() }
        leftAt = nil
        finished()
    }

    private func act<T: Sendable>(
        _ work: @escaping @Sendable () throws -> T,
        then: @escaping @MainActor (T) -> Void,
        failed: @escaping @MainActor () -> Void = {}
    ) {
        guard !busy else { return }
        busy = true
        problem = nil
        Task {
            let result = await Self.run(work)
            busy = false
            switch result {
            case .success(let value): then(value)
            case .failure(let error):
                problem = Self.said(error)
                failed()
            }
        }
    }

    private nonisolated static func run<T: Sendable>(
        on queue: DispatchQueue = .global(qos: .userInitiated), _ work: @escaping @Sendable () throws -> T
    ) async -> Result<T, Error> {
        await withCheckedContinuation { done in
            queue.async { done.resume(returning: Result(catching: work)) }
        }
    }

    /// Rust's words. Anything else gets none of its details shown.
    private static func said(_ error: Error) -> String {
        switch error {
        case SiftError.Failed(let detail), SiftError.Stopped(let detail), SiftError.SessionEnded(let detail):
            detail
        default: "Something went wrong. Try again."
        }
    }
}

private final class Listener: ScanListener, @unchecked Sendable {
    private let report: @Sendable (String, Float) -> Void
    init(_ report: @escaping @Sendable (String, Float) -> Void) { self.report = report }
    func progress(text: String, fraction: Float) { report(text, fraction) }
}
