import Foundation
import Observation

/// Une opération du cœur qui peut durer, pour l'écran qui l'attend : son étape, la part faite, et de quoi
/// l'arrêter. Elle sert pour une sauvegarde, une vérification, une ouverture, un aperçu, une restauration, la
/// relecture des documents, l'ajout, le remplacement ou la copie de l'un d'eux, et une recherche de fuites.
///
/// Arrêtée, elle échoue avec `cancelled` et ne laisse rien ; seule une restauration déjà écrite reste, et
/// c'est alors sa relecture qui manque.
@MainActor
@Observable
final class LongOperation {
    struct Progress: Equatable, Sendable {
        var step = OperationStep.waiting
        /// `nil` : cette étape ne dit pas où elle en est.
        var percent: Int?

        init() {}

        init(_ progress: OperationProgress) {
            step = progress.step
            percent = progress.total == 0 || !step.isMeasured ? nil : Int((progress.fraction * 100).rounded(.down))
        }
    }

    private(set) var progress = Progress()
    private(set) var isRunning = false
    /// Vrai passé un instant : un petit fichier se range sans faire clignoter l'écran.
    private(set) var isLasting = false
    /// L'utilisateur a demandé l'arrêt de l'opération en cours, ou de la dernière.
    private(set) var isStopped = false
    /// Un suivi par appel au cœur, dans l'ordre : il ne ressert pas.
    @ObservationIgnored private var trackers: [OperationTracker] = []

    /// Fait `work`, qui donne chaque suivi reçu à un appel du cœur, dans l'ordre. `calls` : combien.
    func run<T>(calls: Int = 1, _ work: @MainActor ([OperationTracker]) async throws -> T) async throws -> T {
        guard !isRunning else { throw VaultStoreError.busy }
        trackers = (0..<calls).map { _ in OperationTracker() }
        (progress, isRunning, isStopped) = (Progress(), true, false)
        let watch = Task { [weak self] in
            var looks = 0
            while !Task.isCancelled {
                self?.look()
                looks += 1
                if looks == 3 { self?.isLasting = true }
                try? await Task.sleep(for: .milliseconds(200))
            }
        }
        defer {
            watch.cancel()
            (trackers, isRunning, isLasting) = ([], false, false)
        }
        return try await work(trackers)
    }

    /// Demande l'arrêt, et revient aussitôt. Le calcul d'une phrase et l'écriture dans le coffre vont à leur
    /// terme. Sans effet s'il n'y a rien en cours.
    func stop() {
        guard isRunning else { return }
        isStopped = true
        trackers.forEach { $0.cancel() }
    }

    private func look() {
        // Le dernier appel commencé.
        guard let current = trackers.last(where: { $0.progress().step != .waiting }) ?? trackers.first else { return }
        let found = Progress(current.progress())
        // Une valeur inchangée ne redessine rien.
        if found != progress { progress = found }
    }
}

/// Ce que traite une opération longue : la même étape n'a pas le même nom pour chacun.
enum OperationSubject: Sendable {
    case backup
    case document
    case leaks
}

extension OperationStep {
    func label(for subject: OperationSubject) -> String {
        switch (subject, self) {
        case (.document, .checking), (.document, .reading): "Lecture du fichier"
        case (.document, .installing): "Chiffrement dans le coffre"
        case (.document, .writing): "Écriture de la copie"
        case (.document, .verifying): "Relecture"
        case (.leaks, .waiting): "Ouverture de la liste"
        case (.leaks, .reading): "Lecture de la liste"
        default: label
        }
    }

    fileprivate var isMeasured: Bool {
        switch self {
        case .waiting, .finished: false
        case .checking, .writing, .reading, .installing, .verifying: true
        }
    }

    /// Ce que KeyForge fait, sous le titre de l'opération.
    var label: String {
        switch self {
        case .waiting: "Préparation"
        case .checking: "Lecture des fichiers joints"
        case .writing: "Écriture du fichier"
        case .reading: "Lecture et contrôle de la sauvegarde"
        case .installing: "Rangement des fichiers joints"
        case .verifying: "Relecture de ce qui est restauré"
        case .finished: "Dernières écritures"
        }
    }
}

/// Pourquoi une opération longue n'a pas eu lieu, quand ce n'est pas une panne.
enum OperationHalt: Equatable, Sendable {
    /// L'utilisateur l'a arrêtée.
    case stopped
    /// Le coffre s'est fermé : verrouillé, ou l'app quittée.
    case closed

    init?(_ error: any Error) {
        switch (error as? KeyForgeError)?.code {
        case .cancelled: self = .stopped
        case .locked: self = .closed
        default: return nil
        }
    }

    /// `subject` : « La sauvegarde ». `outcome` : ce qui est vrai dans les deux cas.
    func message(_ subject: String, _ outcome: String) -> String {
        switch self {
        case .stopped: "\(subject) a été arrêtée. \(outcome)"
        case .closed: "\(subject) s'est arrêtée quand le coffre s'est fermé. \(outcome)"
        }
    }
}

extension RestoreReport {
    /// Ce qu'on peut dire de la relecture. `isInterrupted` : elle a été arrêtée, par l'utilisateur ou par la
    /// fermeture du coffre. La restauration, elle, est faite.
    func conclusion(isInterrupted: Bool) -> (text: String, isSure: Bool) {
        if verified { return ("Tout a été relu et correspond à la sauvegarde.", true) }
        if isInterrupted {
            return (
                "La restauration est faite, entière. Sa relecture a été arrêtée avant la fin\u{A0}: rien ne dit encore que tout se relit. Gardez la sauvegarde, et vérifiez le coffre dans Réglages, «\u{A0}Protections\u{A0}».",
                false
            )
        }
        return ("La relecture n'a pas tout retrouvé. Gardez la sauvegarde, et restaurez-la de nouveau.", false)
    }
}
