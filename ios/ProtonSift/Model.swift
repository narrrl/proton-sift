import Foundation
import Observation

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
    /// What the last action did, until it is closed.
    var outcome: Outcome?
    /// The file chosen on the map.
    var chosen: String?
    /// What is on its way to another folder.
    var moving: String?
    /// Copies whose tick was changed by hand.
    private(set) var flipped: Set<String> = []

    /// Whether an action can start now.
    var idle: Bool { scanning == nil && !busy }

    private let secrets = KeychainSecretStore()
    private var sift: Sift?
    private var leftAt: Date?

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
        guard let sift, scanning == nil else { return }
        if let question = sift.question(action: action) {
            asked = Asked(action: action, question: question)
        } else {
            perform(action)
        }
    }

    func undo() {
        guard scanning == nil, let ids = outcome?.undo, !ids.isEmpty else { return }
        perform(.restore(ids: ids))
    }

    func perform(_ action: Action) {
        outcome = nil
        chosen = nil
        if case .move = action { moving = nil }
        work { [weak self] sift, listener in
            let done = try sift.act(action: action, listener: listener)
            Task { @MainActor in
                if self?.screen == .open { self?.outcome = done }
            }
        }
    }

    /// Look for older versions of a file, and ask whether they can go.
    func findVersions(_ file: String) {
        guard let sift else { return }
        act { try sift.findVersions(file: file) } then: { found in
            guard self.screen == .open else { return }
            if let found { self.ask(found) } else {
                self.outcome = Outcome(said: "This file has no older versions.", undo: [])
            }
        }
    }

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
        let read = await Self.run {
            guard let overview = try sift.overview(), let duplicates = try sift.duplicates(),
                  let trash = try sift.trash() else {
                return Shown?.none
            }
            let chunks = sift.chunks(now: Int64(Date.now.timeIntervalSince1970))
            return Shown(overview: overview, chunks: chunks, duplicates: duplicates, trash: trash,
                         emptyFolders: sift.emptyFolders())
        }
        // Not after a lock that came in between.
        guard case .success(let found?) = read, screen == .open else { return }
        shown = found
        // The folder on the map can be gone after an update.
        if let folder, trail(folder).isEmpty { self.folder = nil }
    }

    func map(_ size: CGSize) -> [MapTile] {
        sift?.map(folder: folder, width: Float(size.width), height: Float(size.height)) ?? []
    }

    func trail(_ folder: String) -> [Crumb] { sift?.trail(folder: folder) ?? [] }

    /// Show a folder on the map, or the whole Drive.
    func enter(_ next: String?) {
        folder = next
        chosen = nil
        tab = .map
    }

    func stopScan() { sift?.stopScan() }

    private func closed(_ next: Screen) {
        shown = nil
        folder = nil
        asked = nil
        outcome = nil
        chosen = nil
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
    /// Without a scan to finish it locks at once.
    func left() {
        if scanning == nil { lock() } else { leftAt = .now }
    }

    func returned() {
        if let leftAt, Date.now.timeIntervalSince(leftAt) >= Self.grace { lock() }
        leftAt = nil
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
        _ work: @escaping @Sendable () throws -> T
    ) async -> Result<T, Error> {
        await withCheckedContinuation { done in
            DispatchQueue.global(qos: .userInitiated).async { done.resume(returning: Result(catching: work)) }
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
