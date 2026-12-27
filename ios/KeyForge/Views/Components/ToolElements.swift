import SwiftUI

// Les éléments communs des écrans : lire le coffre, ranger des cartes, dire une remarque ou un échec, saisir
// un secret.

// MARK: - Lire le coffre

/// Lit une valeur dans le coffre ouvert, la relit à chaque changement, et la montre. Une valeur qui
/// n'existe plus se dit ; un échec se réessaie. Changer ce que `read` lit demande un autre `id`.
struct VaultReader<Value: Sendable, Content: View>: View {
    let read: @Sendable (KeyForgeSession) throws -> Value
    @ViewBuilder let content: (Value) -> Content
    @Environment(VaultStore.self) private var vault
    @State private var value: Value?
    @State private var problem: (any Error)?
    @State private var attempt = 0

    private struct Version: Equatable {
        var revision: Int
        var attempt: Int
        var isOpen: Bool
    }

    var body: some View {
        Group {
            if let value {
                content(value)
            } else if let problem {
                failure(problem)
            } else {
                ProgressView().controlSize(.large).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task(id: Version(revision: vault.revision, attempt: attempt, isOpen: vault.isOpen)) { await load() }
    }

    private func load() async {
        guard vault.isOpen else { return }
        do {
            let found = try await vault.read(read)
            guard !Task.isCancelled else { return }
            (value, problem) = (found, nil)
        } catch {
            // Un changement de plus, ou un verrouillage : une autre lecture suit.
            guard vault.isOpen, !Task.isCancelled else { return }
            (value, problem) = (nil, error)
        }
    }

    private func failure(_ error: any Error) -> some View {
        let isGone = (error as? KeyForgeError)?.code == .notFound
        return ContentUnavailableView {
            Label(isGone ? "Introuvable" : "Lecture impossible", systemImage: isGone ? "questionmark.folder" : "exclamationmark.triangle")
        } description: {
            Text(error.localizedDescription).formNote()
        } actions: {
            if !isGone {
                Button { attempt += 1 } label: { Text("Réessayer").barLabel() }.buttonStyle(.bordered).tint(.ember)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

extension ToastCenter {
    /// Fait un geste, et le dit ; un échec s'affiche. `isFelt` : le succès se sent aussi sous le doigt.
    func perform(
        _ done: String? = nil, symbol: String = "checkmark.circle.fill", isFelt: Bool = true,
        _ body: @escaping @MainActor () async throws -> Void
    ) {
        Task {
            do {
                try await body()
                if isFelt { Haptics.success() }
                if let done { show(done, symbol: symbol) }
            } catch {
                show(error)
            }
        }
    }
}

// MARK: - Mise en page

/// Des cartes en colonnes quand la largeur le permet, en une seule sinon, et toujours en une seule aux
/// tailles de texte d'accessibilité.
struct CardGrid<Content: View>: View {
    /// Pas plus que la largeur utile du plus petit écran (320 points) : une colonne plus large en sortirait.
    var minimum: CGFloat = 280
    @ViewBuilder let content: Content
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let columns = typeSize.isAccessibilitySize
            ? [GridItem(.flexible())]
            : [GridItem(.adaptive(minimum: minimum), spacing: 14, alignment: .top)]
        LazyVGrid(columns: columns, spacing: 14) { content }
    }
}

/// Un écran d'outil : ses cartes défilent, au plus sur deux ou trois colonnes.
struct ToolScroll<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) { content }
                .padding(20)
                .frame(maxWidth: 1080)
                .frame(maxWidth: .infinity)
        }
        .scrollDismissesKeyboard(.interactively)
    }
}

extension View {
    /// Un écran poussé dans la navigation : fond, titre, coffre à ouvrir s'il s'est refermé.
    func toolScreen(_ title: String) -> some View {
        VaultGate(opensAtOnce: true) { self }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ForgeBackground(intensity: 0.5))
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
    }

    /// Une feuille d'outil : son titre, de quoi la fermer, et le coffre à ouvrir s'il s'est refermé.
    func toolSheet(_ title: String, close: String = "Fermer") -> some View {
        toolScreen(title).inSheet(title, close: close)
    }

    /// Le cadre de toute feuille à lire : sa pile de navigation, son titre, de quoi la fermer, et les messages
    /// qui passent. Ne demande rien au coffre.
    func inSheet(_ title: String, close: String = "Fermer") -> some View {
        SheetFrame(title: title, close: close, content: self)
    }
}

private struct SheetFrame<Content: View>: View {
    let title: String
    let close: String
    let content: Content
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            content
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button(close) { dismiss() }
                    }
                }
        }
        .presentationDragIndicator(.visible)
        .showsToasts()
    }
}

// MARK: - Avancement

/// Un travail long : ce qu'il fait, où il en est, et de quoi l'arrêter.
///
/// VoiceOver dit chaque étape quand elle commence, et l'avancement quand on le lui demande, par dizaines :
/// jamais chaque pour cent.
struct ProgressBlock: View {
    let title: String
    /// L'étape du moment.
    let step: String
    /// Où en est une suite d'opérations : « Fichier 2 sur 5 ». VoiceOver le dit alors au lieu de chaque étape,
    /// qui reviendrait à chaque fichier.
    var detail: String?
    /// `nil` : l'étape ne dit pas où elle en est.
    let percent: Int?
    /// À savoir pendant ce temps.
    let note: String
    var stopTitle = "Annuler"
    /// Vrai une fois l'arrêt demandé : il peut attendre la fin d'un calcul.
    var isStopping = false
    let stop: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(title)
                .font(.headline)
                .foregroundStyle(Color.textPrimary)
                .accessibilityAddTraits(.isHeader)
            VStack(alignment: .leading, spacing: 8) {
                if let percent {
                    ProgressView(value: Double(percent), total: 100).tint(.ember)
                } else {
                    ProgressView().frame(maxWidth: .infinity)
                }
                AdaptiveRow(column: .leading) {
                    Text(step)
                    Spacer(minLength: 0)
                    if let detail { Text(detail).monospacedDigit() }
                    if let percent { Text("\(percent)\u{202F}%").monospacedDigit() }
                }
                .font(.footnote)
                .foregroundStyle(Color.textSecondary)
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel([detail, step].compactMap { $0 }.joined(separator: ", "))
            .accessibilityValue(percent.map { "\($0 / 10 * 10)\u{202F}%" } ?? "En cours")
            Text(note)
                .font(.footnote)
                .foregroundStyle(Color.textSecondary)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button {
                Haptics.warning()
                stop()
            } label: {
                Text(isStopping ? "Arrêt en cours…" : stopTitle).wideLabel()
            }
            .buttonStyle(.bordered)
            .tint(.ember)
            .disabled(isStopping)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .onChange(of: detail ?? step) { _, said in VoiceOver.say(said) }
    }
}

/// Une opération longue du cœur, tant qu'elle dure.
struct OperationView: View {
    let title: String
    let note: String
    let operation: LongOperation
    var subject = OperationSubject.backup
    /// Où en est une suite d'opérations : « Fichier 2 sur 5 ».
    var detail: String?
    /// Ce que fait le bouton, s'il fait plus qu'arrêter cette opération.
    var stop: (() -> Void)?

    /// Une restauration est écrite : seule sa relecture s'arrête.
    private var isDone: Bool { subject == .backup && operation.progress.step == .verifying }

    var body: some View {
        ProgressBlock(
            title: title, step: operation.progress.step.label(for: subject), detail: detail, percent: operation.progress.percent,
            note: isDone ? "Tout est déjà restauré\u{A0}: arrêter la relecture ne défait rien." : note,
            stopTitle: isDone ? "Arrêter la relecture" : "Annuler", isStopping: operation.isStopped, stop: stop ?? operation.stop
        )
    }
}

// MARK: - Cartes et lignes

/// Une carte à toucher : ce qu'elle ouvre, en deux lignes.
struct ToolCard: View {
    let title: String
    let detail: String
    let symbol: String
    var tint: Color = .ember
    /// Un état à signaler sous le détail.
    var note: String?

    var body: some View {
        HStack(alignment: .top, spacing: 14) {
            SymbolBadge(symbol: symbol, tint: tint)
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.headline).foregroundStyle(Color.textPrimary)
                Text(detail).font(.subheadline).foregroundStyle(Color.textSecondary)
                if let note { Text(note).font(.footnote.weight(.semibold)).foregroundStyle(tint) }
            }
            .multilineTextAlignment(.leading)
            .frame(maxWidth: .infinity, alignment: .leading)
            Image(systemName: "chevron.right")
                .font(.footnote.weight(.bold))
                .foregroundStyle(Color.textSecondary)
                .accessibilityHidden(true)
        }
        .forgeCard(padding: 16)
        .contentShape(Rectangle())
        .contentShape(.hoverEffect, RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
        .hoverEffect(.lift)
        .accessibilityElement(children: .combine)
    }
}

/// Le symbole d'une carte, dans sa pastille. Aux tailles d'accessibilité, il laisse la place au texte.
struct SymbolBadge: View {
    let symbol: String
    var tint: Color = .ember
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        if !typeSize.isAccessibilitySize {
            Image(systemName: symbol)
                .font(.headline)
                .foregroundStyle(tint)
                .frame(width: 44, height: 44)
                .background(RoundedRectangle(cornerRadius: 13, style: .continuous).fill(tint.opacity(0.14)))
                .accessibilityHidden(true)
        }
    }
}

/// Une carte et son titre.
struct ForgeSection<Content: View>: View {
    let title: String
    let symbol: String
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            SectionTitle(title: title, symbol: symbol)
            content
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
    }
}

/// Une remarque ou un état, dans une carte ou un formulaire : un symbole de couleur, un texte lisible.
struct RemarkLine: View {
    private let text: String
    private let symbol: String
    private let color: Color

    init(_ text: String, symbol: String = "info.circle.fill", color: Color = .gold) {
        (self.text, self.symbol, self.color) = (text, symbol, color)
    }

    /// Ce qui est en jeu, sans gravité excessive.
    static func warning(_ text: String, symbol: String = "exclamationmark.triangle.fill") -> RemarkLine {
        RemarkLine(text, symbol: symbol, color: .warning)
    }

    var body: some View {
        Label {
            Text(text).foregroundStyle(Color.textPrimary)
        } icon: {
            Image(systemName: symbol).foregroundStyle(color)
        }
        .font(.footnote)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Une opération arrêtée : ni un échec, ni un succès. Dite aussi à VoiceOver.
struct HaltLine: View {
    let message: String

    init(_ message: String) { self.message = message }

    var body: some View {
        RemarkLine(message, symbol: "stop.circle.fill")
            .onAppear { VoiceOver.say(message) }
            .onChange(of: message) { _, message in VoiceOver.say(message) }
    }
}

/// Un échec, dans une carte ou une feuille.
struct ErrorLine: View {
    let message: String

    var body: some View {
        Label(message, systemImage: "exclamationmark.octagon.fill")
            .font(.footnote.weight(.semibold))
            .foregroundStyle(Color.failure)
            .frame(maxWidth: .infinity, alignment: .leading)
            .onAppear { VoiceOver.say(message) }
            .onChange(of: message) { _, message in VoiceOver.say(message) }
            .transition(.move(edge: .top).combined(with: .opacity))
    }
}

/// Un nom de variable ou un texte technique : à chasse fixe. Trop long, il passe à la ligne après un
/// « _ » plutôt qu'au milieu d'un mot.
struct CodeName: View {
    let name: String
    var font: Font = .system(.body, design: .monospaced)

    var body: some View {
        Text(name.replacingOccurrences(of: "_", with: "_\u{200B}"))
            .font(font.weight(.semibold))
            .foregroundStyle(Color.textPrimary)
            .accessibilityLabel(name)
    }
}

/// Une valeur à lire et à recopier. D'un seul tenant et trop longue pour sa ligne, une adresse se coupe
/// sans le tiret qu'iOS y ajouterait, qu'elle n'a pas.
struct ValueText: View {
    let value: String
    /// Ce que c'est, pour VoiceOver. `nil` : la ligne le dit déjà.
    var name: String?

    var body: some View {
        if value.contains(where: \.isWhitespace) {
            voiced(Text(value)).textSelection(.enabled)
        } else {
            ViewThatFits(in: .horizontal) {
                voiced(Text(value)).lineLimit(1).textSelection(.enabled)
                // Sans sélection, qui emporterait les coupures invisibles.
                voiced(Text(value.breakable))
            }
        }
    }

    @ViewBuilder
    private func voiced(_ text: Text) -> some View {
        if let name { text.spoken(name, value) } else { text.accessibilityLabel(value) }
    }
}

/// Une liste de noms sous un titre, repliée : une comparaison, un aperçu d'import.
struct NameList: View {
    let title: String
    let names: [String]
    let symbol: String
    let tint: Color
    var note: String?
    @State private var isOpen = false

    var body: some View {
        if !names.isEmpty {
            DisclosureGroup(isExpanded: $isOpen) {
                VStack(alignment: .leading, spacing: 8) {
                    if let note { Text(note).font(.footnote).foregroundStyle(Color.textSecondary) }
                    ForEach(Array(names.enumerated()), id: \.offset) { _, name in
                        CodeName(name: name, font: .system(.footnote, design: .monospaced))
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, 8)
            } label: {
                Label {
                    Text("\(title)\u{A0}: \(names.count)").foregroundStyle(Color.textPrimary)
                } icon: {
                    Image(systemName: symbol).foregroundStyle(tint)
                }
                .font(.subheadline.weight(.semibold))
                .multilineTextAlignment(.leading)
                .frame(minHeight: 44)
            }
        }
    }
}

// MARK: - Saisir un secret

/// Un champ secret, masqué ou montré. Montré d'un appui sur l'œil, il se masque de nouveau après le délai
/// choisi, une fois quitté ; ce que l'écran montre lui-même, un mot de passe neuf par exemple, reste lisible.
///
/// Jamais pendant la saisie : iOS vide un champ masqué à la première frappe qui suit.
struct SecretInput: View {
    private struct Peek: Equatable {
        var isOn: Bool
        var text: SecretString
    }

    let title: String
    /// Ce que montre le champ vide, quand le titre n'y tiendrait pas.
    let hint: String
    @Binding var text: String
    let keyboard: UIKeyboardType
    /// Accepte plusieurs lignes. Sinon la touche Retour en ajouterait une au mot de passe, sans se voir.
    let allowsLines: Bool
    @State private var ownChoice: Bool
    /// L'utilisateur l'a montré avec l'œil.
    @State private var isPeeking = false
    @FocusState private var isFocused: Bool
    /// Prévient l'écran, juste avant que le délai ne masque ce qui se lisait.
    private let onTimeout: () -> Void
    /// Le choix de l'écran, quand il le fait lui-même. Sa valeur est lue par l'écran : elle le redessine.
    private let choice: Binding<Bool>?
    private let chosen: Bool?
    @Environment(AppSettings.self) private var settings

    init(
        title: String, hint: String? = nil, text: Binding<String>, keyboard: UIKeyboardType = .default, allowsLines: Bool = false,
        isShown: Bool = false, reveals: Binding<Bool>? = nil, onTimeout: @escaping () -> Void = {}
    ) {
        self.onTimeout = onTimeout
        (self.title, self.hint, self.keyboard, self.allowsLines) = (title, hint ?? title, keyboard, allowsLines)
        _text = text
        _ownChoice = State(initialValue: isShown)
        (choice, chosen) = (reveals, reveals?.wrappedValue)
    }

    private var isShown: Bool { chosen ?? ownChoice }

    private func toggle() {
        isPeeking = !isShown
        if let choice { choice.wrappedValue = !isShown } else { ownChoice.toggle() }
    }

    var body: some View {
        HStack {
            Group {
                if isShown, allowsLines {
                    TextField(title, text: $text, prompt: .hint(hint), axis: .vertical).lineLimit(1...6)
                } else if isShown {
                    TextField(title, text: $text, prompt: .hint(hint))
                } else if text.contains("\n") {
                    // Un champ masqué n'a qu'une ligne : y taper effacerait les autres.
                    Text("Plusieurs lignes, masquées").foregroundStyle(Color.textSecondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    SecureField(title, text: $text, prompt: .hint(hint))
                }
            }
            .focused($isFocused)
            .font(.system(.body, design: .monospaced))
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .keyboardType(keyboard)
            Button(action: toggle) {
                Image(systemName: isShown ? "eye.slash" : "eye")
                    .contentTransition(.symbolEffect(.replace))
                    .tapTarget()
            }
            .buttonStyle(.borderless)
            .accessibilityLabel(isShown ? "Masquer\u{A0}: \(title)" : "Afficher\u{A0}: \(title)")
        }
        .task(id: Peek(isOn: isPeeking && isShown && !isFocused, text: SecretString(text))) {
            guard isPeeking, isShown, !isFocused, !settings.policy.showsSecretsAtOnce else { return }
            try? await Task.sleep(for: .seconds(settings.policy.revealTimeout))
            guard !Task.isCancelled, isPeeking else { return }
            onTimeout()
            toggle()
        }
        // Masqué par l'écran, puis montré par lui : ce n'est plus le choix de l'œil.
        .onChange(of: isShown) { _, isShown in if !isShown { isPeeking = false } }
    }
}

/// La phrase d'une sauvegarde, masquée ou visible.
struct PhraseField: View {
    @Binding var phrase: SecretString
    @Binding var reveals: Bool
    var onTimeout: () -> Void = {}

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "key.fill")
                .foregroundStyle(Color.ember)
                .accessibilityHidden(true)
            SecretInput(
                title: "Phrase de la sauvegarde", hint: "Phrase", text: $phrase.value, reveals: $reveals, onTimeout: onTimeout
            )
        }
        .padding(14)
        .background(Color.well, in: RoundedRectangle(cornerRadius: 14))
        .overlay(
            RoundedRectangle(cornerRadius: 14)
                .strokeBorder(phrase.isEmpty ? Color.line : Color.ember.opacity(0.5), lineWidth: 1)
        )
    }
}

extension View {
    /// Un champ dans une carte : un creux, 44 points de haut au moins.
    func inWell() -> some View {
        padding(12).frame(minHeight: 44).background(Color.well, in: RoundedRectangle(cornerRadius: 14))
    }

    /// Une valeur du coffre pour VoiceOver : ce qu'elle est, puis son contenu, caractère par caractère si
    /// `isSpelled`. Lue seule, elle ne dirait pas de quoi il s'agit.
    func spoken(_ name: String, _ value: String, isSpelled: Bool = false) -> some View {
        accessibilityLabel(name)
            .accessibilityValue(isSpelled ? Text(value).speechSpellsOutCharacters() : Text(value))
    }
}

/// Un menu de choix dans une carte, avec son nom : iOS n'y montrerait que la valeur choisie.
struct CardPicker<Value: Hashable, Choices: View>: View {
    let title: String
    @Binding var selection: Value
    @ViewBuilder let choices: Choices

    var body: some View {
        AdaptiveRow {
            Text(title).font(.subheadline.weight(.medium)).accessibilityHidden(true)
            Picker(title, selection: $selection) { choices }
                .pickerStyle(.menu)
                .tint(.ember)
                // Un menu d'iOS n'a que la hauteur d'une ligne : la valeur doit y tenir.
                .dynamicTypeSize(...DynamicTypeSize.accessibility1)
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .trailing)
        }
    }
}

/// Le coffre d'arrivée, s'il y en a plusieurs.
struct VaultPicker: View {
    var title = "Coffre"
    /// Hors d'un formulaire.
    var isInCard = false
    @Binding var selection: UUID?
    @Environment(VaultStore.self) private var vault

    var body: some View {
        Group {
            if vault.vaults.count > 1, isInCard {
                CardPicker(title: title, selection: $selection) {
                    ForEach(vault.vaults) { Text($0.details.name).tag(Optional($0.id)) }
                }
            } else if vault.vaults.count > 1 {
                Picker(selection: $selection) {
                    ForEach(vault.vaults) { Text($0.details.name).tag(Optional($0.id)) }
                } label: {
                    Label(title, systemImage: "lock.shield.fill")
                }
            }
        }
        .onAppear { selection = selection ?? vault.vaults.first?.id }
    }
}

// MARK: - Un fichier en clair

/// Un fichier qui contient des secrets sans protection : de quoi le partager, et l'effacer. Il s'efface
/// de toute façon avec cet écran, et le cœur l'efface en se fermant.
struct PlaintextFileCard: View {
    let file: URL
    /// Ce que le fichier contient : « 12 entrées ».
    let contents: String
    var remarks: [String] = []
    let onErased: () -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label("Fichier en clair", systemImage: "lock.open.fill")
                .font(.headline)
                .foregroundStyle(Color.danger)
            Text("\(contents) en toutes lettres\u{A0}: quiconque ouvre ce fichier peut tout lire. Rangez-le là où il doit servir, puis supprimez-le de partout.")
                .font(.subheadline)
                .foregroundStyle(Color.textPrimary)
            ForEach(remarks, id: \.self) { RemarkLine($0) }
            ShareFileButton(file: file)
            Button(role: .destructive) {
                toasts.perform("Fichier effacé de KeyForge", symbol: "trash.fill") {
                    try await vault.read { try $0.clearExports() }
                    onErased()
                }
            } label: {
                Label("Effacer le fichier", systemImage: "trash").wideLabel()
            }
            .buttonStyle(.bordered)
            .tint(.danger)
            Text("La copie gardée par KeyForge s'efface en fermant cet écran. Celle que vous avez partagée reste où vous l'avez mise.")
                .font(.footnote)
                .foregroundStyle(Color.textSecondary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
        // Le cœur vient de se fermer, et le fichier avec lui.
        .onChange(of: vault.phase) { _, phase in if phase != .open { onErased() } }
        .onDisappear {
            // Verrouillé, le cœur l'a déjà effacé.
            Task { try? await vault.read { try $0.clearExports() } }
        }
    }
}

extension View {
    /// Tient `presence` au courant de ce que cet écran est montré ou non.
    func tracksPresence(_ presence: ScreenPresence) -> some View {
        onAppear { presence.came() }.onDisappear { presence.left() }
    }
}

extension PickedFile {
    /// Attend le fichier, hors du fil principal et hors de la file du coffre.
    func waitForDownload() async throws {
        try await Task.detached { try self.download() }.value
    }
}
