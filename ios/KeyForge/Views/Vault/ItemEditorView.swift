import SwiftUI

/// L'éditeur d'une entrée, neuve ou relue, quel que soit son type. Coffre fermé, une entrée neuve s'y
/// range quand même.
///
/// Une entrée relue vient du coffre : verrouillé, il la cache. Une saisie commencée attend dessous, et ne se
/// remontre qu'une fois le coffre rouvert et la lecture autorisée de nouveau ; sans saisie, l'éditeur se
/// ferme.
struct ItemEditorView: View {
    /// `nil` : une entrée neuve.
    private let edited: UUID?
    /// L'entrée telle qu'elle était. `nil` pour une neuve.
    private let original: ItemDraft?
    /// La saisie telle qu'elle s'est ouverte.
    private let initial: ItemDraft
    private let onSaved: ([UUID]) -> Void
    @State private var draft: ItemDraft
    @State private var home: UUID?
    @State private var facets = ItemFacets()
    @State private var isSaving = false
    @State private var problem: String?
    @State private var isAbandoning = false
    /// Le coffre s'est verrouillé pendant la saisie d'une entrée relue.
    @State private var isCovered = false
    @Environment(VaultStore.self) private var vault
    @Environment(\.dismiss) private var dismiss

    /// Une entrée neuve. `home` : le coffre à proposer ; nul, le premier. `onSaved` reçoit les entrées
    /// créées.
    init(new draft: ItemDraft, in home: UUID? = nil, onSaved: @escaping ([UUID]) -> Void) {
        (edited, original, initial, self.onSaved) = (nil, nil, draft, onSaved)
        _draft = State(initialValue: draft)
        _home = State(initialValue: home)
    }

    /// Une entrée du coffre. L'éditeur contient ses secrets : appeler `authorize(.reveal)` avant.
    init(item: Item, onSaved: @escaping () -> Void) {
        let draft = ItemDraft(item)
        (edited, original, initial) = (item.id, draft, draft)
        self.onSaved = { _ in onSaved() }
        _draft = State(initialValue: draft)
        _home = State(initialValue: item.vault)
    }

    var body: some View {
        NavigationStack {
            Group {
                if edited == nil {
                    form
                } else {
                    VaultGate {
                        if isCovered { CoveredDraftView { isCovered = false } } else { form }
                    }
                }
            }
            .background(Color.ink)
            .navigationTitle(edited == nil ? draft.template?.shortLabel ?? draft.kind.shortLabel : "Modifier")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Annuler") { if draft == initial { dismiss() } else { isAbandoning = true } }
                        // Partie, l'entrée s'enregistre : dire le contraire serait faux.
                        .disabled(isSaving)
                }
                ToolbarItem(placement: .confirmationAction) {
                    if isSaving {
                        ProgressView()
                    } else {
                        Button("Enregistrer") { save() }.bold().keyboardShortcut("s").disabled(isCovered)
                    }
                }
            }
        }
        .presentationDragIndicator(.visible)
        .showsToasts()
        .interactiveDismissDisabled(draft != initial || isSaving)
        .onAppear { home = home ?? vault.vaults.first?.id }
        .onChange(of: vault.showsContent, initial: true) { _, isShown in
            guard edited != nil, !isShown else { return }
            if draft == initial, !isSaving { dismiss() } else { isCovered = true }
        }
        .task(id: vault.isOpen) {
            // Fermé, le coffre ne montre plus ses dossiers ni ses étiquettes.
            guard vault.isOpen else { return facets = ItemFacets() }
            if let found = try? await vault.facets(.all) { facets = found }
        }
        .alert(
            "Entrée non enregistrée", isPresented: Binding(get: { problem != nil }, set: { if !$0 { problem = nil } }),
            presenting: problem
        ) { _ in
            Button("Reprendre", role: .cancel) {}
        } message: { problem in
            Text(problem)
        }
        .confirmationDialog("Abandonner cette saisie\u{202F}?", isPresented: $isAbandoning, titleVisibility: .visible) {
            Button("Abandonner", role: .destructive) { dismiss() }
        } message: {
            Text(edited == nil ? "Rien ne sera enregistré." : "L'entrée restera telle qu'elle était.")
        }
    }

    private var form: some View {
        Form {
            Section {
                TextField(titleHint, text: $draft.title, prompt: .hint(titleHint))
                    .textInputAutocapitalization(.sentences)
            } header: {
                Text("Titre").formNote()
            }
            // Les champs d'un modèle sont l'essentiel ; le texte de la note ne fait que les compléter.
            if draft.template != nil { CustomFieldsSection(title: "Informations", fields: $draft.fields) }
            ContentSection(draft: $draft, isNew: edited == nil)
            organization
            if draft.template == nil { CustomFieldsSection(fields: $draft.fields) }
            if !hidesNotes {
                Section {
                    TextField("Notes", text: $draft.notes.value, prompt: .hint("Notes"), axis: .vertical).lineLimit(3...8)
                } header: {
                    Text("Notes").formNote()
                }
            }
        }
        .scrollContentBackground(.hidden)
        .scrollDismissesKeyboard(.interactively)
        .disabled(isSaving)
    }

    private var titleHint: String {
        switch draft.kind {
        case .login: "Titre (ex. Banque)"
        case .payment: "Titre (ex. Carte bleue)"
        case .secureNote: "Titre (ex. Porte du garage)"
        case .apiSecret: "Titre, ou celui du service"
        case .otp: "Titre, ou celui du service"
        case .recovery: "Titre, ou celui du service"
        default: "Titre"
        }
    }

    /// Une note a déjà son texte.
    private var hidesNotes: Bool { draft.kind == .secureNote && initial.notes.isEmpty }

    // MARK: Rangement

    private var organization: some View {
        Section {
            Toggle(isOn: $draft.isFavorite) { Label("Favori", systemImage: "star.fill") }.tint(.gold)
            if edited == nil, vault.vaults.count > 1 {
                Picker(selection: $home) {
                    ForEach(vault.vaults) { Text($0.details.name).tag(Optional($0.id)) }
                } label: {
                    Label("Coffre", systemImage: "lock.shield.fill")
                }
            }
            HStack {
                Label {
                    TextField("Dossier", text: $draft.folder, prompt: .hint("Dossier (ex. Travail/Clients)"))
                } icon: {
                    Image(systemName: "folder.fill")
                }
                suggestions("Choisir un dossier", facets.folders.filter { $0 != draft.folder }) { draft.folder = $0 }
            }
            ForEach(draft.tags, id: \.self) { tag in
                HStack {
                    Label(tag, systemImage: "tag.fill")
                    Spacer()
                    Button { draft.tags.removeAll { $0 == tag } } label: {
                        Image(systemName: "xmark.circle.fill").foregroundStyle(Color.textSecondary).tapTarget()
                    }
                    .buttonStyle(.borderless)
                    .accessibilityLabel("Retirer l'étiquette \(tag)")
                }
            }
            HStack {
                Label {
                    TextField("Ajouter une étiquette", text: $draft.typedTag, prompt: .hint("Ajouter une étiquette"))
                        .onSubmit {
                            add(draft.fullTags)
                            draft.typedTag = ""
                        }
                } icon: {
                    Image(systemName: "tag")
                }
                suggestions("Choisir une étiquette", facets.tags.filter { !draft.tags.contains($0) }) { add([$0]) }
            }
            Toggle(isOn: hasExpiry) { Label("Échéance", systemImage: "calendar") }.tint(.ember)
            if let date = draft.expiresAt {
                DatePicker(
                    "Le", selection: Binding(get: { date }, set: { draft.expiresAt = $0 }), displayedComponents: .date
                )
            }
        } header: {
            Text("Rangement").formNote()
        } footer: {
            if draft.expiresAt != nil {
                Text("KeyForge la signale dans la liste trente jours avant.").formNote()
            } else if let hint = draft.template?.expiryHint {
                Text(hint).formNote()
            }
        }
    }

    private var hasExpiry: Binding<Bool> {
        Binding(
            get: { draft.expiresAt != nil },
            set: { isOn in
                draft.expiresAt = isOn
                    ? initial.expiresAt ?? Calendar.current.date(byAdding: .year, value: 1, to: Date())
                    : nil
            }
        )
    }

    /// Chaque étiquette une seule fois.
    private func add(_ tags: [String]) {
        for tag in tags where !draft.tags.contains(tag) { draft.tags.append(tag) }
    }

    @ViewBuilder
    private func suggestions(_ label: String, _ values: [String], choose: @escaping (String) -> Void) -> some View {
        if !values.isEmpty {
            Menu {
                ForEach(values, id: \.self) { value in Button(value) { choose(value) } }
            } label: {
                Image(systemName: "chevron.up.chevron.down").foregroundStyle(Color.ember).tapTarget()
            }
            .accessibilityLabel(label)
        }
    }

    // MARK: Enregistrer

    private func save() {
        if let reason = draft.problem(since: original) {
            Haptics.warning()
            problem = reason
            return
        }
        isSaving = true
        let draft = draft, original = original
        Task {
            defer { isSaving = false }
            do {
                var ids: [UUID] = []
                if let edited, let original {
                    try await vault.update(edited, with: draft, since: original)
                    ids = [edited]
                } else {
                    // Verrouillé pendant la saisie, le coffre choisi reste le bon.
                    ids = try await vault.create(draft, in: home)
                }
                Haptics.success()
                onSaved(ids)
                dismiss()
            } catch VaultStoreError.authenticationRefused {
                // La saisie reste là : rien n'a été enregistré.
            } catch {
                Haptics.warning()
                problem = error.localizedDescription
            }
        }
    }
}

/// Une saisie commencée avant le verrouillage, coffre rouvert : la montrer, c'est montrer les secrets de
/// l'entrée.
private struct CoveredDraftView: View {
    let uncover: () -> Void
    @Environment(VaultStore.self) private var vault

    var body: some View {
        StartupScreen(
            symbol: "square.and.pencil", title: "Votre saisie vous attend",
            paragraphs: ["Le coffre s'est verrouillé avant que vous l'enregistriez."]
        ) {
            UnlockButton(title: "Reprendre la saisie") { Task { await resume() } }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .task { await resume() }
    }

    private func resume() async {
        // Verrouillé de nouveau pendant la question : la réponse ne vaut plus.
        if await vault.authorize(.reveal, reason: "Reprenez votre saisie"), vault.isOpen { uncover() }
    }
}

/// Un identifiant neuf à saisir, déjà en partie rempli.
struct NewLogin: Identifiable {
    let id = UUID()
    var draft: LoginDraft
}

/// L'éditeur d'un identifiant, pour le générateur et les liens `otpauth://`.
struct LoginEditView: View {
    private let editor: ItemEditorView

    init(new draft: LoginDraft, onSaved: @escaping ([UUID]) -> Void) {
        editor = ItemEditorView(new: ItemDraft(draft), onSaved: onSaved)
    }

    init(item: Item, onSaved: @escaping () -> Void) {
        editor = ItemEditorView(item: item, onSaved: onSaved)
    }

    var body: some View { editor }
}

// MARK: - Champs libres

private struct CustomFieldsSection: View {
    var title = "Champs libres"
    @Binding var fields: [FieldDraft]

    var body: some View {
        Section {
            ForEach($fields) { $field in
                // Ce que VoiceOver en dit : son nom, ou à défaut « Valeur ».
                let name = field.label.trimmed
                let title = name.isEmpty ? "Valeur" : name
                VStack(alignment: .leading, spacing: 8) {
                    // En très grand texte, le nom prend toute la largeur, et les boutons passent dessous.
                    AdaptiveRow(column: .leading) {
                        TextField("Nom du champ", text: $field.label, prompt: .hint("Nom du champ"), axis: .vertical)
                            .font(.subheadline.weight(.semibold))
                            // Deux champs qui s'étirent dans une même ligne : sans cela, l'un écrase l'autre.
                            .fixedSize(horizontal: false, vertical: true)
                        HStack(spacing: 26) {
                            Button {
                                field.isHidden.toggle()
                            } label: {
                                Image(systemName: field.isHidden ? "lock.fill" : "lock.open")
                                    .foregroundStyle(field.isHidden ? Color.gold : Color.textSecondary)
                                    .tapTarget()
                            }
                            .accessibilityLabel(field.isHidden ? "Champ secret" : "Champ visible")
                            .accessibilityHint(field.isHidden ? "Le montre sans attendre sur la fiche" : "Le masque sur la fiche")
                            Button {
                                let id = field.id
                                fields.removeAll { $0.id == id }
                            } label: {
                                Image(systemName: "minus.circle.fill").foregroundStyle(Color.danger).tapTarget()
                            }
                            .accessibilityLabel(name.isEmpty ? "Retirer ce champ" : "Retirer le champ \(name)")
                        }
                    }
                    .buttonStyle(.borderless)
                    if field.isHidden {
                        SecretInput(title: title, hint: "Valeur", text: $field.value.value, allowsLines: true)
                    } else {
                        TextField(title, text: $field.value.value, prompt: .hint("Valeur"), axis: .vertical)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .padding(.vertical, 4)
            }
            Button { fields.append(FieldDraft()) } label: { Label("Ajouter un champ", systemImage: "plus") }
        } header: {
            Text(title).formNote()
        } footer: {
            if fields.contains(where: \.isHidden) {
                Text("Un champ au cadenas fermé reste masqué sur la fiche jusqu'à ce que vous le demandiez.").formNote()
            }
        }
    }
}
