import Foundation
import Observation

/// L'entretien du coffre : le relire en entier, rendre la place perdue, renouveler ses clés. Un travail à
/// la fois.
@MainActor
@Observable
final class VaultCare {
    enum Work: Equatable {
        case reading, readingFiles, compacting, renewing, resealing, resuming

        var title: String {
            switch self {
            case .reading: "Relecture du coffre"
            case .readingFiles: "Relecture des fichiers joints"
            case .compacting: "Compactage"
            case .renewing: "Renouvellement des clés"
            case .resealing: "Chiffrement sous les nouvelles clés"
            case .resuming: "Fin du renouvellement"
            }
        }

        var message: String {
            switch self {
            case .reading: "Chaque enregistrement est relu depuis le disque et authentifié."
            case .readingFiles: "Chaque fichier est relu en entier. C'est plus long s'ils sont gros."
            case .compacting: "La place des éléments effacés revient à l'appareil."
            case .renewing: "Les nouvelles clés sont rangées, relues, puis adoptées. Gardez KeyForge ouvert."
            case .resealing: "Chaque enregistrement est chiffré de nouveau, en une seule fois."
            case .resuming: "KeyForge retrouve quelles clés ouvrent le coffre, et finit ce qui était commencé."
            }
        }
    }

    struct Check: Equatable, Sendable {
        var report: IntegrityReport
        /// Les fichiers joints perdus ou altérés.
        var damaged: [DamagedEntry]

        var isSound: Bool { damaged.isEmpty }
    }

    enum Outcome: Equatable {
        case checked(Check)
        case compacted(Bool)
        case renewed(resealed: Bool)
        case resumed
        case failed(Work, message: String, isDamaged: Bool)
    }

    private(set) var work: Work?
    private(set) var outcome: Outcome?
    private(set) var dates: KeyDates?

    func loadDates(_ vault: VaultStore) async {
        guard vault.isOpen, work == nil else { return }
        if let dates = try? await vault.read({ try $0.keyDates() }) { self.dates = dates }
    }

    /// Relit toute la base, puis chaque fichier joint.
    func check(_ vault: VaultStore) async {
        await perform(.reading, vault) {
            let report = try await vault.read { try $0.verify() }
            self.work = .readingFiles
            return .checked(Check(report: report, damaged: try await vault.read { try $0.damagedEntries() }))
        }
    }

    func compact(_ vault: VaultStore) async {
        await perform(.compacting, vault) { .compacted(try await vault.change(.none) { try $0.compact() }) }
    }

    /// Remplace les clés maîtresses. `resealing` : aussi celles des données, donc chiffre tout de nouveau.
    func renew(_ vault: VaultStore, resealing: Bool) async {
        await perform(.renewing, vault) {
            try await vault.renewKeys()
            if resealing {
                self.work = .resealing
                try await vault.change(.none) { try $0.rotateDataKeys() }
            }
            // Les anciens scellés, et les clés sous leurs anciennes enveloppes, ne servent plus. Une place non
            // rendue n'est pas un échec.
            _ = try? await vault.change(.none) { try $0.compact() }
            return .renewed(resealed: resealing)
        }
        await loadDates(vault)
    }

    /// Termine un renouvellement interrompu : ouvrir le coffre suffit.
    func resume(_ vault: VaultStore) async {
        guard work == nil else { return }
        (work, outcome) = (.resuming, nil)
        let isOpen = await vault.unlock()
        work = nil
        // Un refus de s'authentifier n'est pas un échec ; une panne a son propre écran.
        if isOpen { outcome = .resumed }
        await loadDates(vault)
    }

    private func perform(_ work: Work, _ vault: VaultStore, _ body: @MainActor () async throws -> Outcome) async {
        guard self.work == nil else { return }
        (self.work, outcome) = (work, nil)
        defer { self.work = nil }
        do {
            outcome = try await vault.keepingOpen(body)
        } catch VaultStoreError.authenticationRefused {
            // Rien n'a commencé.
        } catch {
            let code = (error as? KeyForgeError)?.code
            outcome = .failed(
                self.work ?? work, message: error.localizedDescription, isDamaged: code == .corrupted || code == .missing
            )
        }
    }

    /// Coffre fermé : plus aucun titre à l'écran. Un échec reste expliqué, c'est lui qui a pu le fermer.
    func forgetContent() {
        dates = nil
        if case .checked = outcome { outcome = nil }
    }
}
