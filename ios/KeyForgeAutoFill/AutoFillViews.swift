import SwiftUI
#if KEYFORGE_TESTS
// Les tests compilent aussi ces écrans, pour les capturer : le reste leur vient de l'app.
@testable import KeyForge
#endif

/// L'écran de l'extension, aux couleurs de la forge.
struct AutoFillRootView: View {
    @Bindable var model: AutoFillModel
    @Environment(\.isSceneCaptured) private var isCaptured

    private var isCovered: Bool { model.isCovered(isCaptured: isCaptured) }

    var body: some View {
        screen
            .accessibilityHidden(isCovered)
            .overlay {
                if isCovered {
                    CoverView(isCaptured: isCaptured, cancel: { model.cancel() }) { model.hostBecame(.active) }
                }
            }
            // Une question passerait par-dessus : elle se repose ensuite.
            .onChange(of: isCovered) { _, isCovered in
                if isCovered { model.chosenElsewhere = nil }
            }
            .tint(.ember)
    }

    private var screen: some View {
        NavigationStack {
            content
                .background(Color.ink.ignoresSafeArea())
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Annuler") { model.cancel() }
                            .tint(.textPrimary)
                    }
                    if model.request == .insertFromVault, model.phase != .unlocking {
                        ToolbarItem(placement: .primaryAction) {
                            Button("Forger") { model.backToForge() }
                                .accessibilityHint("Ferme le coffre et revient au générateur")
                        }
                    }
                }
                .toolbarBackground(Color.ink, for: .navigationBar)
        }
    }

    @ViewBuilder
    private var content: some View {
        switch model.phase {
        case .failed(let title, let message):
            TroubleView(title: title, message: message, isConfiguring: model.request == .configuration) {
                if model.request == .configuration {
                    model.finishConfiguration()
                } else {
                    Task { await model.unlock() }
                }
            }
        case .locked, .unlocking:
            LockedView(request: model.request, place: model.place, isUnlocking: model.phase == .unlocking) {
                Task { await model.unlock() }
            }
        case .ready:
            ready
        case .answered:
            Color.clear
        }
    }

    @ViewBuilder
    private var ready: some View {
        switch model.request {
        case .insertText:
            ForgeInsertView(isAway: model.host == .background) { model.insert($0) } openVault: { model.start(.insertFromVault) }
                .navigationTitle("Forger un secret")
                .navigationBarTitleDisplayMode(.inline)
        case .configuration:
            ConfiguredView { model.finishConfiguration() }
        case .save(let draft, let place):
            SaveView(model: model, draft: draft, place: place)
                .navigationTitle("KeyForge")
                .navigationBarTitleDisplayMode(.inline)
        case .list, .single, .codes, .singleCode, .signIn, .create, .insertFromVault:
            CredentialListView(model: model)
                .navigationTitle(model.place.name ?? (model.wantsCode ? "Codes de validation" : "KeyForge"))
                .navigationBarTitleDisplayMode(.inline)
        }
    }
}

// MARK: Couvert

/// Ce qui cache tout l'écran, barre comprise. On peut toujours annuler.
private struct CoverView: View {
    let isCaptured: Bool
    let cancel: () -> Void
    /// L'app qui demande est devant, même si iOS ne l'a pas dit : on touche l'écran.
    let resume: () -> Void

    var body: some View {
        VStack(spacing: 12) {
            MessageView(
                symbol: "eye.slash.fill", title: "Écran caché",
                message: isCaptured
                    ? "Cet écran est enregistré, recopié ou diffusé\u{A0}: KeyForge cache ce qu'il contient. Arrêtez la capture pour continuer."
                    : "KeyForge le cache dès que l'app qui l'a ouvert n'est plus devant."
            )
            if !isCaptured {
                Button(action: resume) { ForgeLabel("Continuer") }
            }
            Button(action: cancel) {
                Text("Annuler").foregroundStyle(Color.textSecondary).frame(minHeight: 44).tapTarget()
            }
        }
        .padding(20)
        .forgeColumn()
        .background(Color.ink.ignoresSafeArea())
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
    }
}

// MARK: Verrouillé

private struct LockedView: View {
    let request: AutoFillModel.Request
    let place: AutofillPlace
    let isUnlocking: Bool
    let unlock: () -> Void

    var body: some View {
        VStack(spacing: 22) {
            Spacer()
            Image(systemName: isCreating ? "person.badge.key.fill" : BiometricAuth.symbol)
                .font(.system(size: 54, weight: .semibold))
                .foregroundStyle(Theme.ember)
                .symbolEffect(.pulse, isActive: isUnlocking)
                .accessibilityHidden(true)
            AddressText(title)
                .font(.title3.bold())
                .multilineTextAlignment(.center)
            AddressText(explanation)
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
                .multilineTextAlignment(.center)
            Button(action: unlock) {
                ForgeLabel("Continuer avec \(BiometricAuth.label)", symbol: BiometricAuth.symbol)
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

    private var isCreating: Bool {
        if case .create = request { true } else { false }
    }

    private var title: String {
        switch request {
        case .create: "Créer une passkey pour\(site)"
        case .signIn: "Se connecter à\(site)"
        default: "Coffre KeyForge verrouillé"
        }
    }

    /// Le nom du site a sa ligne : au milieu d'une phrase, il se couperait en deux là où elle finit.
    private var site: String { place.name.map { "\n" + $0 } ?? " ce site" }

    private var explanation: String {
        switch request {
        case .create(let creation):
            "Compte\u{A0}: \(creation.request.username)\nLa passkey est gardée dans votre coffre KeyForge et remplace le mot de passe sur ce site."
        case .signIn: "Confirmez pour utiliser votre passkey."
        case .save: "Déverrouillez-le pour enregistrer cet identifiant."
        case .configuration: "Déverrouillez-le pour proposer vos identifiants au-dessus du clavier."
        default: "Déverrouillez-le pour remplir ce champ."
        }
    }
}

/// Le libellé d'un bouton d'accent, sur toute la largeur.
private struct ForgeLabel: View {
    let title: String
    let symbol: String?

    init(_ title: String, symbol: String? = nil) {
        self.title = title
        self.symbol = symbol
    }

    var body: some View {
        Group {
            if let symbol { Label(title, systemImage: symbol) } else { Text(title) }
        }
        .font(.headline)
        .frame(maxWidth: .infinity)
        .padding(.vertical, 14)
        .background(Theme.ember, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .foregroundStyle(Color.onAccent)
    }
}

// MARK: Liste

private struct CredentialListView: View {
    @Bindable var model: AutoFillModel

    var body: some View {
        List {
            if let notice {
                Section {
                    Label(notice, systemImage: "info.circle.fill")
                        .font(.footnote)
                        .foregroundStyle(Color.textSecondary)
                        .listRowBackground(Color.surface)
                }
            }
            if !model.visiblePasskeys.isEmpty {
                Section {
                    ForEach(model.visiblePasskeys, id: \.credentialId) { passkey in
                        PasskeyRow(passkey: passkey) { Task { await model.choose(passkey) } }
                    }
                } header: {
                    Text("Passkeys").formNote()
                }
            }
            if !model.list.suggested.isEmpty {
                Section {
                    ForEach(model.list.suggested) { EntryRow(model: model, entry: $0, isSuggested: true) }
                } header: {
                    Text("Pour ce site").formNote()
                }
            }
            if !model.list.others.isEmpty {
                Section {
                    ForEach(model.list.others) { EntryRow(model: model, entry: $0, isSuggested: false) }
                } header: {
                    Text(othersTitle).formNote()
                } footer: {
                    Text(othersNote).formNote()
                }
            }
        }
        .scrollContentBackground(.hidden)
        .searchable(text: $model.search, prompt: "Rechercher dans le coffre")
        .task(id: model.search) { await model.refresh() }
        .overlay { if isEmpty { emptyMessage } }
        .alert(model.warningTitle, isPresented: isWarning, presenting: model.chosenElsewhere) { entry in
            if model.request == .insertFromVault {
                ForEach(model.texts(of: entry), id: \.self) { text in
                    Button(text.title) { Task { await model.insert(text, of: entry) } }
                }
            } else {
                Button("Remplir quand même", role: .destructive) { Task { await model.giveElsewhere(entry) } }
            }
            Button("Annuler", role: .cancel) {}
        } message: { entry in
            Text(model.warning(for: entry))
        }
    }

    private var isWarning: Binding<Bool> {
        Binding(get: { model.chosenElsewhere != nil }, set: { if !$0 { model.chosenElsewhere = nil } })
    }

    private var notice: String? {
        if model.isKeyForge1 {
            return "KeyForge a été mis à jour. Ouvrez l'app une fois\u{A0}: d'ici là, vos identifiants se remplissent, mais rien ne peut être enregistré."
        }
        if model.hasUnreadableDeposits {
            return "Un enregistrement récent n'est pas lisible ici. Il est gardé\u{A0}: ouvrez l'app KeyForge pour le retrouver."
        }
        if let app = model.place.app {
            return "\(app) n'est lié à aucun site\u{A0}: KeyForge ne peut pas savoir quel identifiant lui revient."
        }
        return nil
    }

    private var othersTitle: String {
        if model.list.suggested.isEmpty && model.passkeys.isEmpty {
            return model.wantsCode ? "Vos codes de validation" : "Votre coffre"
        }
        return model.wantsCode ? "Autres codes" : "Autres identifiants"
    }

    private var othersNote: String {
        model.place.site == nil
            ? "iOS n'indique pas de site\u{A0}: KeyForge demande confirmation avant de remplir."
            : "Ces entrées ne sont pas celles de ce site\u{A0}: KeyForge demande confirmation avant de les remplir."
    }

    private var isEmpty: Bool {
        model.list.suggested.isEmpty && model.list.others.isEmpty && model.visiblePasskeys.isEmpty
    }

    @ViewBuilder
    private var emptyMessage: some View {
        if !model.search.isEmpty {
            MessageView(
                symbol: "magnifyingglass", title: "Aucun résultat",
                message: "Aucune entrée ne correspond à «\u{A0}\(model.search)\u{A0}»."
            )
        } else if model.wantsCode {
            MessageView(
                symbol: "clock.badge.checkmark", title: "Aucun code de validation",
                message: "Ajoutez un code de validation à une entrée dans l'app KeyForge\u{A0}: il apparaîtra ici."
            )
        } else {
            MessageView(
                symbol: "tray", title: "Aucun identifiant",
                message: "Enregistrez vos identifiants dans l'app KeyForge\u{A0}: ils apparaîtront ici."
            )
        }
    }
}

private struct EntryRow: View {
    let model: AutoFillModel
    let entry: AutofillEntry
    let isSuggested: Bool

    private var title: String { entry.title.isEmpty ? entry.site ?? "Sans titre" : entry.title }
    private var subtitle: String { entry.username.isEmpty ? entry.site ?? "" : entry.username }
    private var isInserting: Bool { model.request == .insertFromVault }
    private var givesCode: Bool { isInserting ? !model.texts(of: entry).contains(.password) : model.wantsCode }

    private var hint: String {
        if isInserting { return "Propose ce qu'il faut insérer dans le champ" }
        return model.wantsCode ? "Remplit le code de validation" : "Remplit cet identifiant et son mot de passe"
    }

    var body: some View {
        Button {
            Task { await model.choose(entry) }
        } label: {
            RowLabel(title: title, subtitle: subtitle) {
                if entry.favorite {
                    Image(systemName: "star.fill").foregroundStyle(Color.gold)
                }
                if model.wantsCode && isSuggested {
                    LiveCode(model: model, entry: entry)
                } else {
                    Image(systemName: givesCode ? "clock.fill" : "key.fill")
                        .foregroundStyle(Color.ember)
                }
            }
        }
        .listRowBackground(Color.surface)
        .accessibilityLabel(
            [title, subtitle == title ? "" : subtitle, entry.favorite ? "favori" : ""].filter { !$0.isEmpty }.joined(separator: ", ")
        )
        .accessibilityHint(hint)
    }
}

private struct PasskeyRow: View {
    let passkey: PasskeyChoice
    let choose: () -> Void

    var body: some View {
        Button(action: choose) {
            RowLabel(
                title: passkey.username.isEmpty ? passkey.title : passkey.username, subtitle: passkey.title,
                isAccountFirst: !passkey.username.isEmpty
            ) {
                Image(systemName: "person.badge.key.fill").foregroundStyle(Color.ember)
            }
        }
        .listRowBackground(Color.surface)
        .accessibilityLabel(["Passkey", passkey.username, passkey.title].filter { !$0.isEmpty }.joined(separator: ", "))
        .accessibilityHint("Se connecte avec cette passkey")
    }
}

private struct RowLabel<Accessory: View>: View {
    let title: String
    let subtitle: String
    /// Le compte est dans le titre, le nom de l'entrée dessous.
    var isAccountFirst = false
    @ViewBuilder let accessory: Accessory
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        // En très grand texte, l'étoile et le code passent dessous, et la pastille laisse sa place au texte.
        let isLarge = typeSize.isAccessibilitySize
        let layout = isLarge
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
            : AnyLayout(HStackLayout(spacing: 14))
        layout {
            if !isLarge {
                Text(title.trimmingCharacters(in: .whitespaces).prefix(1).uppercased())
                    .font(.headline)
                    .foregroundStyle(Color.onAccent)
                    .frame(width: 40, height: 40)
                    .background(Theme.ember, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            }
            VStack(alignment: .leading, spacing: 2) {
                AddressText(title, isValue: isAccountFirst)
                    .font(.body.weight(.semibold))
                    .foregroundStyle(Color.textPrimary)
                if !subtitle.isEmpty {
                    AddressText(subtitle, isValue: !isAccountFirst)
                        .font(.subheadline)
                        .foregroundStyle(Color.textSecondary)
                }
            }
            .lineLimit(isLarge ? 3 : 2)
            .frame(maxWidth: .infinity, alignment: .leading)
            // Un code ne se coupe pas : c'est au titre de passer à la ligne.
            HStack(spacing: isLarge ? 14 : 8) { accessory }.fixedSize(horizontal: !isLarge, vertical: false)
        }
        .multilineTextAlignment(.leading)
        .contentShape(Rectangle())
    }
}

/// Le code du moment. Un code à compteur ne se montre pas : le demander le consomme.
private struct LiveCode: View {
    let model: AutoFillModel
    let entry: AutofillEntry
    @State private var code: SecretString?

    var body: some View {
        Group {
            if let code {
                Text(groupedCode(code: code).value)
                    .font(.system(.body, design: .monospaced).weight(.semibold))
                    .foregroundStyle(Color.gold)
                    .contentTransition(.numericText())
                    // Seul sur sa ligne en très grand texte, il rétrécit plutôt que de se couper.
                    .lineLimit(1)
                    .minimumScaleFactor(0.6)
            } else {
                Image(systemName: "number").foregroundStyle(Color.ember)
            }
        }
        .task {
            while !Task.isCancelled, let live = await model.liveCode(of: entry) {
                code = live.code
                try? await Task.sleep(for: .seconds(max(1, live.seconds)))
            }
        }
    }
}

// MARK: Enregistrer

/// La confirmation d'un enregistrement demandé par iOS : ce qui sera ajouté ou remplacé.
private struct SaveView: View {
    let model: AutoFillModel
    let draft: SaveRequest
    let place: AutofillPlace
    @ScaledMetric(relativeTo: .body) private var symbolWidth: CGFloat = 22

    private var updated: AutofillEntry? {
        if case .update(let entry) = model.savePlan { return entry }
        return nil
    }

    var body: some View {
        VStack(spacing: 20) {
            Spacer()
            Image(systemName: updated == nil ? "tray.and.arrow.down.fill" : "arrow.triangle.2.circlepath")
                .font(.system(size: 50, weight: .semibold))
                .foregroundStyle(Theme.ember)
                .accessibilityHidden(true)
            Text(updated == nil ? "Enregistrer dans KeyForge\u{202F}?" : "Mettre à jour dans KeyForge\u{202F}?")
                .font(.title3.bold())
                .multilineTextAlignment(.center)
            VStack(alignment: .leading, spacing: 12) {
                if let name = place.name {
                    line(
                        place.sites.isEmpty ? "App" : "Site", name,
                        symbol: place.sites.isEmpty ? "app.fill" : "globe"
                    )
                }
                if !draft.username.isEmpty {
                    line("Identifiant", draft.username, symbol: "person.fill")
                }
                line("Mot de passe", "••••••••••••", symbol: "key.fill")
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .forgeCard()
            if let updated {
                Text("Le mot de passe de «\u{A0}\(updated.title)\u{A0}» sera remplacé par celui-ci. L'ancien reste dans l'historique de l'entrée.")
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
                    .multilineTextAlignment(.center)
            }
            Button {
                Task { await model.confirmSave() }
            } label: {
                ForgeLabel(updated == nil ? "Enregistrer" : "Mettre à jour", symbol: "lock.shield.fill")
            }
            Button {
                model.cancel()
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
            Image(systemName: symbol).foregroundStyle(Color.ember).frame(width: symbolWidth).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.caption.weight(.semibold)).foregroundStyle(Color.textSecondary)
                // En entier : c'est à ce site et à ce compte que le mot de passe sera rangé.
                AddressText(value, isValue: true).foregroundStyle(Color.textPrimary)
            }
        }
    }
}

// MARK: Forger et insérer

/// Le choix du type, comme dans l'app : un sélecteur d'iOS couperait « Mot de passe ».
private struct ForgeModePicker: View {
    @Binding var mode: GeneratorMode
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .footnote) private var symbolHeight: CGFloat = 18

    var body: some View {
        if typeSize.isAccessibilitySize { menu } else { row }
    }

    private var menu: some View {
        Menu {
            Picker("Type", selection: $mode) {
                ForEach(GeneratorMode.allCases) { Label($0.title, systemImage: $0.symbol).tag($0) }
            }
        } label: {
            HStack(spacing: 12) {
                Text(mode.title)
                    .font(.headline)
                    .multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Image(systemName: "chevron.up.chevron.down")
            }
            .foregroundStyle(Color.textPrimary)
            .forgeCard(padding: 16)
        }
        .accessibilityLabel("Type")
        .accessibilityValue(mode.title)
    }

    private var row: some View {
        HStack(alignment: .top, spacing: 4) {
            ForEach(GeneratorMode.allCases) { cell($0) }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(5)
        .background(RoundedRectangle(cornerRadius: Theme.corner, style: .continuous).fill(Color.surface))
        .overlay(RoundedRectangle(cornerRadius: Theme.corner, style: .continuous).strokeBorder(Color.line))
    }

    private func cell(_ choice: GeneratorMode) -> some View {
        let isSelected = mode == choice
        return Button { mode = choice } label: {
            VStack(spacing: 5) {
                Image(systemName: choice.symbol).frame(height: symbolHeight)
                Text(choice.shortTitle).lineLimit(2).minimumScaleFactor(0.8).multilineTextAlignment(.center)
            }
            .font(.footnote.weight(.semibold))
            .foregroundStyle(isSelected ? Color.onAccent : Color.textSecondary)
            .padding(.horizontal, 4)
            .padding(.vertical, 10)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .background {
                if isSelected {
                    RoundedRectangle(cornerRadius: Theme.corner - 5, style: .continuous).fill(Theme.ember)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(choice.title)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }
}

private struct ForgeInsertView: View {
    /// L'app qui demande est quittée : le secret forgé ne l'attend pas.
    let isAway: Bool
    let insert: (SecretString) -> Void
    let openVault: () -> Void
    @State private var options = ForgeOptions.load()
    @State private var forged: ForgedSecret?
    /// Trois lignes. Fixe : un secret qui s'allonge ne pousse pas le curseur sous le doigt.
    @ScaledMetric(relativeTo: .title3) private var secretHeight: CGFloat = 84

    var body: some View {
        ScrollView {
            VStack(spacing: 20) {
                Button(action: openVault) {
                    Label("Depuis le coffre", systemImage: "lock.shield.fill").wideLabel()
                }
                .buttonStyle(.bordered)
                .accessibilityHint("Insère un identifiant, un mot de passe ou un code que vous avez déjà")

                ForgeModePicker(mode: $options.mode)

                secretCard
                actions

                Text("Pensez à enregistrer ce nouveau mot de passe dans votre coffre KeyForge.")
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
                    .multilineTextAlignment(.center)

                VStack(alignment: .leading, spacing: 16) {
                    controls
                    OptionLine()
                    OptionNote("Ces réglages sont gardés ici, à part de ceux du générateur de l'app.")
                }
                .forgeCard()
            }
            .padding(20)
            .forgeColumn()
        }
        .onChange(of: options, initial: true) {
            options.store()
            forge()
        }
        .onChange(of: isAway) { _, isAway in
            if isAway { forged = nil } else { forge() }
        }
    }

    private var secretCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            ScrollView {
                Text(forged?.value.value ?? " ")
                    .font(.system(.title3, design: .monospaced).weight(.semibold))
                    .foregroundStyle(Color.textPrimary)
                    // Pas de sélection : copié par le menu d'iOS, il échapperait à la politique du presse-papiers.
                    .frame(maxWidth: .infinity, minHeight: secretHeight, alignment: .leading)
                    .contentTransition(.numericText())
            }
            .scrollIndicators(.visible)
            .scrollBounceBehavior(.basedOnSize)
            .frame(height: secretHeight)
            if let strength = forged?.strength {
                Label("\(strength.title) · \(Int(strength.bits.rounded())) bits", systemImage: strength.level.symbol)
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(strength.level.color)
                    .lineLimit(1)
                    .minimumScaleFactor(0.6)
            }
        }
        .forgeCard()
    }

    private var actions: some View {
        AdaptiveRow {
            Button(action: forge) {
                Label("Reforger", systemImage: "arrow.triangle.2.circlepath")
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 14)
                    .background(Color.surfaceHigh, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                    .foregroundStyle(Color.textPrimary)
            }
            Button {
                if let forged { insert(forged.value) }
            } label: {
                ForgeLabel("Insérer", symbol: "text.insert")
            }
            .disabled(forged == nil)
        }
    }

    @ViewBuilder
    private var controls: some View {
        switch options.mode {
        case .password: PasswordControls(options: $options.password)
        case .passphrase: PassphraseControls(options: $options.passphrase)
        case .pin: PinControls(options: $options.pin)
        case .gibberish: GibberishControls(options: $options.gibberish, bits: forged?.strength.bits ?? 0)
        }
    }

    /// Le même moteur que l'app, avec les réglages choisis ici.
    private func forge() {
        forged = try? forgeSecret(recipe: options.recipe)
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
                .accessibilityHidden(true)
            Text("KeyForge remplit vos mots de passe et vos passkeys")
                .font(.title3.bold())
                .multilineTextAlignment(.center)
            Text("Vos identifiants KeyForge sont proposés au-dessus du clavier, dans Safari et dans vos apps. Chaque secret reste dans KeyForge et n'en sort qu'après \(BiometricAuth.label).")
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
                .multilineTextAlignment(.center)
            Button(action: done) {
                ForgeLabel("Terminé")
            }
            .padding(.top, 8)
            Spacer()
        }
        .padding(28)
        .forgeColumn()
        .scrollsWhenTooTall()
    }
}

/// Rien ne peut être rempli : pourquoi, et quoi faire. iOS ne laisse pas une extension de remplissage
/// ouvrir son app : le texte dit de le faire.
private struct TroubleView: View {
    let title: String
    let message: String
    let isConfiguring: Bool
    let retry: () -> Void

    var body: some View {
        VStack(spacing: 18) {
            Spacer()
            Image(systemName: "exclamationmark.shield.fill")
                .font(.system(size: 50, weight: .semibold))
                .foregroundStyle(Theme.ember)
                .accessibilityHidden(true)
            Text(title)
                .font(.title3.bold())
                .multilineTextAlignment(.center)
            Text(message)
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
                .multilineTextAlignment(.center)
            Button(action: retry) {
                ForgeLabel(isConfiguring ? "Terminé" : "Réessayer")
            }
            .padding(.top, 8)
            Spacer()
        }
        .padding(28)
        .forgeColumn()
        .scrollsWhenTooTall()
        .frame(maxWidth: .infinity, maxHeight: .infinity)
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
                .accessibilityHidden(true)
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
