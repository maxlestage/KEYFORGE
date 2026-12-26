import SwiftUI

/// Faire une sauvegarde : ce qu'elle contient, sa phrase, puis le fichier `.keyforge` à garder où l'on veut.
/// Dans `BackupView(mode: .exporting)`.
///
/// `onKept` : cette sauvegarde précède le remplacement du coffre, qui attend qu'elle soit hors de KeyForge.
/// Son contenu ne se choisit pas : tout. Reçoit vrai si elle a bien tout ce que le coffre contient encore.
///
/// `isExport` : l'écran d'avant disait « Exporter » ; celui-ci garde le mot.
struct CreateBackupPane: View {
    private enum Phase: Equatable {
        case form
        case working
        case done(BackupReport)
    }

    private let onKept: ((Bool) -> Void)?
    private let isExport: Bool
    @Environment(VaultStore.self) private var vault
    @State private var phase = Phase.form
    @State private var plan: BackupPlan
    @State private var operation = LongOperation()
    @State private var halt: OperationHalt?
    /// L'état du coffre que contient la sauvegarde.
    @State private var savedRevision: Int?
    /// Le fichier a été donné à une autre app, ou rangé hors de KeyForge.
    @State private var isKept = false
    @State private var isChoosing = false
    @State private var typed = NewBackupPhrase()
    /// Chiffré. L'app qui le reçoit peut le lire encore après la fermeture de cet écran : il s'efface
    /// au lancement suivant.
    @State private var file: URL?
    @State private var problem: String?
    /// Les fichiers joints qui font échouer la sauvegarde : l'utilisateur peut s'en passer.
    @State private var damaged: [DamagedEntry] = []

    init(plan: BackupPlan = BackupPlan(), isExport: Bool = false, onKept: ((Bool) -> Void)? = nil) {
        (self.isExport, self.onKept) = (isExport, onKept)
        _plan = State(initialValue: plan)
    }

    var body: some View {
        Group {
            switch phase {
            case .form:
                VStack(spacing: 18) {
                    if onKept == nil { contents }
                    phraseCard
                }
                .transition(.opacity)
            case .working:
                OperationView(
                    title: isExport ? "Export en cours" : "Sauvegarde en cours",
                    note: "Le fichier est écrit, puis relu en entier avant d'être rendu. Quitter KeyForge arrête la sauvegarde.",
                    operation: operation
                )
                .forgeCard()
                .transition(.opacity)
            case .done(let report):
                result(report).transition(.scale(scale: 0.9).combined(with: .opacity))
            }
        }
        .animation(.spring(response: 0.5, dampingFraction: 0.82), value: phase)
        .interactiveDismissDisabled(phase == .working)
        .onDisappear(perform: operation.stop)
        .sheet(isPresented: $isChoosing) { BackupSelectionView(selection: $plan.selection) }
    }

    // MARK: Contenu

    private var contents: some View {
        VStack(alignment: .leading, spacing: 12) {
            Label("Que sauvegarder\u{202F}?", systemImage: "shippingbox.fill").font(.headline)
            ForEach(BackupPlan.Extent.allCases) { extent in
                let isSelected = plan.extent == extent
                Button {
                    Haptics.selection()
                    withAnimation(.snappy) { plan.extent = extent }
                    if extent == .chosen, !plan.hasContent { isChoosing = true }
                } label: {
                    HStack(alignment: .top, spacing: 12) {
                        AnimatedCheck(checked: isSelected).padding(.top, 2).accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(extent.title).font(.subheadline.weight(.semibold)).foregroundStyle(Color.textPrimary)
                            Text(extent.detail).font(.footnote).foregroundStyle(Color.textSecondary)
                        }
                        .multilineTextAlignment(.leading)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(isSelected ? .isSelected : [])
            }
            if plan.extent == .chosen {
                Button { isChoosing = true } label: {
                    Label(plan.hasContent ? plan.selection.summary : "Choisir le contenu", systemImage: "checklist").wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.ember)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
    }

    // MARK: Phrase

    private var phraseCard: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label("Une phrase pour tout protéger", systemImage: "key.horizontal.fill")
                .font(.headline)
            Text("Sans la phrase, la sauvegarde est illisible, et personne ne peut la retrouver\u{A0}: notez-la en lieu sûr.")
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)

            PhraseField(phrase: $typed.phrase, reveals: $typed.isShown) { typed.willMask() }
            // Là dès le départ : apparue pendant la frappe, elle déplacerait la suite sous le doigt.
            if typed.asksAgain {
                VStack(alignment: .leading, spacing: 8) {
                    SecretInput(title: "La même, encore", text: $typed.again.value).inWell()
                    if typed.differs { ForgeNote("Les deux phrases sont différentes.") }
                }
            }

            Button {
                typed.forge()
                Haptics.tap(.medium)
            } label: {
                Label("Générer une phrase de passe", systemImage: "wand.and.stars")
                    .font(.subheadline.weight(.semibold))
                    .tapTarget()
            }
            .buttonStyle(PressableStyle())
            .foregroundStyle(Color.gold)

            if !typed.phrase.isEmpty {
                let strength = typed.forgedStrength ?? StrengthReading.of(typed.phrase)
                VStack(spacing: 8) {
                    StrengthBar(strength: strength)
                    StrengthLabel(strength: strength)
                }
                .transition(.move(edge: .top).combined(with: .opacity))
            }

            OptionToggle(
                title: "Phrase renforcée",
                detail: "Quatre fois plus de mémoire à chaque essai, pour une copie gardée longtemps. L'ouvrir prend un peu plus de temps.",
                isOn: $plan.isReinforced
            )

            if let halt { HaltLine(halt.message("La sauvegarde", "Aucun fichier n'a été gardé.")) }
            if let problem { ErrorLine(message: problem) }
            ForEach(damaged) { DamagedCard(entry: $0) }
            if !damaged.isEmpty {
                Button { backUp(withoutDamagedFiles: true) } label: {
                    Text("Sauvegarder sans \(damaged.count > 1 ? "ces fichiers" : "ce fichier")").wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.ember)
            }

            Button {
                backUp(withoutDamagedFiles: false)
            } label: {
                Label(isExport ? "Chiffrer et exporter" : "Chiffrer et sauvegarder", systemImage: "lock.doc.fill")
            }
            .buttonStyle(EmberButtonStyle())
            .disabled(!typed.isReady || !plan.hasContent)

            if !typed.isLongEnough && !typed.phrase.isEmpty {
                Text("Au moins \(NewBackupPhrase.shortest) caractères.")
                    .font(.caption)
                    .foregroundStyle(Color.textSecondary)
            } else if typed.isLongEnough && typed.asksAgain && typed.again.isEmpty {
                Text("Tapez la phrase une seconde fois, ou affichez-la.")
                    .font(.caption)
                    .foregroundStyle(Color.textSecondary)
            } else if !plan.hasContent {
                Text("Choisissez d'abord le contenu.")
                    .font(.caption)
                    .foregroundStyle(Color.textSecondary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
        .animation(.snappy, value: typed.phrase.isEmpty)
    }

    // MARK: Résultat

    private func result(_ report: BackupReport) -> some View {
        let count = Int(clamping: report.record.items)
        let made = isExport
            ? counted(count, "entrée exportée", "entrées exportées") : counted(count, "entrée sauvegardée", "entrées sauvegardées")
        return VStack(spacing: 16) {
            AnimatedCheck(checked: true, size: 64)
                .padding(.top, 6)
                .accessibilityHidden(true)
            Text("\(made) et relue\(count > 1 ? "s" : "")")
                .font(.title3.weight(.bold))
                .multilineTextAlignment(.center)
            Text("Gardez ce fichier où vous voulez (Fichiers, un autre appareil, une clé USB)\u{A0}: il ne s'ouvre qu'avec votre phrase.")
                .font(.subheadline)
                .multilineTextAlignment(.center)
                .foregroundStyle(Color.textSecondary)
            if !report.omitted.isEmpty {
                ErrorLine(message: "\(counted(report.omitted.count, "fichier endommagé n'y est pas", "fichiers endommagés n'y sont pas")).")
            }
            if !report.recorded {
                ErrorLine(message: "La sauvegarde est bonne, mais KeyForge n'a pas pu en garder la date\u{A0}: la place manque sur l'appareil.")
            }
            if let waiting = report.waitingNote { RemarkLine.warning(waiting, symbol: "envelope.badge.fill") }
            if let file {
                ShareFileButton(file: file) { isKept = true }
                Text("\(file.lastPathComponent) · \(fileSize(report.record.size))")
                    .font(.caption)
                    .foregroundStyle(Color.textSecondary)
            }
            if let onKept {
                Divider().overlay(Color.line)
                if isKept {
                    Button { onKept(report.holdsEverything && savedRevision == vault.revision) } label: { Label("Continuer", systemImage: "arrow.right").wideLabel() }
                        .buttonStyle(.bordered)
                        .tint(.ember)
                } else {
                    RemarkLine("Enregistrez d'abord ce fichier hors de KeyForge\u{A0}: la copie d'ici s'efface au prochain lancement.")
                }
            }
        }
        .frame(maxWidth: .infinity)
        .forgeCard()
    }

    private func backUp(withoutDamagedFiles: Bool) {
        (problem, halt) = (nil, nil)
        Task {
            // Deux appuis de suite ne font qu'une sauvegarde.
            guard await vault.authorize(.export, reason: "Sauvegardez votre coffre"), phase == .form else { return }
            phase = .working
            let phrase = typed.phrase, request = plan.request(withoutDamagedFiles: withoutDamagedFiles)
            do {
                let name = "KeyForge \(Date().formatted(.iso8601.year().month().day())).keyforge"
                let target = try WorkFolder.make().appendingPathComponent(name)
                file = target
                let report = try await operation.run { trackers in
                    try await vault.keepingOpen {
                        try await vault.change(.none) {
                            try $0.createBackup(file: target, phrase: phrase, request: request, tracker: trackers[0])
                        }
                    }
                }
                (typed, damaged, savedRevision) = (NewBackupPhrase(), [], vault.revision)
                phase = .done(report)
                Haptics.success()
            } catch {
                WorkFolder.remove(file)
                file = nil
                // Dire lesquels, plutôt que « un document est endommagé ».
                damaged = (error as? KeyForgeError)?.code == .damaged ? await findDamaged() : []
                halt = OperationHalt(error)
                problem = halt == nil ? error.localizedDescription : nil
                phase = .form
                Haptics.warning()
            }
        }
    }

    /// Arrêtée, cette recherche ne trouve rien : l'échec de la sauvegarde se dit quand même.
    private func findDamaged() async -> [DamagedEntry] {
        let found = try? await operation.run { trackers in
            try await vault.keepingOpen { try await vault.read { try $0.damagedEntries(tracker: trackers[0]) } }
        }
        return found ?? []
    }
}

// MARK: - Choisir

/// La sauvegarde chiffrée de ces seuls éléments : des entrées, un projet. Elle peut encore se compléter.
struct ChosenBackupView: View {
    let selection: BackupSelection
    /// Le bouton qui y mène disait « Exporter chiffré ».
    var isExport = false

    var body: some View {
        ForgeSheet(title: isExport ? "Exporter chiffré" : "Sauvegarder", close: "Fermer") {
            CreateBackupPane(plan: BackupPlan(extent: .chosen, selection: selection), isExport: isExport)
        }
    }
}

/// Ce qu'une sauvegarde choisie contient : des coffres entiers, des entrées, des identités, des contacts,
/// des projets, les réglages.
struct BackupSelectionView: View {
    @Binding var selection: BackupSelection
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            VaultReader { try $0.backupInventory() } content: { BackupChoiceList(inventory: $0, selection: $selection) }
                .background(Color.ink)
                .navigationTitle("Contenu")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Tout retirer") { selection = BackupSelection() }.disabled(selection == BackupSelection())
                    }
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Terminé") { dismiss() }.bold()
                    }
                }
        }
        .presentationDragIndicator(.visible)
    }
}

private struct BackupChoiceList: View {
    let inventory: BackupInventory
    @Binding var selection: BackupSelection
    @State private var search = ""

    private var items: [ItemSummary] {
        let text = search.trimmingCharacters(in: .whitespaces)
        return text.isEmpty ? inventory.items : inventory.items.filter {
            $0.title.localizedStandardContains(text) || $0.subtitle.localizedStandardContains(text)
        }
    }

    var body: some View {
        List {
            if search.isEmpty {
                Section {
                    ForEach(inventory.vaults) { vault in
                        row(
                            vault.details.name, counted(vault.active + vault.archived + vault.trashed, "entrée", "entrées"),
                            "lock.shield.fill", vault.id, \.vaults
                        )
                    }
                } header: {
                    Text("Coffres entiers").formNote()
                }
                if !inventory.identities.isEmpty {
                    Section {
                        ForEach(inventory.identities) { row($0.name, "Avec sa clé privée", "person.text.rectangle.fill", $0.id, \.identities) }
                    } header: {
                        Text("Identités").formNote()
                    }
                }
                if !inventory.contacts.isEmpty {
                    Section {
                        ForEach(inventory.contacts) { row($0.name, "", "person.fill", $0.id, \.contacts) }
                    } header: {
                        Text("Contacts").formNote()
                    }
                }
                if !inventory.projects.isEmpty {
                    Section {
                        ForEach(inventory.projects) { row($0.name, $0.contents, "curlybraces", $0.id, \.projects) }
                    } header: {
                        Text("Projets").formNote()
                    }
                }
                Section {
                    Toggle(isOn: $selection.settings) { Label("Les réglages", systemImage: "gearshape.fill") }.tint(.ember)
                }
                .listRowBackground(Color.surface)
            }
            if !items.isEmpty {
                Section {
                    ForEach(items) { item in
                        if let reason = inventory.reason(for: item, in: selection) {
                            ChoiceRow(title: item.title, detail: reason, symbol: item.kind.symbol, isChosen: true)
                                .listRowBackground(Color.surface)
                        } else {
                            row(item.title, item.trashedAt == nil ? item.subtitle : "À la corbeille", item.kind.symbol, item.id, \.items)
                        }
                    }
                } header: {
                    Text("Entrées").formNote()
                }
            } else if !search.isEmpty {
                ContentUnavailableView("Aucun résultat", systemImage: "magnifyingglass").listRowBackground(Color.clear)
            }
        }
        .scrollContentBackground(.hidden)
        .searchable(text: $search, prompt: "Rechercher une entrée")
    }

    private func row(
        _ title: String, _ detail: String, _ symbol: String, _ id: UUID, _ set: WritableKeyPath<BackupSelection, Set<UUID>>
    ) -> some View {
        let isChosen = selection[keyPath: set].contains(id)
        return Button {
            Haptics.selection()
            if isChosen { selection[keyPath: set].remove(id) } else { selection[keyPath: set].insert(id) }
        } label: {
            ChoiceRow(title: title, detail: detail, symbol: symbol, isChosen: isChosen)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(isChosen ? .isSelected : [])
        .listRowBackground(Color.surface)
    }
}

private struct ChoiceRow: View {
    let title: String
    let detail: String
    let symbol: String
    let isChosen: Bool

    var body: some View {
        HStack(spacing: 12) {
            AnimatedCheck(checked: isChosen).accessibilityHidden(true)
            Image(systemName: symbol)
                .foregroundStyle(Color.ember)
                .frame(minWidth: 28)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title.isEmpty ? "Sans titre" : title).foregroundStyle(Color.textPrimary)
                if !detail.isEmpty { Text(detail).font(.footnote).foregroundStyle(Color.textSecondary) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(minHeight: 44)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}
