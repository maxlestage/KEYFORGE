import AuthenticationServices
import SwiftUI

/// Le remplissage automatique par KeyForge dans Safari et les apps, et le transfert du coffre vers l'app Mots
/// de passe d'Apple : une page des réglages, que l'accueil ouvre aussi.
struct AutoFillSettingsView: View {
    var body: some View {
        Form { AutoFillSection() }.settingsPage("Remplissage automatique")
    }
}

enum AutoFillProvider {
    /// Vrai si l'utilisateur a choisi KeyForge dans les réglages d'iOS.
    static func isEnabled() async -> Bool {
        await withCheckedContinuation { continuation in
            ASCredentialIdentityStore.shared.getState { state in
                continuation.resume(returning: state.isEnabled)
            }
        }
    }
}

private struct AutoFillSection: View {
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.scenePhase) private var scenePhase
    @State private var isEnabled = false
    @State private var isExporting = false

    var body: some View {
        Section {
            if isEnabled {
                Label("KeyForge remplit vos mots de passe", systemImage: "checkmark.shield.fill")
                    .foregroundStyle(Color.textPrimary)
            } else {
                Button {
                    Task {
                        do {
                            try await ASSettingsHelper.openCredentialProviderAppSettings()
                        } catch {
                            toasts.show("Ouvrez Réglages → Général → Remplissage automatique", symbol: "gearshape.fill")
                        }
                    }
                } label: {
                    Label("Activer le remplissage automatique", systemImage: "key.viewfinder")
                }
            }
            if isEnabled, let problem = vault.autofillProblem {
                RemarkLine(problem, symbol: "exclamationmark.triangle.fill", color: .warning)
            }
            if vault.unreadableDeposits > 0 {
                RemarkLine(
                    "\(vault.unreadableDeposits == 1 ? "Un identifiant enregistré depuis Safari ou une app ne se lit pas. KeyForge le garde" : "\(vault.unreadableDeposits) identifiants enregistrés depuis Safari ou une app ne se lisent pas. KeyForge les garde") et réessaiera.",
                    symbol: "tray.full.fill", color: .warning
                )
            }
            if PasswordsExport.isAvailable {
                Button {
                    Task { await exportToPasswords() }
                } label: {
                    Label("Transférer vers l'app Mots de passe", systemImage: "key.icloud.fill")
                }
                .disabled(isExporting)
            }
        } header: {
            Text("Safari, vos apps et Mots de passe").formNote()
        } footer: {
            Text(footer).formNote()
        }
        .listRowBackground(Color.surface)
        .task(id: scenePhase) {
            // Au retour des Réglages d'iOS, l'état est relu.
            let wasEnabled = isEnabled
            isEnabled = await AutoFillProvider.isEnabled()
            if isEnabled, !wasEnabled { await vault.republishAutofill() }
        }
    }

    private var footer: String {
        var text = "Avec le remplissage automatique, vos identifiants KeyForge sont proposés au-dessus du clavier dans Safari et vos apps, sans ouvrir KeyForge\u{202F}; chaque mot de passe n'est rempli qu'après \(BiometricAuth.label). Dans Réglages → Général → Remplissage automatique et mots de passe, activez KeyForge. Pour vous les proposer, iOS garde de son côté la liste des sites et des noms d'utilisateur, coffre verrouillé compris, jamais un mot de passe\u{202F}; elle se vide quand vous effacez le coffre."
        if PasswordsExport.isAvailable {
            text += " Le transfert copie vos identifiants dans l'app Mots de passe d'Apple, qui les synchronise par le trousseau iCloud (chiffré de bout en bout)\u{A0}: ils restent disponibles même sans KeyForge. Seuls le titre, l'identifiant, le mot de passe et le site sont transférés."
        }
        return text
    }

    private func exportToPasswords() async {
        isExporting = true
        defer { isExporting = false }
        if !vault.isOpen {
            guard await vault.unlock() else { return toasts.show("Transfert annulé", symbol: "xmark.circle.fill") }
        }
        guard await vault.authorize(.export, reason: "Transférez vos identifiants vers Mots de passe") else {
            return toasts.show("Transfert annulé", symbol: "xmark.circle.fill")
        }
        let entries: [ExportedLogin]
        do {
            entries = try await vault.read { try $0.loginsToExport() }
        } catch {
            return toasts.show(error)
        }
        guard !entries.isEmpty else { return toasts.show("Aucun mot de passe à transférer", symbol: "tray") }
        do {
            try await PasswordsExport.export(entries)
            Haptics.success()
            toasts.show(counted(entries.count, "identifiant transféré", "identifiants transférés"), symbol: "key.icloud.fill")
        } catch {
            // L'utilisateur a refermé la feuille d'iOS, ou le transfert a échoué.
            toasts.show("Transfert non effectué", symbol: "exclamationmark.triangle.fill")
        }
    }
}
