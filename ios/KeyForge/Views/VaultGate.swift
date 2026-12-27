import SwiftUI

/// Montre `content` quand le coffre est ouvert. Sinon, de quoi l'ouvrir, le créer, le reprendre ou le
/// réparer : le même passage pour chaque écran qui a besoin du coffre.
///
/// Le verrouillage retire `content` et tout son état. Un bref passage en arrière-plan le garde, sous
/// l'écran de confidentialité.
struct VaultGate<Content: View>: View {
    /// Déverrouiller dès l'apparition de l'écran, sans attendre un appui.
    var opensAtOnce = false
    /// L'écran restaure déjà une sauvegarde : ne pas l'ouvrir une seconde fois par-dessus lui-même.
    var isRestoreScreen = false
    @ViewBuilder let content: Content
    @Environment(VaultStore.self) private var vault
    @State private var isRestoring = false

    private var isShown: Bool { vault.showsContent }

    var body: some View {
        Group {
            if isShown {
                content.transition(.opacity)
            } else {
                ClosedVaultView(choose: choose)
                    .transition(.opacity.combined(with: .scale(scale: 0.96)))
            }
        }
        .animation(.spring(response: 0.5, dampingFraction: 0.85), value: isShown)
        .task {
            // Au lancement, l'état n'est peut-être pas encore lu.
            if vault.status == nil { await vault.refresh() }
            // Une installation neuve, une mise à jour ou une panne se lisent avant d'agir.
            if opensAtOnce, vault.phase == .closed, vault.status?.state == .closed(nil) { await vault.unlock() }
        }
        .sheet(isPresented: $isRestoring) {
            BackupView(mode: .importing)
        }
    }

    private func choose(_ choice: StartupChoice) {
        Haptics.tap(.medium)
        Task {
            let isOpen = await vault.proceed(with: choice)
            if !isOpen { Haptics.warning() }
            if isOpen, choice == .restoreBackup, !isRestoreScreen { isRestoring = true }
        }
    }
}

/// Le coffre fermé : un écran par état, et les choix que le démarrage propose.
struct ClosedVaultView: View {
    let choose: (StartupChoice) -> Void
    @Environment(VaultStore.self) private var vault

    var body: some View {
        Group {
            switch vault.phase {
            case .working(.upgrading):
                WorkingView(
                    title: "Mise à jour du coffre",
                    message: "Chaque entrée est reprise, puis relue. Gardez KeyForge ouvert un instant."
                )
            default:
                if let status = vault.status {
                    VaultStatusView(status: status, choose: choose)
                        // Pendant l'authentification, puis l'ouverture : un instant.
                        .disabled(vault.phase != .closed)
                } else {
                    ProgressView().controlSize(.large)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Un coffre fermé, selon son état : à créer, à mettre à jour, verrouillé, ou qui ne s'ouvre pas.
struct VaultStatusView: View {
    let status: VaultStatus
    let choose: (StartupChoice) -> Void
    @Environment(AppSettings.self) private var settings

    var body: some View {
        let asks = settings.biometricLock || status.needsAuthentication
        switch status.state {
        case .fresh(let cloud):
            StartupScreen(
                symbol: "sparkles", title: "Votre coffre", paragraphs: Self.welcome(cloud),
                warning: "Le coffre vit sur cet appareil. Supprimer KeyForge le supprime aussi, sauf si vous avez fait une sauvegarde ou activé la synchronisation iCloud."
            ) {
                ChoiceButtons(choices: status.choices, choose: choose)
            }
        case .upgrade(let parts), .closed(.upgrade(let parts)):
            StartupScreen(
                symbol: "arrow.up.circle.fill", title: "Mettre le coffre à jour",
                paragraphs: [
                    "KeyForge range maintenant votre coffre dans une base mieux protégée. Il va reprendre \(parts.label), puis tout relire.",
                    "L'ancien coffre reste en place tant que le nouveau n'a pas été vérifié, puis rouvert à un autre lancement.",
                ]
            ) {
                UnlockButton(title: asks ? "Mettre à jour avec \(BiometricAuth.label)" : "Mettre à jour") { choose(.unlock) }
            }
        case .closed(let interruption):
            LockedVaultView(asks: asks, note: Self.note(interruption)) { choose(.unlock) }
        case .blocked(let trouble):
            StartupScreen(
                symbol: "exclamationmark.shield.fill", title: trouble.title,
                // Le message précis d'abord, quand il en dit plus que l'explication.
                paragraphs: [status.message, trouble.explanation].compactMap { $0 }.reduce(into: []) { lines, line in
                    if !lines.contains(line) { lines.append(line) }
                }
            ) {
                ChoiceButtons(choices: status.choices, choose: choose)
            }
        }
    }

    private static func welcome(_ cloud: CloudCopy) -> [String] {
        switch cloud {
        case .none:
            ["Mots de passe, codes de validation et notes, chiffrés sur cet appareil."]
        case .ready, .keyForge1:
            ["Votre compte iCloud a déjà un coffre KeyForge. Reprenez-le ici\u{A0}: il restera le même sur tous vos appareils."]
        case .keyPending:
            [
                "Votre compte iCloud a un coffre KeyForge, mais sa clé n'est pas encore arrivée sur cet appareil. Vérifiez que «\u{A0}Mots de passe et trousseau\u{A0}» est activé dans vos réglages iCloud.",
                "Vous pouvez commencer sans attendre\u{A0}: ce coffre rejoindra l'autre à l'arrivée de la clé.",
            ]
        }
    }

    private static func note(_ interruption: StartupState.Interruption?) -> String? {
        switch interruption {
        case .returning: "Le retour à un coffre mis de côté a été interrompu. L'ouverture le terminera."
        case .renewal: "Le renouvellement des clés a été interrompu. L'ouverture le terminera."
        case .autofillKey: "La clé du remplissage automatique manque. L'ouverture en créera une autre."
        case .upgrade, nil: nil
        }
    }
}

// MARK: - Éléments

/// Un écran d'accueil ou de panne : ce qui se passe, puis les choix.
struct StartupScreen<Actions: View>: View {
    let symbol: String
    let title: String
    let paragraphs: [String]
    var warning: String?
    @ViewBuilder let actions: Actions

    var body: some View {
        VStack(spacing: 22) {
            Image(systemName: symbol)
                .font(.system(size: 60, weight: .bold))
                .foregroundStyle(Theme.ember)
                .accessibilityHidden(true)
            VStack(spacing: 12) {
                Text(title)
                    .font(.title2.weight(.bold))
                    .foregroundStyle(Color.textPrimary)
                    .accessibilityAddTraits(.isHeader)
                ForEach(paragraphs, id: \.self) { paragraph in
                    Text(paragraph)
                        .font(.subheadline)
                        .foregroundStyle(Color.textSecondary)
                }
            }
            .multilineTextAlignment(.center)
            if let warning {
                Label(warning, systemImage: "exclamationmark.triangle.fill")
                    .font(.footnote)
                    .foregroundStyle(Color.textPrimary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .forgeCard(padding: 14)
            }
            actions
        }
        .padding(28)
        .forgeColumn()
        .scrollsWhenTooTall()
    }
}

/// Les choix du démarrage, dans l'ordre. Ceux qui laissent quelque chose derrière eux se confirment.
struct ChoiceButtons: View {
    let choices: [StartupChoice]
    let choose: (StartupChoice) -> Void
    @Environment(VaultStore.self) private var vault
    @State private var confirming: StartupChoice?
    @State private var diagnosis: String?
    @State private var showsAside = false

    var body: some View {
        VStack(spacing: 12) {
            ForEach(Array(choices.enumerated()), id: \.element) { index, choice in
                if index == 0 {
                    button(choice) { Text(choice.label) }.buttonStyle(EmberButtonStyle())
                } else {
                    button(choice) { Text(choice.label).wideLabel() }.buttonStyle(.bordered).tint(.ember)
                }
            }
        }
        .task(id: vault.status) {
            if choices.contains(.exportReport) { diagnosis = await vault.diagnosis() }
        }
        .sheet(isPresented: $showsAside) { AsideVaultsView.sheet() }
        .confirmationDialog(
            confirming?.label ?? "",
            isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }),
            titleVisibility: .visible, presenting: confirming
        ) { choice in
            Button("Continuer", role: .destructive) { choose(choice) }
        } message: { choice in
            switch choice {
            case .acceptOlder:
                Text("Ce que vous avez enregistré depuis cette copie n'y est pas.")
            case .continueWithout:
                Text("Ce qui ne se lit pas n'entrera pas dans le nouveau coffre. KeyForge le laisse en place, sans l'effacer.")
            default:
                Text("Le coffre qui ne s'ouvre pas est mis de côté sur cet appareil, sans être effacé.")
            }
        }
    }

    @ViewBuilder
    private func button(_ choice: StartupChoice, @ViewBuilder label: () -> some View) -> some View {
        switch choice {
        case .exportReport:
            ShareLink(item: diagnosis ?? "", label: label)
                .disabled(diagnosis == nil)
                .accessibilityHint("Un texte sans titre, ni nom, ni secret")
        case .updateApp:
            if let store = URL(string: "itms-apps://apps.apple.com") {
                Link(destination: store, label: label)
            }
        default:
            Button(action: { select(choice) }, label: label)
        }
    }

    private func select(_ choice: StartupChoice) {
        // Dans une installation neuve, il n'y a rien à remplacer.
        if case .fresh = vault.status?.state { return choose(choice) }
        switch choice {
        case .showAside: showsAside = true
        case .acceptOlder, .continueWithout: confirming = choice
        default: if choice.replacesVault { confirming = choice } else { choose(choice) }
        }
    }
}

struct UnlockButton: View {
    let title: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            // Un `Label` alignerait à gauche un titre sur deux lignes.
            HStack(spacing: 10) {
                Image(systemName: BiometricAuth.symbol).accessibilityHidden(true)
                Text(title).multilineTextAlignment(.center)
            }
        }
        .buttonStyle(EmberButtonStyle())
    }
}

/// Referme le coffre, dans la barre d'un écran.
struct LockButton: View {
    @Environment(VaultStore.self) private var vault

    var body: some View {
        Button {
            Haptics.tap()
            vault.lock()
        } label: {
            Image(systemName: "lock.fill")
        }
        .accessibilityLabel("Verrouiller le coffre")
    }
}

struct LockedVaultView: View {
    /// Vrai si l'ouverture demande de s'authentifier.
    let asks: Bool
    var note: String?
    let unlock: () -> Void
    @State private var wiggle = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        VStack(spacing: 26) {
            Spacer()
            ZStack {
                Circle()
                    .fill(Color.ember.opacity(0.12))
                    .frame(width: 190, height: 190)
                    .phaseAnimator(reduceMotion ? [1.0] : [1.0, 1.12]) { view, scale in
                        view.scaleEffect(scale)
                    } animation: { _ in .easeInOut(duration: 1.8) }
                Circle()
                    .strokeBorder(Theme.ember, style: StrokeStyle(lineWidth: 2, dash: [6, 10]))
                    .frame(width: 150, height: 150)
                    .phaseAnimator(reduceMotion ? [0.0] : [0.0, 360.0]) { view, angle in
                        view.rotationEffect(.degrees(angle))
                    } animation: { phase in
                        phase == 0 ? nil : .linear(duration: 12)
                    }
                Image(systemName: "lock.shield.fill")
                    .font(.system(size: 64, weight: .bold))
                    .foregroundStyle(Theme.ember)
                    .symbolEffect(.bounce, value: wiggle)
            }
            .accessibilityHidden(true)
            VStack(spacing: 8) {
                Text("Coffre verrouillé")
                    .font(.title2.weight(.bold))
                Text("Vos clés sont chiffrées sur cet appareil\u{A0}: sans vous, ce n'est que du charabia.")
                    .font(.subheadline)
                    .foregroundStyle(Color.textSecondary)
                if let note {
                    Text(note)
                        .font(.footnote)
                        .foregroundStyle(Color.gold)
                }
            }
            .multilineTextAlignment(.center)
            .padding(.horizontal, 32)
            UnlockButton(title: asks ? "Déverrouiller avec \(BiometricAuth.label)" : "Ouvrir le coffre") {
                wiggle += 1
                unlock()
            }
            .forgeColumn()
            .padding(.horizontal, 32)
            Spacer()
        }
        .scrollsWhenTooTall()
    }
}

/// Un travail dont le cœur ne dit pas l'avancement : l'anneau tourne jusqu'à la fin.
struct WorkingView: View {
    let title: String
    let message: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var spins = false

    var body: some View {
        VStack(spacing: 18) {
            ZStack {
                Circle()
                    .stroke(Color.track, lineWidth: 10)
                Circle()
                    .trim(from: 0, to: 0.3)
                    .stroke(
                        AngularGradient(colors: [.gold, .ember, .forgePink, .violet, .gold], center: .center),
                        style: StrokeStyle(lineWidth: 10, lineCap: .round)
                    )
                    .rotationEffect(.degrees(spins ? 360 : 0))
                Image(systemName: "lock.fill")
                    .font(.system(size: 34, weight: .bold))
                    .foregroundStyle(Color.textPrimary)
                    .symbolEffect(.pulse, isActive: !reduceMotion)
            }
            .frame(width: 120, height: 120)
            .padding(12)
            Text(title)
                .font(.headline)
            if let message {
                Text(message)
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
            }
            // L'anneau immobile ne dirait pas que le travail avance.
            if reduceMotion { ProgressView() }
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
        .padding(24)
        .forgeColumn()
        .onAppear {
            guard !reduceMotion else { return }
            withAnimation(.linear(duration: 1.4).repeatForever(autoreverses: false)) { spins = true }
        }
        .accessibilityElement(children: .combine)
    }
}
