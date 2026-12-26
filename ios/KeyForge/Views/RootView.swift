import SwiftUI

/// L'écran de démarrage à chaque lancement, puis la présentation la première fois, ou l'app. Rien ne se
/// voit dès que l'app n'est plus au premier plan.
struct RootView: View {
    @Environment(AppSettings.self) private var settings
    @Environment(VaultStore.self) private var vault
    @Environment(GeneratorModel.self) private var generator
    @Environment(ToastCenter.self) private var toasts
    @Environment(ReminderTap.self) private var reminderTap
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.isSceneCaptured) private var isSceneCaptured
    /// Où en est cette fenêtre.
    @State private var navigation = AppNavigation()
    @State private var incomingCode: IncomingOneTimeCode?
    /// Vrai le temps de l'écran de démarrage, à chaque lancement de l'app.
    @State private var isBooting = true

    /// Ce que KeyForge a amorcé au lancement, vérifié pour de bon.
    private var bootSteps: [BootStep] {
        let random = !generator.secret.value.isEmpty
        let words = passphraseWords().count
        return [
            BootStep(id: 0, symbol: "dice.fill", label: "Hasard Brocolis 🥦", status: random ? "prêt" : "en panne", ok: random),
            BootStep(id: 1, symbol: "text.quote", label: "Liste de mots", status: "\(words) mots", ok: words > 0),
        ] + vaultSteps
    }

    private var vaultSteps: [BootStep] {
        // Pas encore lu : les lignes sont là, leur état arrive.
        guard let status = vault.status else {
            return [
                BootStep(id: 2, symbol: "lock.shield.fill", label: "Coffre", status: "…"),
                BootStep(id: 3, symbol: "key.fill", label: "Clés du coffre", status: "…"),
            ]
        }
        let state: (text: String, ok: Bool) = switch status.state {
        case .fresh: ("à créer", true)
        case .upgrade, .closed(.upgrade): ("à mettre à jour", true)
        case .closed: ("scellé", true)
        case .blocked: ("à vérifier", false)
        }
        let key: (symbol: String, text: String) = switch status.protection {
        case .none: ("key.slash.fill", "à créer")
        case .keychain: ("key.fill", "trousseau")
        case .secureEnclave: ("cpu.fill", "Secure Enclave")
        }
        return [
            BootStep(id: 2, symbol: "lock.shield.fill", label: "Coffre", status: state.text, ok: state.ok),
            BootStep(id: 3, symbol: key.symbol, label: "Clés du coffre", status: key.text),
        ]
    }

    /// Des identifiants retrouvés, ou ce que leur reprise a donné, par-dessus l'app. Une feuille ouverte passe
    /// devant : elle se finit d'abord.
    private var showsCopy: Bool {
        !isBooting && settings.onboardingDone && (vault.copyReport != nil || vault.leftCopy != nil)
    }

    /// Au retour dans l'app aussi, le temps que le coffre se rouvre ou se verrouille.
    private var isCovered: Bool {
        vault.phase == .suspended || mustHideScreen(
            policy: settings.policy, appActive: scenePhase == .active, screenCaptured: isSceneCaptured
        )
    }

    var body: some View {
        ZStack {
            if isBooting {
                BootView(steps: bootSteps) {
                    navigation.start(vault.status?.state, fromReminder: reminderTap.take())
                    withAnimation(.easeOut(duration: 0.4)) { isBooting = false }
                }
                .transition(.opacity.combined(with: .scale(scale: 1.12)))
                .zIndex(30)
            } else if settings.onboardingDone {
                MainShell()
                    .accessibilityHidden(vault.upgradeReport != nil || showsCopy)
                    .transition(.opacity.combined(with: .scale(scale: 1.04)))
            } else {
                OnboardingView {
                    withAnimation(.spring(response: 0.7, dampingFraction: 0.85)) {
                        settings.onboardingDone = true
                    }
                }
                .transition(.opacity)
            }

            if let report = vault.upgradeReport, !isBooting {
                UpgradeReportView(report: report) {
                    withAnimation(.easeInOut(duration: 0.3)) { vault.dismissUpgradeReport() }
                }
                .transition(.opacity)
                .zIndex(5)
            } else if showsCopy, let report = vault.copyReport {
                CopyReportView(report: report) {
                    withAnimation(.easeInOut(duration: 0.3)) { vault.dismissCopyReport() }
                }
                .transition(.opacity)
                .zIndex(4)
            } else if showsCopy, let copy = vault.leftCopy {
                LeftCopyView(copy: copy) {
                    withAnimation(.easeInOut(duration: 0.3)) { vault.postponeCopy() }
                }
                .transition(.opacity)
                .zIndex(4)
            }
        }
        .showsToasts()
        .background {
            SceneGuard(isCovered: isCovered, appearance: settings.appearance) { vault.noteActivity() }
                .accessibilityHidden(true)
        }
        // Taper au clavier ne touche pas la fenêtre.
        .onReceive(NotificationCenter.default.publisher(for: UITextField.textDidChangeNotification)) { _ in
            vault.noteActivity()
        }
        .onReceive(NotificationCenter.default.publisher(for: UITextView.textDidChangeNotification)) { _ in
            vault.noteActivity()
        }
        // Un lien ou un QR code de configuration d'un code de validation, ouvert par iOS
        // (KeyForge choisi dans « Configurer les codes dans »).
        .onOpenURL { url in
            if let code = try? readOtp(text: SecretString(url.absoluteString)) {
                incomingCode = IncomingOneTimeCode(details: code)
            } else {
                toasts.show("Ce lien de code de validation est illisible", symbol: "exclamationmark.triangle.fill")
            }
        }
        .sheet(item: $incomingCode) { incoming in
            OneTimeCodeSetupView(details: incoming.details)
        }
        .environment(navigation)
        .task { await vault.refresh() }
        // Pendant l'écran de démarrage, le rappel touché attend sa fin.
        .onChange(of: reminderTap.isWaiting) {
            if !isBooting, reminderTap.take(), !UIApplication.shared.isPresenting { navigation.destination = .home }
        }
        // Le coffre a apporté d'autres options au générateur.
        .onChange(of: settings.optionsRevision) { generator.reloadOptions() }
    }
}
