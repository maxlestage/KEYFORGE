import Foundation
import Observation

// La comparaison des mots de passe à une liste d'empreintes que l'utilisateur a téléchargée. Rien n'est
// envoyé. Le cœur tient sa file tout du long : l'avancement se lit à côté, et fermer le coffre l'arrête.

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
        /// En cours : `operation` dit où elle en est.
        case running
        case done(LeakOutcome)
        case cancelled
        /// Arrêtée par une erreur, ou par la fermeture du coffre.
        case stopped(String)
    }

    private(set) var phase = Phase.idle
    let operation = LongOperation()
    /// La liste arrive sur l'appareil, si elle est dans iCloud Drive.
    @ObservationIgnored private var arrival: Task<Void, any Error>?

    var isRunning: Bool { phase == .running }

    /// Compare. `prepare` rend la liste lisible (la télécharge d'iCloud Drive) ; sa tâche est annulée si
    /// l'utilisateur arrête.
    func start(
        _ list: URL, in vault: VaultStore, prepare: @escaping @Sendable (URL) async throws -> Void = { _ in }
    ) async {
        guard !isRunning, !operation.isRunning else { return }
        phase = .running
        do {
            let outcome = try await operation.run { trackers in
                let arrival = Task.detached(priority: .userInitiated) { try await prepare(list) }
                self.arrival = arrival
                defer { self.arrival = nil }
                try await arrival.value
                return try await vault.keepingOpen {
                    try await vault.read { session in
                        let report = try session.checkLeaks(list: list, tracker: trackers[0])
                        return LeakOutcome(report: report, names: try session.names(of: Set(report.exposed.map(\.item))))
                    }
                }
            }
            phase = .done(outcome)
        } catch {
            phase = if operation.isStopped {
                .cancelled
            } else if OperationHalt(error) != nil {
                .stopped("Le coffre s'est fermé pendant la comparaison. Elle est à reprendre du début.")
            } else {
                .stopped(error.localizedDescription)
            }
        }
    }

    /// Arrête la comparaison à la demande de l'utilisateur, qu'elle ait commencé ou non.
    func cancel() {
        operation.stop()
        arrival?.cancel()
    }
}
