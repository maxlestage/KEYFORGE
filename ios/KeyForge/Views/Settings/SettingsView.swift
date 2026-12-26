import SwiftUI

/// Les réglages : chaque sujet a sa page, et une page ouverte depuis l'accueil est la même.
struct SettingsView: View {
    /// Ouvre ce qui n'est pas une page de cette pile : onglets et feuilles.
    let open: (ControlRoute) -> Void

    var body: some View {
        ControlStack(open: open) { follow in
            SettingsForm(open: follow)
                .scrollContentBackground(.hidden)
                .background(ForgeBackground(intensity: 0.4))
                .navigationTitle("Réglages")
        }
    }
}

extension View {
    /// Une page des réglages.
    func settingsPage(_ title: String) -> some View {
        scrollContentBackground(.hidden)
            .background(ForgeBackground(intensity: 0.4))
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
    }
}

extension VaultStore {
    /// Aucun coffre encore : rien à sauvegarder ni à synchroniser, et nulle part où ranger un réglage.
    var isMissing: Bool {
        // Juste après sa création, l'état affiché est encore celui d'avant.
        if !isOpen, case .fresh = status?.state { return true }
        return false
    }
}

private struct SettingsForm: View {
    let open: (ControlRoute) -> Void
    @Environment(AppSettings.self) private var settings
    @Environment(VaultStore.self) private var vault
    @Environment(GeneratorModel.self) private var generator

    private static let modes = secretModes()

    var body: some View {
        Form {
            Section {
                link("Confidentialité", level, "hand.raised.fill", .privacy)
                link("Protections", "Clés, algorithmes, vérification du coffre", "cpu.fill", .crypto)
            } header: {
                Text("Sécurité et confidentialité").formNote()
            }
            .listRowBackground(Color.surface)
            Section {
                link("iCloud", sync.title, sync.symbol, .sync)
                link("Remplissage automatique", "Safari, vos apps et Mots de passe", "rectangle.and.pencil.and.ellipsis", .autofill)
            } header: {
                Text("Appareils et apps").formNote()
            }
            .listRowBackground(Color.surface)
            RemindersSection()
            preferences
            VaultSection(open: open)
            AboutSection(open: open)
        }
    }

    private var sync: SyncStatus { vault.status?.sync ?? SyncStatus() }

    private var level: String {
        guard let level = privacyLevel(policy: settings.policy),
              let name = privacyLevels().first(where: { $0.level == level })?.name
        else { return "En dessous du niveau Standard" }
        return "Niveau \(name)"
    }

    private func link(_ title: String, _ detail: String, _ symbol: String, _ route: ControlRoute) -> some View {
        ControlRow(title: title, detail: detail, symbol: symbol) { open(route) }
    }

    private var preferences: some View {
        @Bindable var settings = settings
        return Section {
            Picker(selection: $settings.appearance) {
                ForEach(AppAppearance.allCases) { Text($0.label).tag($0) }
            } label: {
                Label("Apparence", systemImage: "circle.lefthalf.filled")
            }
            Picker(selection: Binding(get: { self.settings.defaultMode }, set: { generator.setDefaultMode($0) })) {
                ForEach(Self.modes, id: \.mode) { Text($0.shortTitle).tag($0.mode) }
            } label: {
                Label("Mode du générateur à l'ouverture", systemImage: "wand.and.stars")
            }
            Toggle(isOn: $settings.haptics) {
                Label("Retours haptiques", systemImage: "hand.tap.fill")
            }
        } header: {
            Text("Préférences").formNote()
        } footer: {
            Text("«\u{A0}Système\u{A0}» suit le réglage clair ou sombre de l'appareil, et ne vaut que pour lui. Les deux autres choix suivent iCloud.").formNote()
        }
        .listRowBackground(Color.surface)
    }
}

/// Ce que KeyForge 1 a gardé, ce qui est mis de côté, et l'effacement.
private struct VaultSection: View {
    let open: (ControlRoute) -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var isConfirmingErase = false
    @State private var isResuming = false

    var body: some View {
        Section {
            if let left = vault.status?.leftBehind, !left.isEmpty {
                RemarkLine(
                    "KeyForge 1 a encore, sans l'avoir donné à ce coffre\u{A0}: \(left.label).",
                    symbol: "clock.arrow.circlepath", color: .gold
                )
                Button {
                    isResuming = true
                    Task {
                        defer { isResuming = false }
                        // Si le coffre reste fermé, la reprise le dit.
                        await vault.unlock()
                        do { try await vault.resumeKeyForge1() } catch { toasts.show(error) }
                    }
                } label: {
                    Label("Essayer de le reprendre", systemImage: "arrow.down.doc")
                }
                .disabled(isResuming)
            }
            if vault.status?.hasAside == true {
                ControlRow(
                    title: "Coffres mis de côté", detail: "Regarder dedans, y revenir, ou les effacer", symbol: "archivebox.fill"
                ) { open(.asideVaults) }
            }
            Button(role: .destructive) { isConfirmingErase = true } label: {
                Label("Effacer le coffre", systemImage: "trash.fill")
                    .foregroundStyle(Color.danger)
            }
            .confirmationDialog("Effacer tout le coffre\u{202F}?", isPresented: $isConfirmingErase, titleVisibility: .visible) {
                if !vault.isMissing {
                    Button("Sauvegarder d'abord") { open(.backUp) }
                }
                Button("Effacer de cet appareil", role: .destructive) {
                    erase("Coffre effacé") { try await vault.eraseEverything(includingCloud: false) }
                }
                if hasCloudCopy {
                    Button("Effacer aussi la copie d'iCloud", role: .destructive) {
                        erase("Coffre effacé, ici et dans iCloud") { try await vault.eraseEverything(includingCloud: true) }
                    }
                }
            } message: {
                Text((vault.status?.hasAside == true ? "Les coffres mis de côté partent aussi. " : "") + (hasCloudCopy
                    ? "Coffres, identités et fichiers de cet appareil seront supprimés définitivement. Vos autres appareils gardent les leurs. Laissée en place, la copie d'iCloud pourra remplir un nouveau coffre."
                    : "Coffres, identités et fichiers seront supprimés définitivement."))
            }
        } header: {
            Text("Coffre").formNote()
        } footer: {
            Text("Les clés de ce coffre ne quittent pas l'appareil, ni par iCloud, ni par une sauvegarde d'iOS. Supprimer KeyForge supprime le coffre\u{A0}: gardez une sauvegarde chiffrée.").formNote()
        }
        .listRowBackground(Color.surface)
    }

    private var hasCloudCopy: Bool {
        guard let sync = vault.status?.sync else { return false }
        return sync.mode != .off || sync.hasOldCopy
    }

    private func erase(_ done: String, _ body: @escaping @MainActor () async throws -> Void) {
        Task {
            guard await vault.authorize(.delete, reason: "Confirmez l'effacement") else { return }
            do {
                try await body()
                Haptics.warning()
                toasts.show(done, symbol: "trash.fill")
            } catch {
                toasts.show(error)
            }
        }
    }
}

// MARK: - À propos

private struct AboutSection: View {
    let open: (ControlRoute) -> Void
    @Environment(AppSettings.self) private var settings

    /// L'auteur de KeyForge, le même que sur le site.
    private static let author = "Maxime Nathan Lestage"

    private var version: String {
        let info = Bundle.main.infoDictionary
        let short = info?["CFBundleShortVersionString"] as? String ?? "2.0"
        let build = info?["CFBundleVersion"] as? String ?? "1"
        return "\(short) (\(build))"
    }

    var body: some View {
        Section {
            HStack(spacing: 16) {
                BreathingLogo(size: 56)
                VStack(alignment: .leading, spacing: 4) {
                    Text("KeyForge").font(.title3.weight(.bold))
                    Text("Forgez des clés incassables.")
                        .font(.subheadline)
                        .foregroundStyle(Color.textSecondary)
                }
            }
            .padding(.vertical, 6)
            LabeledContent {
                Text(version).formNote()
            } label: {
                Label("Version", systemImage: "number")
            }
            LabeledContent {
                Text(Self.author).formNote()
            } label: {
                Label("Créé par", systemImage: "person.fill")
            }
            Label("Aucun compte, aucun traceur, aucune publicité", systemImage: "eye.slash.fill")
            if let url = URL(string: "https://maxlestage.github.io/KEYFORGE/fr/") {
                Link(destination: url) { Label("Site web et aide", systemImage: "safari.fill") }
            }
            Button { settings.onboardingDone = false } label: {
                Label("Revoir la présentation", systemImage: "sparkles")
            }
            ControlRow(title: "Licences", detail: "Les logiciels libres employés par KeyForge", symbol: "doc.text.fill") {
                open(.licences)
            }
        } header: {
            Text("À propos").formNote()
        } footer: {
            Text("Rien ne quitte votre appareil sans votre accord.\n© 2026 \(Self.author). Tous droits réservés.").formNote()
        }
        .listRowBackground(Color.surface)
    }
}
