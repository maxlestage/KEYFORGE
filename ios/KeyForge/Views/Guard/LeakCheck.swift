import Foundation
import Observation

// La comparaison des mots de passe à une liste d'empreintes que l'utilisateur a téléchargée. Rien n'est
// envoyé. Le cœur tient sa file tout du long : l'avancement se lit à côté, et fermer le coffre l'arrête.

/// Où en est la lecture de la liste.
struct LeakProgress: Equatable, Sendable {
    var read: UInt64
    var total: UInt64

    var fraction: Double { total == 0 ? 0 : min(Double(read) / Double(total), 1) }
}

/// Une comparaison menée à son terme.
struct LeakOutcome: Equatable, Sendable {
    var report: LeakReport
    var names: [UUID: NamedSubject]
}

@MainActor
@Observable
final class LeakCheck {
    enum Phase: Equatable {
        case idle
        /// La liste arrive sur l'appareil, si elle est dans iCloud Drive.
        case preparing
        case reading(LeakProgress)
        case done(LeakOutcome)
        case cancelled
        /// Arrêtée par une erreur, ou par la fermeture du coffre.
        case stopped(String)
    }

    private(set) var phase = Phase.idle
    @ObservationIgnored private var stopper: LeakStopper?

    var isRunning: Bool {
        switch phase {
        case .preparing, .reading: true
        default: false
        }
    }

    /// Compare. `prepare` rend la liste lisible (la télécharge d'iCloud Drive) ; il peut bloquer.
    func start(
        _ list: URL, in vault: VaultStore, prepare: @escaping @Sendable (URL, LeakStopper) throws -> Void = { _, _ in }
    ) async {
        guard !isRunning else { return }
        let stopper = LeakStopper()
        self.stopper = stopper
        // Le coffre se ferme sans attendre la fin de la liste.
        vault.stopLongWork = { stopper.stop() }
        phase = .preparing
        do {
            let file = try await Task.detached(priority: .userInitiated) {
                try prepare(list, stopper)
                return try ListFile(url: list)
            }.value
            let outcome = try await compare(file, in: vault, stopper)
            phase = .done(outcome)
        } catch {
            phase = if stopper.isCancelledByUser {
                .cancelled
            } else if stopper.isStopped {
                .stopped("Le coffre s'est fermé pendant la comparaison. Elle est à reprendre du début.")
            } else {
                .stopped(error.localizedDescription)
            }
        }
        vault.stopLongWork = nil
        self.stopper = nil
    }

    private func compare(_ file: ListFile, in vault: VaultStore, _ stopper: LeakStopper) async throws -> LeakOutcome {
        phase = .reading(LeakProgress(read: 0, total: file.size))
        let watch = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(300))
                let read = await Task.detached(priority: .utility) { file.position() }.value
                guard !Task.isCancelled, let self, case .reading(let progress) = self.phase else { return }
                if let read, read > progress.read { self.phase = .reading(LeakProgress(read: read, total: file.size)) }
            }
        }
        defer { watch.cancel() }
        return try await vault.keepingOpen {
            try await vault.read { session in
                let report = try stopper.run(session) { try session.checkLeaks(list: file.url) }
                return LeakOutcome(report: report, names: try session.names(of: Set(report.exposed.map(\.item))))
            }
        }
    }

    /// Arrête la comparaison à la demande de l'utilisateur.
    func cancel() { stopper?.stop(byUser: true) }
}

/// De quoi arrêter une comparaison depuis un autre fil, qu'elle ait commencé ou non.
final class LeakStopper: @unchecked Sendable {
    struct Stopped: LocalizedError {
        var errorDescription: String? { "Comparaison arrêtée." }
    }

    private let lock = NSLock()
    private var session: KeyForgeSession?
    private var onStop: (@Sendable () -> Void)?
    private var stopped = false
    private var byUser = false

    var isStopped: Bool { lock.withLock { stopped } }
    var isCancelledByUser: Bool { lock.withLock { byUser } }

    /// Fait `body`, que `stop` pourra arrêter. À n'appeler que dans la file du cœur.
    func run<T>(_ session: KeyForgeSession, _ body: () throws -> T) throws -> T {
        try lock.withLock {
            if stopped { throw Stopped() }
            self.session = session
        }
        defer { lock.withLock { self.session = nil } }
        return try body()
    }

    /// Ce qu'il faut arrêter pendant que la liste arrive.
    func whenStopped(_ body: @escaping @Sendable () -> Void) {
        let isLate = lock.withLock {
            onStop = body
            return stopped
        }
        if isLate { body() }
    }

    func stop(byUser: Bool = false) {
        let action = lock.withLock {
            if !stopped { self.byUser = byUser }
            stopped = true
            return onStop
        }
        action?()
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            // Une demande arrivée avant que le cœur ne commence serait sans effet : la répéter.
            while let session = lock.withLock({ self.session }) {
                session.cancelLeakCheck()
                Thread.sleep(forTimeInterval: 0.05)
            }
        }
    }
}

/// La liste, et où le cœur en est de sa lecture : il ne le dit pas, mais le fichier qu'il a ouvert dans
/// ce processus porte sa position. La regarder ne la change pas.
struct ListFile: Sendable {
    let url: URL
    let size: UInt64
    private let device: Int
    private let number: UInt64

    init(url: URL) throws {
        var info = stat()
        guard stat(url.path, &info) == 0 else {
            throw CocoaError(errno == ENOENT ? .fileReadNoSuchFile : .fileReadNoPermission)
        }
        self.url = url
        size = UInt64(max(info.st_size, 0))
        (device, number) = Self.identity(info)
    }

    private static func identity(_ info: stat) -> (Int, UInt64) { (Int(truncatingIfNeeded: info.st_dev), UInt64(info.st_ino)) }

    /// `nil` : le cœur n'a pas (ou plus) ouvert la liste.
    func position() -> UInt64? {
        for descriptor in 0..<min(getdtablesize(), 1024) {
            var info = stat()
            guard fstat(descriptor, &info) == 0, Self.identity(info) == (device, number) else { continue }
            let offset = lseek(descriptor, 0, SEEK_CUR)
            if offset >= 0 { return UInt64(offset) }
        }
        return nil
    }
}
