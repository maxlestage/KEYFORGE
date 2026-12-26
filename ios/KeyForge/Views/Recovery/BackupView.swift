import SwiftUI
import UniformTypeIdentifiers

/// La sauvegarde chiffrée du coffre : la faire (une phrase, un fichier `.keyforge` à garder où l'on veut),
/// ou la restaurer, avec un aperçu avant d'écrire. Les sauvegardes texte de KeyForge 1 se restaurent aussi.
struct BackupView: View {
    enum Mode: String, Identifiable {
        case exporting, importing
        var id: String { rawValue }
    }

    let mode: Mode
    /// La sauvegarde à restaurer, déjà choisie ailleurs.
    var file: URL? = nil

    var body: some View {
        VaultGate(opensAtOnce: true, isRestoreScreen: mode == .importing) {
            ScrollView {
                Group {
                    switch mode {
                    case .exporting: CreateBackupPane()
                    case .importing: RestorePane(initial: file)
                    }
                }
                .padding(20)
                .forgeColumn()
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(ForgeBackground(intensity: 0.5))
        .inSheet(mode == .exporting ? "Sauvegarder" : "Restaurer")
    }
}

// MARK: - Restaurer

private struct RestorePane: View {
    private enum Phase: Equatable {
        case form
        case opening
        case preview
        /// « Remplacer » est choisi : sauvegarder d'abord ce coffre, ou non.
        case offering
        /// Cette sauvegarde se fait.
        case backingUp
        case restoring
        /// `isInterrupted` : sa relecture a été arrêtée.
        case done(RestoreReport, isInterrupted: Bool)

        /// Vrai tant que la sauvegarde ouverte sert.
        var needsBackup: Bool { [.preview, .offering, .backingUp].contains(self) }
    }

    /// Ce qu'une façon de restaurer changerait, dans ce coffre à cet instant.
    private struct Weighed {
        var strategy: RestoreStrategy
        var revision: Int
        var outlook: RestoreOutlook
    }

    /// Le fichier que l'écran d'avant connaît déjà.
    let initial: URL?
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var phase = Phase.form
    @State private var operation = LongOperation()
    /// Le calcul de l'aperçu, après un autre choix. Un par calcul : le précédent finit de s'arrêter.
    @State private var weighing: LongOperation?
    @State private var weighed: Weighed?
    @State private var halt: String?
    /// Vrai : ce que contient ce coffre est maintenant dans une sauvegarde, hors de KeyForge. Faux : une
    /// partie seulement. `nil` : pas de sauvegarde.
    @State private var isSafe: Bool?
    /// La copie de travail du fichier choisi ou du texte collé.
    @State private var file: URL?
    @State private var fileName = ""
    @State private var info: BackupInfo?
    @State private var phrase: SecretString = ""
    @State private var reveals = false
    @State private var isPicking = false
    @State private var problem: String?
    /// La phrase demande plus de calcul que conseillé : l'utilisateur peut l'accepter.
    @State private var isHeavy = false
    /// La sauvegarde ouverte ; le coffre la ferme en se fermant.
    @State private var backup: OpenedBackup?
    @State private var strategy = RestoreStrategy.merge
    @State private var outlook: RestoreOutlook?
    @State private var isConfirming = false
    @State private var presence = ScreenPresence()

    var body: some View {
        Group {
            switch phase {
            case .form:
                form.transition(.opacity)
            case .opening:
                OperationView(
                    title: "Ouverture de la sauvegarde",
                    note: "Elle est lue et vérifiée en entier. Rien ne change dans votre coffre.", operation: operation
                )
                .forgeCard()
                .transition(.opacity)
            case .preview:
                if let backup { preview(backup).transition(.opacity) }
            case .restoring:
                OperationView(
                    title: "Restauration en cours",
                    note: "Tout, ou rien\u{A0}: arrêtée, elle ne change rien. Quitter KeyForge l'arrête aussi.", operation: operation
                )
                .forgeCard()
                .transition(.opacity)
            case .offering:
                VStack(spacing: 18) {
                    SafeguardOffer(
                        consequence: replacement, backUp: { phase = .backingUp },
                        skip: { (isSafe, isConfirming) = (nil, true) }
                    )
                    backToPreview
                }
                .transition(.opacity)
            case .backingUp:
                VStack(spacing: 18) {
                    CreateBackupPane(plan: BackupPlan(extent: .archive)) { holdsEverything in
                        (isSafe, isConfirming) = (holdsEverything, true)
                    }
                    backToPreview
                }
                .transition(.opacity)
            case .done(let report, let isInterrupted):
                result(report, isInterrupted).transition(.scale(scale: 0.9).combined(with: .opacity))
            }
        }
        .animation(.spring(response: 0.5, dampingFraction: 0.82), value: phase)
        .interactiveDismissDisabled(phase == .opening || phase == .restoring)
        .confirmationDialog("Remplacer le contenu du coffre\u{202F}?", isPresented: $isConfirming, titleVisibility: .visible) {
            Button("Remplacer", role: .destructive) { if let backup { restore(backup) } }
        } message: {
            Text(replacement + safeguard)
        }
        .fileImporter(isPresented: $isPicking, allowedContentTypes: [.data, .text]) { result in
            switch result {
            case .success(let url): take(url.lastPathComponent) { try WorkFolder.copy(url) }
            case .failure(let error): problem = error.localizedDescription
            }
        }
        .onChange(of: vault.isOpen) { _, isOpen in
            // Le coffre s'est fermé, la sauvegarde avec lui : la rouvrir.
            if !isOpen, phase.needsBackup {
                (backup, outlook, weighed, phase, isConfirming) = (nil, nil, nil, .form, false)
                problem = "La sauvegarde s'est refermée avec le coffre. Rouvrez-la."
            }
        }
        .tracksPresence(presence)
        .onAppear {
            guard let initial, file == nil else { return }
            take(initial.lastPathComponent) { try WorkFolder.copy(initial) }
        }
        .onDisappear {
            // Une restauration se finit ; le reste ne sert plus à personne.
            if phase == .opening { operation.stop() }
            weighing?.stop()
            if phase != .restoring { discard(backup) }
            WorkFolder.remove(file)
        }
    }

    /// Referme la sauvegarde ouverte, hors du fil principal : le cœur s'en sert peut-être encore un instant.
    private func discard(_ backup: OpenedBackup?) {
        guard let backup else { return }
        Task.detached { backup.close() }
    }

    // MARK: Choisir et ouvrir

    private var form: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label("La sauvegarde", systemImage: "doc.text.fill")
                .font(.headline)
            Text("Un fichier .keyforge, ou une sauvegarde texte de KeyForge 1, à ouvrir ou à coller.")
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
            VStack(spacing: 12) {
                Button {
                    isPicking = true
                } label: {
                    Label("Choisir un fichier", systemImage: "folder").wideLabel()
                }
                Button {
                    guard let text = UIPasteboard.general.string else {
                        return problem = "Le presse-papiers ne contient pas de texte."
                    }
                    take("Texte collé") {
                        let file = try WorkFolder.make().appendingPathComponent("collé.txt")
                        try Data(text.utf8).write(to: file, options: .completeFileProtection)
                        return file
                    }
                } label: {
                    Label("Coller le texte", systemImage: "doc.on.clipboard").wideLabel()
                }
            }
            .buttonStyle(.bordered)
            .tint(.ember)

            if let info {
                VStack(alignment: .leading, spacing: 4) {
                    Label(info.format == .keyForge ? "Sauvegarde KeyForge" : "Sauvegarde de KeyForge 1", systemImage: "checkmark.seal.fill")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Color.success)
                    Text("\(fileName) · \(Int64(clamping: info.size).formatted(.byteCount(style: .file)))")
                        .font(.caption)
                        .foregroundStyle(Color.textSecondary)
                }
                .accessibilityElement(children: .combine)
            }

            PhraseField(phrase: $phrase, reveals: $reveals)

            if let last = vault.unseenRestore { RemarkLine.warning(last) }
            if let halt { HaltLine(halt) }
            if let problem { ErrorLine(message: problem) }
            if isHeavy {
                Button { open(acceptingCost: true) } label: { Text("Ouvrir quand même").barLabel() }
                    .buttonStyle(.bordered)
                    .tint(.ember)
            }

            Button {
                open(acceptingCost: false)
            } label: {
                Label("Ouvrir et voir le contenu", systemImage: "lock.open.fill")
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(EmberButtonStyle())
            .disabled(info == nil || phrase.isEmpty)
        }
        .forgeCard()
        .animation(.snappy, value: info)
    }

    /// Garde une copie du fichier et lit son en-tête, hors du fil principal.
    private func take(_ name: String, _ copy: @escaping @Sendable () throws -> URL) {
        (problem, halt, info, isHeavy) = (nil, nil, nil, false)
        WorkFolder.remove(file)
        file = nil
        Task {
            do {
                let (copy, read) = try await Task.detached {
                    let file = try copy()
                    do {
                        return (file, try inspectBackup(file: file))
                    } catch {
                        WorkFolder.remove(file)
                        throw error
                    }
                }.value
                (file, info, fileName) = (copy, read, name)
            } catch {
                problem = error.localizedDescription
                Haptics.warning()
            }
        }
    }

    private func open(acceptingCost: Bool) {
        guard let file else { return }
        (problem, halt, isHeavy, isSafe) = (nil, nil, false, nil)
        vault.forgetUnseenRestore()
        phase = .opening
        let phrase = phrase, strategy = strategy, limit = acceptingCost ? info?.cost : nil
        Task {
            do {
                let (opened, outlook) = try await operation.run(calls: 2) { trackers in
                    try await vault.prepareToRestore()
                    return try await vault.keepingOpen {
                        try await vault.read { session in
                            let opened = try session.openBackup(
                                file: file, phrase: phrase, limit: limit, tracker: trackers[0]
                            )
                            do {
                                return (opened, try session.restoreOutlook(of: opened, strategy, tracker: trackers[1]))
                            } catch {
                                opened.close()
                                throw error
                            }
                        }
                    }
                }
                // L'écran s'est fermé pendant l'ouverture : la sauvegarde ne reste pas en mémoire.
                guard !presence.isGone else { return opened.close() }
                (backup, self.outlook, phase) = (opened, outlook, .preview)
                weighed = Weighed(strategy: strategy, revision: vault.revision, outlook: outlook)
                Haptics.success()
            } catch {
                // Un refus à cause du calcul demandé peut se lever ; les autres, non.
                isHeavy = (error as? KeyForgeError)?.code == .refused && !acceptingCost && isCostly
                halt = OperationHalt(error)?.message("L'ouverture", "Rien n'a changé dans votre coffre.")
                problem = halt == nil ? error.localizedDescription : nil
                phase = .form
                Haptics.warning()
            }
        }
    }

    private var isCostly: Bool { info?.isCostly ?? false }

    // MARK: Aperçu

    private func preview(_ backup: OpenedBackup) -> some View {
        let content = backup.preview()
        return VStack(alignment: .leading, spacing: 16) {
            Label("\(content.mode.label) du \(content.createdAt.formatted(date: .long, time: .shortened))", systemImage: "shippingbox.fill")
                .font(.headline)
            VStack(alignment: .leading, spacing: 6) {
                ForEach(content.lines, id: \.label) { Label($0.label, systemImage: $0.symbol) }
            }
            .font(.subheadline)

            Divider().overlay(Color.line)
            Picker("Comment restaurer", selection: $strategy) {
                Text("Réunir").tag(RestoreStrategy.merge)
                Text("Copier").tag(RestoreStrategy.copies)
                Text("Remplacer").tag(RestoreStrategy.replace)
            }
            .pickerStyle(.segmented)
            Text(explanation).font(.footnote).foregroundStyle(Color.textSecondary)

            if let outlook {
                RestoreOutlookView(outlook: outlook)
            } else if let weighing, weighing.isRunning {
                OperationView(
                    title: "Calcul de l'aperçu", note: "La sauvegarde est comparée à votre coffre. Rien n'est écrit.",
                    operation: weighing
                )
            }

            if let halt { HaltLine(halt) }
            if let problem { ErrorLine(message: problem) }

            Button {
                if strategy != .replace { return restore(backup) }
                // Rien à perdre : la question suffit.
                if outlook?.changes.losesContent == true { phase = .offering } else { isConfirming = true }
            } label: {
                Label("Restaurer", systemImage: "arrow.down.doc.fill").frame(maxWidth: .infinity)
            }
            .buttonStyle(EmberButtonStyle())
            .disabled(outlook == nil)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
        .onChange(of: strategy) { _, strategy in weigh(backup, strategy) }
    }

    /// Ce que « Remplacer » fait. L'effacement voyage comme les autres changements.
    private var replacement: String {
        "Ce coffre revient à l'état de la sauvegarde. Ce qu'elle ne contient pas est effacé"
            + (vault.status?.sync.mode == .on ? ", ici et sur vos autres appareils synchronisés." : ".")
    }

    private var safeguard: String {
        switch isSafe {
        case true?: " La sauvegarde que vous venez de faire permet d'y revenir."
        case false?: " Attention\u{A0}: la sauvegarde que vous venez de faire n'a pas tout ce qu'il contient maintenant."
        case nil: ""
        }
    }

    private var backToPreview: some View {
        Button { phase = .preview } label: { Text("Revenir à l'aperçu").wideLabel() }
            .buttonStyle(.bordered)
            .tint(.ember)
    }

    private var explanation: String {
        switch strategy {
        case .merge: "La version la plus récente de chaque entrée gagne, l'autre va dans son historique. Rien n'est effacé."
        case .copies: "Tout est ajouté à côté de ce que vous avez déjà, même en double."
        case .replace: "Le coffre revient à l'état de la sauvegarde\u{202F}; ce qu'elle ne contient pas est effacé."
        }
    }

    private func weigh(_ backup: OpenedBackup, _ strategy: RestoreStrategy) {
        weighing?.stop()
        problem = nil
        if let weighed, weighed.strategy == strategy, weighed.revision == vault.revision {
            return outlook = weighed.outlook
        }
        (outlook, halt) = (nil, nil)
        let operation = LongOperation(), revision = vault.revision
        weighing = operation
        Task {
            do {
                let found = try await operation.run { trackers in
                    try await vault.keepingOpen {
                        try await vault.read {
                            try $0.restoreOutlook(of: backup, strategy, tracker: trackers[0])
                        }
                    }
                }
                // Un autre choix a pu être fait entre-temps.
                guard strategy == self.strategy else { return }
                outlook = found
                weighed = Weighed(strategy: strategy, revision: revision, outlook: found)
            } catch {
                guard strategy == self.strategy else { return }
                halt = OperationHalt(error)?.message("La comparaison à votre coffre", "Rien n'a changé.")
                guard OperationHalt(error) == .stopped, let weighed, weighed.revision == vault.revision else {
                    return problem = halt == nil ? error.localizedDescription : nil
                }
                // Arrêté : le choix d'avant, dont l'aperçu est connu.
                self.strategy = weighed.strategy
            }
        }
    }

    private func restore(_ backup: OpenedBackup) {
        guard let changes = outlook?.changes else { return }
        (problem, halt) = (nil, nil)
        let strategy = strategy
        Task {
            if strategy == .replace {
                guard await vault.authorize(.delete, reason: "Remplacez le contenu du coffre") else { return }
            }
            // Deux appuis de suite ne font qu'une restauration, et rien ne se restaure d'une sauvegarde refermée.
            guard phase.needsBackup else { return }
            phase = .restoring
            do {
                let report = try await operation.run { trackers in
                    try await vault.keepingOpen {
                        try await vault.restore(backup, strategy, changesSettings: changes.settings, tracker: trackers[0])
                    }
                }
                backup.close()
                self.backup = nil
                phrase = ""
                // Faite, puis arrêtée pendant sa relecture : par l'utilisateur, ou avec le coffre.
                let isInterrupted = !report.verified && (operation.isStopped || !vault.isOpen)
                phase = .done(report, isInterrupted: isInterrupted)
                let conclusion = report.conclusion(isInterrupted: isInterrupted)
                if conclusion.isSure { Haptics.success() } else { Haptics.warning() }
                if presence.isGone, vault.isOpen { toasts.show(conclusion.text, symbol: "arrow.counterclockwise") }
            } catch VaultStoreError.authenticationRefused {
                phase = .preview
                if presence.isGone { discard(backup) }
            } catch {
                halt = OperationHalt(error)?.message("La restauration", "Rien n'a changé dans votre coffre.")
                problem = halt == nil ? error.localizedDescription : nil
                // Fermé avec le coffre, même rouvert depuis, l'aperçu ne sert plus.
                phase = vault.isOpen && OperationHalt(error) != .closed ? .preview : .form
                Haptics.warning()
                guard presence.isGone else { return }
                discard(backup)
                if vault.isOpen { toasts.show(halt ?? error.localizedDescription, symbol: "stop.circle.fill") }
            }
        }
    }

    private func result(_ report: RestoreReport, _ isInterrupted: Bool) -> some View {
        let summary = report.changes.summary
        let count = summary.created + summary.replaced
        let conclusion = report.conclusion(isInterrupted: isInterrupted)
        return VStack(spacing: 14) {
            if conclusion.isSure {
                AnimatedCheck(checked: true, size: 64).padding(.top, 6).accessibilityHidden(true)
            } else {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.system(size: 52, weight: .bold))
                    .foregroundStyle(Color.warning)
                    .padding(.top, 6)
                    .accessibilityHidden(true)
            }
            Text(count == 0
                ? "Tout était déjà en place"
                : counted(Int(clamping: count), "élément restauré", "éléments restaurés"))
                .font(.title3.weight(.bold))
            Text(conclusion.text)
                .font(.subheadline)
                .multilineTextAlignment(.center)
                .foregroundStyle(conclusion.isSure ? Color.textSecondary : Color.textPrimary)
        }
        .frame(maxWidth: .infinity)
        .forgeCard()
    }
}

/// Ce qu'une restauration changerait dans ce coffre. Ce qui serait effacé est nommé.
struct RestoreOutlookView: View {
    let outlook: RestoreOutlook
    /// Les noms des entrées effacées sont dépliés.
    @State var isExpanded = false

    var body: some View {
        let changes = outlook.changes
        VStack(alignment: .leading, spacing: 6) {
            count(changes.summary.created, "élément ajouté", "éléments ajoutés", "plus.circle.fill")
            count(changes.summary.replaced, "élément remplacé", "éléments remplacés", "arrow.triangle.2.circlepath")
            count(changes.summary.unchanged, "élément déjà en place", "éléments déjà en place", "checkmark.circle.fill")
            count(changes.summary.conflicts, "contradiction réglée", "contradictions réglées", "arrow.triangle.branch")
            count(UInt64(changes.missing.count), "renvoi vers un élément absent", "renvois vers des éléments absents", "questionmark.circle.fill")
            if changes.settings {
                Label("Les réglages de confidentialité de la sauvegarde remplacent les vôtres", systemImage: "gearshape.fill")
            }
            ForEach(changes.lostRecords, id: \.self) { RemarkLine.warning($0) }
            if !changes.deleted.isEmpty { deletions(changes) }
        }
        .font(.subheadline)
    }

    @ViewBuilder
    private func deletions(_ changes: RestoreChanges) -> some View {
        Text("Effacé de ce coffre")
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(Color.danger)
            .padding(.top, 8)
            .accessibilityAddTraits(.isHeader)
        ForEach(changes.otherDeletions, id: \.label) { line in
            Label(line.label, systemImage: line.symbol)
        }
        if !outlook.deletedItems.isEmpty {
            DisclosureGroup(isExpanded: $isExpanded) {
                // Paresseuse : il peut y en avoir des milliers.
                LazyVStack(alignment: .leading, spacing: 10) {
                    ForEach(outlook.deletedItems) { item in
                        Label {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(item.title.isEmpty ? "Sans titre" : item.title).foregroundStyle(Color.textPrimary)
                                let detail = item.trashedAt == nil ? item.subtitle : "À la corbeille"
                                if !detail.isEmpty { Text(detail).font(.footnote).foregroundStyle(Color.textSecondary) }
                            }
                        } icon: {
                            Image(systemName: item.kind.symbol).foregroundStyle(Color.textSecondary)
                        }
                        .accessibilityElement(children: .combine)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.vertical, 8)
            } label: {
                Label(counted(outlook.deletedItems.count, "entrée", "entrées"), systemImage: "trash.fill")
                    .foregroundStyle(Color.danger)
                    .frame(minHeight: 44)
            }
            .tint(.danger)
        }
    }

    @ViewBuilder
    private func count(_ value: UInt64, _ one: String, _ many: String, _ symbol: String) -> some View {
        if value > 0 { Label(counted(Int(clamping: value), one, many), systemImage: symbol) }
    }
}

/// Avant de remplacer un coffre : garder ce qu'il contient, ou s'en passer, en le disant.
struct SafeguardOffer: View {
    /// Ce que remplacer va faire.
    let consequence: String
    let backUp: () -> Void
    /// Un refus clair, qui se confirme encore.
    let skip: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label("Garder d'abord ce coffre\u{202F}?", systemImage: "externaldrive.badge.plus").font(.headline)
            Text(consequence).font(.subheadline).foregroundStyle(Color.textSecondary)
            Text("Une sauvegarde de ce qu'il contient maintenant, historique compris, est le seul moyen d'y revenir ensuite. KeyForge la relit en entier avant de continuer.")
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
            Button(action: backUp) { Label("Sauvegarder d'abord ce coffre", systemImage: "lock.doc.fill") }
                .buttonStyle(EmberButtonStyle())
            Button(role: .destructive, action: skip) { Text("Remplacer sans le sauvegarder").wideLabel() }
                .buttonStyle(.bordered)
                .tint(.danger)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
    }
}
