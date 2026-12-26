import SwiftUI

/// La confidentialité : trois niveaux prêts, puis chaque réglage, avec ce qu'il fait et ses bornes.
/// Affaiblir un réglage demande toujours de s'authentifier.
struct PrivacyView: View {
    let open: (ControlRoute) -> Void
    @Environment(AppSettings.self) private var settings
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var isChanging = false
    /// Un niveau qui relâcherait des réglages choisis plus stricts : à confirmer.
    @State private var asking: PrivacyLevelInfo?

    private let levels = privacyLevels()
    private let infos = privacySettings()

    var body: some View {
        let policy = settings.policy
        Form {
            if !vault.isOpen {
                Section {
                    RemarkLine(
                        vault.isMissing
                            ? "Créez d'abord votre coffre, dans Accueil\u{A0}: ces réglages y seront rangés."
                            : "Le coffre est fermé. Ces réglages y sont rangés\u{A0}: en changer un demandera de l'ouvrir.",
                        symbol: "lock.fill", color: .gold
                    )
                }
                .listRowBackground(Color.surface)
            }
            levelSection(policy).disabled(vault.isMissing)
            lockSection
            keyboardSection
            ForEach(PrivacySetting.Family.allCases) { family in
                Section {
                    ForEach(infos.filter { $0.setting.family == family }) { row($0, policy) }
                } header: {
                    Text(family.label).formNote()
                } footer: {
                    // Une note toujours là : montrée selon les réglages, elle déplacerait ceux du dessous sous le doigt.
                    if family == .screen {
                        Text("Même sans «\u{A0}Secrets masqués\u{A0}», les secrets restent masqués tant que «\u{A0}S'authentifier pour révéler\u{A0}» est activé.").formNote()
                    }
                    if family == .authentication {
                        Text("Affaiblir un réglage demande toujours de s'authentifier. Le durcir ne le demande que si «\u{A0}S'authentifier pour changer ces réglages\u{A0}» est activé.").formNote()
                    }
                }
                .listRowBackground(Color.surface)
                .disabled(vault.isMissing)
            }
            AccessSection(open: open)
        }
        .disabled(isChanging)
        .scrollContentBackground(.hidden)
        .background(ForgeBackground(intensity: 0.4))
        .navigationTitle("Confidentialité")
        .navigationBarTitleDisplayMode(.inline)
        .confirmationDialog(
            asking.map { "Passer au niveau \($0.name)\u{202F}?" } ?? "",
            isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }),
            titleVisibility: .visible, presenting: asking
        ) { level in
            if policy.hardened(to: level.policy) != policy {
                Button("Garder mes réglages plus stricts") { apply { $0 = $0.hardened(to: level.policy) } }
            }
            Button("Appliquer exactement ce niveau", role: .destructive) { apply { $0 = level.policy } }
        } message: { level in
            Text("Ce niveau relâcherait\u{A0}: \(relaxed(policy, level).joined(separator: "\u{202F}; ")).")
        }
    }

    // MARK: Niveaux

    private func levelSection(_ policy: PrivacyPolicy) -> some View {
        let current = privacyLevel(policy: policy)
        return Section {
            ForEach(levels) { level in
                let isCurrent = level.level == current
                Button { choose(level, policy) } label: {
                    LevelRow(level: level, isCurrent: isCurrent, note: note(level, policy, isCurrent: isCurrent))
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(isCurrent ? .isSelected : [])
            }
        } header: {
            Text("Niveau").formNote()
        } footer: {
            Text(current == nil
                ? "Un de vos réglages est en dessous du niveau Standard."
                : "Le niveau affiché est celui dont chaque réglage est atteint ou dépassé. Un seul réglage affaibli le fait descendre.").formNote()
        }
        .listRowBackground(Color.surface)
    }

    /// Ce qui sépare la politique du niveau.
    private func note(_ level: PrivacyLevelInfo, _ policy: PrivacyPolicy, isCurrent: Bool) -> String? {
        if isCurrent { return level.policy == policy ? "En vigueur" : "En vigueur, avec des réglages plus stricts" }
        let missing = privacyMissing(policy: policy, level: level.level).count
        return missing > 0 ? "\(counted(missing, "réglage", "réglages")) à durcir" : nil
    }

    private func relaxed(_ policy: PrivacyPolicy, _ level: PrivacyLevelInfo) -> [String] {
        let settings = level.policy.weaker(than: policy)
        return infos.filter { settings.contains($0.setting) }.map { level.policy.difference(from: policy, $0) }
    }

    private func choose(_ level: PrivacyLevelInfo, _ policy: PrivacyPolicy) {
        Haptics.selection()
        guard level.policy != policy else { return }
        if level.policy.weaker(than: policy).isEmpty { apply { $0 = level.policy } } else { asking = level }
    }

    // MARK: Verrouillage biométrique

    private var lockSection: some View {
        let isLockOn = settings.biometricLock
        return Section {
            Toggle(isOn: Binding(get: { isLockOn }, set: { setLock($0) })) {
                SettingLabel(
                    name: "Verrouillage biométrique", symbol: BiometricAuth.symbol,
                    explanation: "Ouvrir le coffre demande \(BiometricAuth.label), et ses clés sont gardées par la Secure Enclave."
                )
            }
            if !isLockOn {
                RemarkLine(
                    "Coupé\u{A0}: qui tient cet appareil déverrouillé ouvre le coffre, quel que soit le niveau choisi.",
                    symbol: "exclamationmark.triangle.fill", color: .warning
                )
            } else if let problem = vault.protectionProblem {
                RemarkLine(problem, symbol: "exclamationmark.triangle.fill", color: .warning)
            }
        } header: {
            Text("Ouverture").formNote()
        }
        .listRowBackground(Color.surface)
    }

    private func setLock(_ isOn: Bool) { change { await vault.setBiometricLock(isOn) } }

    private func change(_ body: @escaping @MainActor () async -> Bool) {
        isChanging = true
        Task {
            defer { isChanging = false }
            // Refusé, le réglage n'a pas bougé.
            if await body() { Haptics.success() }
        }
    }

    // MARK: Claviers

    private var keyboardSection: some View {
        Section {
            Toggle(isOn: Binding(
                get: { settings.refusesKeyboards }, set: { isOn in change { await vault.setKeyboardRefusal(isOn) } }
            )) {
                SettingLabel(
                    name: "Claviers tiers refusés", symbol: "keyboard",
                    explanation: "Dans KeyForge, seul le clavier d'iOS s'affiche. Un clavier ajouté, avec l'accès complet, peut lire et envoyer ce que vous tapez."
                )
            }
        } header: {
            Text("Saisie").formNote()
        } footer: {
            Text("Coupez-le si vous dépendez d'un clavier ajouté, pour votre langue ou l'accessibilité. Le changement vaut au plus tard au prochain lancement de KeyForge, sur cet appareil. L'écran du remplissage automatique, lui, suit toujours iOS.").formNote()
        }
        .listRowBackground(Color.surface)
    }

    // MARK: Réglages

    @ViewBuilder
    private func row(_ info: PrivacySettingInfo, _ policy: PrivacyPolicy) -> some View {
        switch info.setting.value {
        case .flag(let path):
            Toggle(isOn: Binding(get: { policy[keyPath: path] }, set: { set($0, path) })) {
                SettingLabel(name: info.name, symbol: info.setting.symbol, explanation: info.explanation)
            }
        case .seconds(let path):
            let current = policy[keyPath: path]
            Picker(selection: Binding(get: { current }, set: { set($0, path) })) {
                ForEach(info.choices(current: current), id: \.self) { Text(info.setting.label($0)).tag($0) }
            } label: {
                SettingLabel(
                    name: info.name, symbol: info.setting.symbol, explanation: info.explanation, bounds: info.boundsLabel
                )
            }
        }
    }

    private func set<Value: Equatable>(_ value: Value, _ path: WritableKeyPath<PrivacyPolicy, Value>) {
        guard settings.policy[keyPath: path] != value else { return }
        apply { $0[keyPath: path] = value }
    }

    /// La politique est rangée dans le coffre, et le magasin demande l'authentification qu'il faut.
    private func apply(_ change: @escaping (inout PrivacyPolicy) -> Void) {
        isChanging = true
        Task {
            defer { isChanging = false }
            if !vault.isOpen {
                guard await vault.unlock() else {
                    return toasts.show("Ouvrez d'abord le coffre", symbol: "lock.fill")
                }
            }
            do {
                try await vault.changePolicy(change)
                Haptics.success()
            } catch {
                toasts.show(error)
            }
        }
    }
}

private struct LevelRow: View {
    let level: PrivacyLevelInfo
    let isCurrent: Bool
    let note: String?

    var body: some View {
        LeadingRow(alignment: .top) {
            Image(systemName: level.level.symbol)
                .font(.title2)
                .foregroundStyle(Theme.ember)
                .frame(minWidth: 32)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(level.name).font(.headline).foregroundStyle(Color.textPrimary)
                Text(level.explanation).font(.footnote).foregroundStyle(Color.textSecondary)
                if let note {
                    Text(note).font(.caption.weight(.semibold)).foregroundStyle(isCurrent ? Color.success : Color.gold)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            AnimatedCheck(checked: isCurrent).accessibilityHidden(true)
        }
        .padding(.vertical, 6)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}

private struct SettingLabel: View {
    let name: String
    let symbol: String
    let explanation: String
    var bounds: String?

    var body: some View {
        Label {
            VStack(alignment: .leading, spacing: 3) {
                Text(name).foregroundStyle(Color.textPrimary)
                Text(explanation).font(.caption).foregroundStyle(Color.textSecondary)
                if let bounds { Text(bounds).font(.caption.weight(.semibold)).foregroundStyle(Color.textSecondary) }
            }
        } icon: {
            Image(systemName: symbol).foregroundStyle(Color.ember)
        }
    }
}
