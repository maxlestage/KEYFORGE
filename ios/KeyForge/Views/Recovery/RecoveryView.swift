import SwiftUI

/// Le module Récupération : sauvegarder, vérifier, restaurer, importer, exporter.
///
/// À placer dans une pile de navigation : `NavigationStack { RecoveryView() }`.
struct RecoveryView: View {
    var body: some View {
        VaultReader { try $0.backups() } content: { RecoveryHome(records: $0) }
            .toolScreen("Récupération")
    }
}

private struct RecoveryHome: View {
    /// Ce qui s'ouvre dans une feuille : un travail à finir, ou à abandonner.
    private enum Errand: String, Identifiable {
        case backingUp, restoring, verifying, importing, exporting
        var id: Self { self }
    }

    let records: [BackupRecord]
    @Environment(VaultStore.self) private var vault
    /// `nil` : l'audit n'est pas fini.
    @State private var standing: BackupStanding?
    @State private var errand: Errand?

    var body: some View {
        ToolScroll {
            state
            CardGrid {
                card(.verifying, "Vérifier une sauvegarde", "Relire un fichier en entier, sans rien changer au coffre.", "checkmark.seal.fill", .success)
                card(.restoring, "Restaurer", "Voir ce que contient une sauvegarde, puis la réunir avec ce coffre ou le remplacer.", "arrow.counterclockwise.circle.fill", .violet)
                NavigationLink {
                    BackupHistoryView()
                } label: {
                    ToolCard(
                        title: "Sauvegardes faites",
                        detail: records.isEmpty ? "Aucune depuis cet appareil." : "\(counted(records.count, "sauvegarde", "sauvegardes")) depuis cet appareil.",
                        symbol: "clock.arrow.circlepath", tint: .gold
                    )
                }
                .buttonStyle(PressableStyle())
                NavigationLink {
                    DamagedFilesView()
                } label: {
                    ToolCard(
                        title: "Vérifier les fichiers joints", detail: "Relire chaque document du coffre, et trouver ceux qui sont abîmés.",
                        symbol: "stethoscope", tint: .gold
                    )
                }
                .buttonStyle(PressableStyle())
                if vault.status?.hasAside == true {
                    NavigationLink {
                        AsideVaultsView()
                    } label: {
                        ToolCard(
                            title: "Coffres mis de côté", detail: "Regarder dans un coffre que vous aviez remplacé, y revenir, reprendre ses identifiants, ou l'effacer.",
                            symbol: "archivebox.fill", tint: .violet
                        )
                    }
                    .buttonStyle(PressableStyle())
                }
            }
            SectionTitle(title: "Autres gestionnaires", symbol: "arrow.left.arrow.right")
            CardGrid {
                card(.importing, "Importer", "Depuis Mots de passe, Chrome, Firefox, Bitwarden, 1Password, Dashlane, ou tout CSV.", "square.and.arrow.down.fill", .ember)
                card(.exporting, "Exporter en clair", "En CSV ou en JSON, sans aucune protection, pour changer d'app.", "lock.open.fill", .danger)
            }
        }
        .sheet(item: $errand) { errand in
            switch errand {
            case .backingUp: BackupView(mode: .exporting)
            case .restoring: BackupView(mode: .importing)
            case .verifying: VerifyBackupView()
            case .importing: ImportItemsView()
            case .exporting: PlaintextExportView()
            }
        }
    }

    private var state: some View {
        ForgeSection(title: "Sauvegarde", symbol: "externaldrive.fill") {
            if let standing {
                BackupStandingLabel(standing: standing)
            } else {
                ProgressView().frame(maxWidth: .infinity, minHeight: 44)
            }
            Button { errand = .backingUp } label: { Label("Sauvegarder maintenant", systemImage: "lock.doc.fill") }
                .buttonStyle(EmberButtonStyle())
        }
        .task(id: vault.version) {
            let isSynced = vault.status?.sync.mode == .on
            guard vault.isOpen, let found = try? await vault.read({ try $0.backupStanding(isSynced: isSynced) }), !Task.isCancelled else { return }
            standing = found
        }
    }

    private func card(_ errand: Errand, _ title: String, _ detail: String, _ symbol: String, _ tint: Color) -> some View {
        Button {
            Haptics.tap()
            self.errand = errand
        } label: {
            ToolCard(title: title, detail: detail, symbol: symbol, tint: tint)
        }
        .buttonStyle(PressableStyle())
    }
}

// MARK: - Les sauvegardes faites

struct BackupHistoryView: View {
    var body: some View {
        VaultReader { try $0.backups() } content: { BackupHistory(records: $0) }
            .toolScreen("Sauvegardes faites")
    }
}

private struct BackupHistory: View {
    let records: [BackupRecord]
    @State private var isVerifying = false

    var body: some View {
        if records.isEmpty {
            ContentUnavailableView {
                Label("Aucune sauvegarde", systemImage: "lock.doc")
            } description: {
                Text("Celles que vous ferez depuis cet appareil s'inscriront ici, avec leur date et leur empreinte.").formNote()
            }
        } else {
            ToolScroll {
                RemarkLine("KeyForge note ce qu'il a écrit, pas où vous avez rangé le fichier\u{A0}: seul le relire dit qu'il est encore bon.")
                CardGrid { ForEach(records) { BackupRecordCard(record: $0) } }
                Button { isVerifying = true } label: { Label("Vérifier un fichier", systemImage: "checkmark.seal.fill").wideLabel() }
                    .buttonStyle(.bordered)
                    .tint(.ember)
            }
            .sheet(isPresented: $isVerifying) { VerifyBackupView() }
        }
    }
}

private struct BackupRecordCard: View {
    let record: BackupRecord
    @Environment(ToastCenter.self) private var toasts

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(record.createdAt.formatted(date: .long, time: .shortened)).font(.headline)
            Text("\(record.mode.label) · \(record.contents)").font(.subheadline).foregroundStyle(Color.textSecondary)
            if let date = record.verifiedAt {
                RemarkLine("Relue le \(date.formatted(date: .long, time: .shortened))", symbol: "checkmark.seal.fill", color: .success)
            } else {
                RemarkLine("Pas relue depuis", symbol: "seal")
            }
            Button {
                Clipboard.copyPublic(record.sha256)
                Haptics.success()
                toasts.show("Empreinte copiée", symbol: "number")
            } label: {
                Label("Copier l'empreinte SHA-256", systemImage: "number").frame(minHeight: 44)
            }
            .font(.footnote.weight(.semibold))
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard(padding: 16)
    }
}

// MARK: - Les fichiers joints

/// Relit chaque document du coffre et montre ceux qui sont perdus ou altérés.
struct DamagedFilesView: View {
    var body: some View {
        DamagedFiles().toolScreen("Fichiers joints")
    }

    /// Le même écran, dans une feuille.
    static func sheet() -> some View { DamagedFiles().toolSheet("Fichiers joints") }
}

private struct DamagedFiles: View {
    @Environment(VaultStore.self) private var vault
    /// `nil` : pas encore relus.
    @State private var damaged: [DamagedEntry]?
    @State private var operation = LongOperation()
    @State private var problem: String?
    @State private var halt: OperationHalt?

    var body: some View {
        ToolScroll {
            if operation.isRunning {
                OperationView(
                    title: "Vérification des fichiers joints",
                    note: "Chaque document est déchiffré et comparé à son empreinte. Restez sur cet écran\u{A0}: le coffre est occupé.",
                    operation: operation
                )
                .forgeCard()
            } else if let damaged {
                result(damaged)
            } else {
                VStack(alignment: .leading, spacing: 14) {
                    Label("Relire tous les documents", systemImage: "stethoscope").font(.headline)
                    Text("Un fichier abîmé ne se voit qu'en le lisant. La vérification ne change rien, et peut durer avec de gros fichiers.")
                        .font(.subheadline)
                        .foregroundStyle(Color.textSecondary)
                    if let halt { HaltLine(halt.message("La vérification", "Elle ne dit rien de vos fichiers\u{A0}: recommencez.")) }
                    if let problem { ErrorLine(message: problem) }
                    Button(action: run) { Label("Vérifier", systemImage: "play.fill") }.buttonStyle(EmberButtonStyle())
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .forgeCard()
            }
        }
        // Le coffre ne ferait rien d'autre avant la fin.
        .onDisappear(perform: operation.stop)
    }

    @ViewBuilder
    private func result(_ damaged: [DamagedEntry]) -> some View {
        if damaged.isEmpty {
            VStack(spacing: 14) {
                AnimatedCheck(checked: true, size: 64).padding(.top, 6).accessibilityHidden(true)
                Text("Tous les fichiers joints sont bons").font(.title3.weight(.bold)).multilineTextAlignment(.center)
            }
            .frame(maxWidth: .infinity)
            .forgeCard()
        } else {
            RemarkLine(
                "Restaurez une sauvegarde qui contient ces fichiers\u{A0}: «\u{A0}Réunir\u{A0}» les remet en place. Sinon, ajoutez-les de nouveau, ou supprimez l'entrée.",
                symbol: "lifepreserver.fill"
            )
            CardGrid { ForEach(damaged) { DamagedCard(entry: $0) } }
        }
        Button(action: run) { Label("Vérifier de nouveau", systemImage: "arrow.clockwise").wideLabel() }
            .buttonStyle(.bordered)
            .tint(.ember)
    }

    private func run() {
        (problem, halt) = (nil, nil)
        Task {
            do {
                damaged = try await operation.run { trackers in
                    try await vault.keepingOpen { try await vault.read { try $0.damagedEntries(tracker: trackers[0]) } }
                }
            } catch {
                (damaged, halt) = (nil, OperationHalt(error))
                problem = halt == nil ? error.localizedDescription : nil
            }
        }
    }
}

/// Un fichier abîmé, et les entrées qui le citent.
struct DamagedCard: View {
    let entry: DamagedEntry

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label(entry.isMissing ? "Fichier disparu" : "Fichier altéré", systemImage: "doc.badge.ellipsis")
                .font(.headline)
                .foregroundStyle(Color.danger)
            if entry.items.isEmpty {
                Text("Seule une version passée le citait.").font(.subheadline).foregroundStyle(Color.textSecondary)
            }
            ForEach(entry.items) { item in
                NavigationLink {
                    VaultDetailView(id: item.id)
                } label: {
                    Label(item.title.isEmpty ? "Sans titre" : item.title, systemImage: item.kind.symbol)
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .contentShape(Rectangle())
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard(padding: 16)
    }
}
