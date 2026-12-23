import SwiftUI

/// L'écran de l'extension, aux couleurs de la forge.
struct AutoFillRootView: View {
    @Bindable var model: AutoFillModel

    var body: some View {
        NavigationStack {
            content
                .background(Color.ink.ignoresSafeArea())
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Annuler") { model.onCancel?() }
                            .tint(.textPrimary)
                    }
                }
                .toolbarBackground(Color.ink, for: .navigationBar)
        }
        .tint(.ember)
    }

    @ViewBuilder
    private var content: some View {
        switch model.request {
        case .insertText:
            ForgeInsertView { model.onInsert?($0) }
                .navigationTitle("Forger un secret")
                .navigationBarTitleDisplayMode(.inline)
        case .configuration:
            ConfiguredView { model.onConfigured?() }
        case .list, .single, .codes, .singleCode, .save:
            switch model.phase {
            case .ready:
                if case .save(let draft) = model.request {
                    SaveView(model: model, draft: draft)
                        .navigationTitle("KeyForge")
                        .navigationBarTitleDisplayMode(.inline)
                } else {
                    CredentialListView(model: model)
                        .navigationTitle(model.siteName ?? (model.wantsCode ? "Codes de validation" : "KeyForge"))
                        .navigationBarTitleDisplayMode(.inline)
                }
            case .failed(let message):
                MessageView(symbol: "exclamationmark.triangle.fill", title: "Coffre indisponible", message: message)
            case .locked, .unlocking:
                LockedView(isUnlocking: model.phase == .unlocking) {
                    Task { await model.unlock() }
                }
            }
        }
    }
}

// MARK: Verrouillé

private struct LockedView: View {
    let isUnlocking: Bool
    let unlock: () -> Void

    var body: some View {
        VStack(spacing: 22) {
            Spacer()
            Image(systemName: BiometricAuth.symbol)
                .font(.system(size: 54, weight: .semibold))
                .foregroundStyle(Theme.ember)
                .symbolEffect(.pulse, isActive: isUnlocking)
            Text("Coffre KeyForge verrouillé")
                .font(.title3.bold())
            Text("Déverrouillez-le pour remplir ce champ.")
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
                .multilineTextAlignment(.center)
            Button(action: unlock) {
                Label("Déverrouiller avec \(BiometricAuth.label)", systemImage: BiometricAuth.symbol)
                    .font(.headline)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 14)
                    .background(Theme.ember, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                    .foregroundStyle(Color.onAccent)
            }
            .disabled(isUnlocking)
            .padding(.horizontal, 32)
            Spacer()
        }
        .padding()
        .forgeColumn()
        .scrollsWhenTooTall()
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

// MARK: Liste

private struct CredentialListView: View {
    @Bindable var model: AutoFillModel
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let sections = model.sections
        List {
            if !sections.suggested.isEmpty {
                Section {
                    ForEach(sections.suggested) { row($0) }
                } header: {
                    Text("Pour ce site").formNote()
                }
            }
            if !sections.others.isEmpty {
                Section {
                    ForEach(sections.others) { row($0) }
                } header: {
                    Text(sections.suggested.isEmpty
                        ? (model.wantsCode ? "Vos codes de validation" : "Votre coffre")
                        : (model.wantsCode ? "Autres codes" : "Autres identifiants"))
                        .formNote()
                }
            }
        }
        .scrollContentBackground(.hidden)
        .searchable(text: $model.search, prompt: "Rechercher dans le coffre")
        .overlay {
            if sections.suggested.isEmpty && sections.others.isEmpty {
                if model.wantsCode && model.search.isEmpty {
                    MessageView(
                        symbol: "clock.badge.checkmark",
                        title: "Aucun code de validation",
                        message: "Ajoutez un code de validation à une entrée dans l'app KeyForge : il apparaîtra ici."
                    )
                } else {
                    MessageView(
                        symbol: model.items.isEmpty ? "tray" : "magnifyingglass",
                        title: model.items.isEmpty ? "Coffre vide" : "Aucun résultat",
                        message: model.items.isEmpty
                            ? "Enregistrez vos identifiants dans l'app KeyForge : ils apparaîtront ici."
                            : "Aucune entrée ne correspond à « \(model.search) »."
                    )
                }
            }
        }
    }

    private func row(_ item: VaultItem) -> some View {
        Button {
            model.choose(item)
        } label: {
            HStack(spacing: 14) {
                Text(item.initial)
                    .font(.headline)
                    .foregroundStyle(Color.onAccent)
                    .frame(width: 40, height: 40)
                    .background(Theme.ember, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 6) {
                        Text(item.title.isEmpty ? item.displayHost : item.title)
                            .font(.body.weight(.semibold))
                            .foregroundStyle(Color.textPrimary)
                        if item.isFavorite {
                            Image(systemName: "star.fill")
                                .font(.caption2)
                                .foregroundStyle(Color.gold)
                        }
                    }
                    Text(item.username.isEmpty ? item.displayHost : item.username)
                        .font(.subheadline)
                        .foregroundStyle(Color.textSecondary)
                }
                .lineLimit(typeSize.isAccessibilitySize ? 3 : 1)
                Spacer()
                if model.wantsCode, let generator = item.oneTimeCode {
                    // Le code du moment, rafraîchi chaque seconde.
                    TimelineView(.periodic(from: .now, by: 1)) { timeline in
                        Text(generator.displayCode(at: timeline.date))
                            .font(.system(.body, design: .monospaced).weight(.semibold))
                            .foregroundStyle(Color.gold)
                            .contentTransition(.numericText())
                    }
                } else {
                    Image(systemName: "key.fill")
                        .foregroundStyle(Color.ember)
                }
            }
            .contentShape(Rectangle())
        }
        .listRowBackground(Color.surface)
        .accessibilityLabel("\(item.title), \(item.username)")
        .accessibilityHint(model.wantsCode ? "Remplit le code de validation" : "Remplit cet identifiant et son mot de passe")
    }
}

// MARK: Enregistrer

/// La confirmation d'un enregistrement demandé par iOS : ce qui sera ajouté ou remplacé.
private struct SaveView: View {
    let model: AutoFillModel
    let draft: SaveDraft

    private var updated: VaultItem? {
        if case .update(let item) = model.savePlan { return item }
        return nil
    }

    var body: some View {
        VStack(spacing: 20) {
            Spacer()
            Image(systemName: updated == nil ? "tray.and.arrow.down.fill" : "arrow.triangle.2.circlepath")
                .font(.system(size: 50, weight: .semibold))
                .foregroundStyle(Theme.ember)
            Text(updated == nil ? "Enregistrer dans KeyForge ?" : "Mettre à jour dans KeyForge ?")
                .font(.title3.bold())
            VStack(alignment: .leading, spacing: 12) {
                line("Site", AutoFillMatch.host(of: draft.service), symbol: "globe")
                if !draft.user.isEmpty {
                    line("Identifiant", draft.user, symbol: "person.fill")
                }
                line("Mot de passe", String(repeating: "•", count: min(draft.password.count, 20)), symbol: "key.fill")
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .forgeCard()
            if let updated {
                Text("Le mot de passe de « \(updated.title) » sera remplacé par celui-ci.")
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
                    .multilineTextAlignment(.center)
            }
            Button {
                model.confirmSave()
            } label: {
                Label(updated == nil ? "Enregistrer" : "Mettre à jour", systemImage: "lock.shield.fill")
                    .font(.headline)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 14)
                    .background(Theme.ember, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                    .foregroundStyle(Color.onAccent)
            }
            Button {
                model.onCancel?()
            } label: {
                Text("Ne pas enregistrer")
                    .foregroundStyle(Color.textSecondary)
                    .tapTarget()
            }
            Spacer()
        }
        .padding(20)
        .forgeColumn()
        .scrollsWhenTooTall()
    }

    private func line(_ title: String, _ value: String, symbol: String) -> some View {
        HStack(spacing: 12) {
            Image(systemName: symbol).foregroundStyle(Color.ember).frame(width: 22)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.caption.weight(.semibold)).foregroundStyle(Color.textSecondary)
                Text(value).foregroundStyle(Color.textPrimary).lineLimit(1).truncationMode(.middle)
            }
        }
    }
}

// MARK: Forger et insérer

private struct ForgeInsertView: View {
    let insert: (String) -> Void
    @State private var mode: GeneratorMode = .password
    @State private var secret = ""
    @State private var bits = 0.0

    var body: some View {
        VStack(spacing: 20) {
            Picker("Type", selection: $mode) {
                ForEach(GeneratorMode.allCases) { Text($0.shortTitle).tag($0) }
            }
            .pickerStyle(.segmented)

            VStack(alignment: .leading, spacing: 12) {
                Text(secret)
                    .font(.system(.title3, design: .monospaced).weight(.semibold))
                    .foregroundStyle(Color.textPrimary)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentTransition(.numericText())
                let level = StrengthLevel(bits: bits)
                Label("\(level.title) · \(Int(bits.rounded())) bits", systemImage: level.symbol)
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(level.color)
            }
            .forgeCard()

            AdaptiveRow {
                Button {
                    forge()
                } label: {
                    Label("Reforger", systemImage: "arrow.triangle.2.circlepath")
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 14)
                        .background(Color.surfaceHigh, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                        .foregroundStyle(Color.textPrimary)
                }
                Button {
                    insert(secret)
                } label: {
                    Label("Insérer", systemImage: "text.insert")
                        .font(.headline)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 14)
                        .background(Theme.ember, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                        .foregroundStyle(Color.onAccent)
                }
            }

            Text("Pensez à enregistrer ce nouveau mot de passe dans votre coffre KeyForge.")
                .font(.footnote)
                .foregroundStyle(Color.textSecondary)
                .multilineTextAlignment(.center)
            Spacer()
        }
        .padding(20)
        .forgeColumn()
        .scrollsWhenTooTall()
        .onAppear(perform: forge)
        .onChange(of: mode) { forge() }
    }

    /// Le même moteur que l'app, avec ses réglages par défaut.
    private func forge() {
        switch mode {
        case .password:
            let options = PasswordOptions()
            secret = Generator.password(options)
            bits = Generator.passwordEntropy(options)
        case .passphrase:
            let options = PassphraseOptions()
            secret = Generator.passphrase(options, words: .bundled)
            bits = Generator.passphraseEntropy(options, words: .bundled)
        case .pin:
            let options = PinOptions()
            secret = Generator.pin(options)
            bits = Generator.pinEntropy(options)
        case .gibberish:
            let options = GibberishOptions()
            secret = Generator.gibberish(options)
            bits = Generator.gibberishEntropy(options)
        }
    }
}

// MARK: Configuration et messages

private struct ConfiguredView: View {
    let done: () -> Void

    var body: some View {
        VStack(spacing: 18) {
            Spacer()
            Image(systemName: "checkmark.shield.fill")
                .font(.system(size: 56, weight: .semibold))
                .foregroundStyle(Theme.ember)
            Text("KeyForge remplit vos mots de passe")
                .font(.title3.bold())
                .multilineTextAlignment(.center)
            Text("Vos identifiants KeyForge sont proposés au-dessus du clavier, dans Safari et dans vos apps. Chaque mot de passe reste dans le coffre et n'en sort qu'après \(BiometricAuth.label).")
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
                .multilineTextAlignment(.center)
            Button(action: done) {
                Text("Terminé")
                    .font(.headline)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 14)
                    .background(Theme.ember, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                    .foregroundStyle(Color.onAccent)
            }
            .padding(.top, 8)
            Spacer()
        }
        .padding(28)
        .forgeColumn()
        .scrollsWhenTooTall()
    }
}

private struct MessageView: View {
    let symbol: String
    let title: String
    let message: String

    var body: some View {
        VStack(spacing: 12) {
            Image(systemName: symbol)
                .font(.system(size: 40))
                .foregroundStyle(Color.textSecondary)
            Text(title).font(.headline)
            Text(message)
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
                .multilineTextAlignment(.center)
        }
        .padding(32)
        .forgeColumn()
        .scrollsWhenTooTall()
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
