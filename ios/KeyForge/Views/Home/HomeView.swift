import SwiftUI

/// L'accueil : le score et la première chose à corriger, la sauvegarde, les échéances, iCloud, l'activité
/// récente et des accès rapides. Coffre fermé, il ne dit rien de ce qu'il contient.
struct HomeView: View {
    /// Ouvre ce qui n'est pas une page de cette pile : onglets et feuilles.
    let open: (ControlRoute) -> Void
    @Environment(VaultStore.self) private var vault

    /// Un coffre simplement fermé garde l'accueil ; à créer, à reprendre ou en panne, il a son écran.
    private var showsLockedHome: Bool {
        !vault.showsContent && vault.phase != .working(.upgrading)
            && vault.status?.state.isPlainlyClosed == true
    }

    var body: some View {
        ControlStack(open: open) { follow in
            Group {
                if showsLockedHome {
                    LockedHome(open: follow)
                } else {
                    VaultGate { OpenHome(open: follow) }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ForgeBackground(intensity: 0.6))
            .navigationTitle("Accueil")
        }
    }
}

// MARK: - Coffre ouvert

private struct OpenHome: View {
    let open: (ControlRoute) -> Void
    @Environment(VaultStore.self) private var vault
    /// `nil` : pas encore lu.
    @State private var digest: HomeDigest?
    @State private var security: SecurityDigest?
    @State private var problem: String?
    @State private var attempt = 0

    private struct Version: Equatable {
        var revision: Int
        var isOpen: Bool
        var attempt: Int
    }

    var body: some View {
        Group {
            if let digest {
                page(digest)
            } else if let problem {
                ControlPage { ControlProblem(message: problem) { attempt += 1 } } side: {}
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) { LockButton() }
        }
        .task(id: Version(revision: vault.revision, isOpen: vault.isOpen, attempt: attempt)) { await load() }
    }

    private func page(_ digest: HomeDigest) -> some View {
        ControlPage {
            if let problem { ControlProblem(message: problem) { attempt += 1 } }
            if digest.isEmpty {
                EmptyHomeCard(open: open)
            } else {
                ScoreCard(security: security, open: open)
                BackupCard(
                    standing: security.map {
                        BackupStanding(
                            last: digest.overview.lastBackup, findings: $0.report.findings, isSynced: vault.status?.sync.mode == .on
                        )
                    },
                    open: open
                )
            }
            NoticesCard(open: open)
            if !digest.overview.deadlines.isEmpty {
                DeadlinesCard(deadlines: digest.overview.deadlines, open: open)
            }
            BrocolisCard(standing: digest.brocolis) { open(.tool(.sharing)) }
        } side: {
            QuickAccess(routes: [.newItem(.login), .generator, .codes, .share, .privacy, .crypto], open: open)
            CloudCard(open: open)
            if !digest.isEmpty { ContentCard(digest: digest, open: open) }
            ActivityCard(digest: digest, open: open)
        }
    }

    private func load() async {
        guard vault.isOpen else { return }
        do {
            let digest = try await vault.read { try $0.homeDigest() }
            guard !Task.isCancelled else { return }
            self.digest = digest
            // Relire chaque mot de passe prend un instant de plus : le reste n'attend pas.
            let security = try await vault.read { try $0.securityDigest() }
            guard !Task.isCancelled else { return }
            (self.security, problem) = (security, nil)
        } catch {
            if vault.isOpen, !Task.isCancelled { problem = error.localizedDescription }
        }
    }
}

// MARK: - Cartes

/// Le score, et la première chose à corriger.
private struct ScoreCard: View {
    let security: SecurityDigest?
    let open: (ControlRoute) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            SectionTitle(title: "Sécurité", symbol: "shield.lefthalf.filled")
            if let security {
                if let score = security.report.score {
                    AdaptiveRow(spacing: 18) {
                        ScoreRing(score: score)
                        VStack(alignment: .leading, spacing: 4) {
                            Text(score.verdict).font(.title3.weight(.bold)).foregroundStyle(Color.textPrimary)
                            Text(summary(security))
                                .font(.subheadline)
                                .foregroundStyle(Color.textSecondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .accessibilityElement(children: .combine)
                }
                if let fix = security.firstFix {
                    ControlDivider()
                    ControlLabel(
                        title: fix.title, detail: fix.detail, symbol: fix.kind.symbol, color: fix.severity.color
                    )
                    .accessibilityElement(children: .combine)
                    Button(fix.action) { open(fix.route) }.buttonStyle(EmberButtonStyle())
                }
                Button { open(.security) } label: { Text("Voir le détail").wideLabel() }
                    .buttonStyle(.bordered)
                    .tint(.ember)
            } else {
                ProgressView().frame(maxWidth: .infinity, minHeight: 120)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
        .entrance()
    }

    private func summary(_ security: SecurityDigest) -> String {
        let toFix = security.groups.filter { $0.id.severity != .advice }.reduce(0) { $0 + $1.clusters.count }
        guard toFix > 0 else { return "Rien à corriger parmi ce que KeyForge sait vérifier hors ligne." }
        return "\(counted(toFix, "constat", "constats")) à traiter. Chaque point perdu est expliqué."
    }
}

private struct BackupCard: View {
    /// `nil` : l'audit n'est pas fini.
    let standing: BackupStanding?
    let open: (ControlRoute) -> Void

    var body: some View {
        ForgeSection(title: "Sauvegarde", symbol: "externaldrive.fill") {
            if let standing {
                BackupStandingLabel(standing: standing)
                switch standing.need {
                case .none:
                    EmptyView()
                case .unverified:
                    action("Vérifier la sauvegarde", "checkmark.shield.fill", .verifyBackup)
                case .missing, .stale, .outdated:
                    action("Sauvegarder maintenant", "lock.doc.fill", .backUp)
                }
            } else {
                ProgressView().frame(maxWidth: .infinity, minHeight: 44)
            }
        }
        .entrance(delay: 0.04)
    }

    private func action(_ title: String, _ symbol: String, _ route: ControlRoute) -> some View {
        Button { open(route) } label: { Label(title, systemImage: symbol).wideLabel() }
            .buttonStyle(.bordered)
            .tint(.ember)
    }
}

/// Ce qui a expiré ou expire dans les trente jours.
private struct DeadlinesCard: View {
    let deadlines: [Deadline]
    let open: (ControlRoute) -> Void
    @State private var showsAll = false

    private static let few = 4

    var body: some View {
        ForgeSection(title: "Échéances", symbol: "calendar") {
            ForEach(Array(deadlines.prefix(showsAll ? deadlines.count : Self.few).enumerated()), id: \.offset) { index, deadline in
                if index > 0 { ControlDivider() }
                let isPast = deadline.at <= Date()
                ControlRow(
                    title: deadline.title.isEmpty ? "Sans titre" : deadline.title,
                    detail: "\(isPast ? "Expiré" : "Expire") \(deadline.at.relativeDay())",
                    symbol: isPast ? "calendar.badge.exclamationmark" : "calendar",
                    color: isPast ? .danger : .warning
                ) { open(route(deadline.subject)) }
            }
            if deadlines.count > Self.few {
                Button {
                    withAnimation(.snappy) { showsAll.toggle() }
                } label: {
                    Text(showsAll ? "Réduire" : "Voir les \(deadlines.count) échéances").linkLabel()
                }
            }
        }
        .entrance(delay: 0.08)
    }

    private func route(_ subject: SecuritySubject) -> ControlRoute {
        switch subject {
        case .item(let id): .item(id)
        case .identity(let id): .identity(id)
        case .contact(let id): .contact(id)
        case .backup: .verifyBackup
        }
    }
}

/// Où en est le partage chiffré. Chaque ligne ouvre Partage.
private struct BrocolisCard: View {
    let standing: BrocolisStanding
    let open: () -> Void

    var body: some View {
        ForgeSection(title: "Brocolis", symbol: "atom") {
            ForEach(Array(standing.lines.enumerated()), id: \.offset) { index, line in
                if index > 0 { ControlDivider() }
                ControlRow(
                    title: line.title, detail: line.detail, symbol: line.symbol,
                    color: line.needsCare ? .warning : standing.identity == nil ? .ember : .success, action: open
                )
            }
            ForgeNote("KeyForge ne se connecte à rien\u{A0}: vous transmettez vous-même ces messages.")
        }
        .entrance(delay: 0.1)
    }
}

/// Ce que l'app n'a pas su faire d'elle-même. Absente quand tout va bien.
private struct NoticesCard: View {
    let open: (ControlRoute) -> Void
    @Environment(VaultStore.self) private var vault

    private var notices: [(symbol: String, title: String, detail: String, route: ControlRoute)] {
        var notices: [(String, String, String, ControlRoute)] = []
        if let problem = vault.protectionProblem {
            notices.append(("cpu.fill", "Les clés ne sont pas dans la Secure Enclave", problem, .crypto))
        }
        if let problem = vault.autofillProblem {
            notices.append(("rectangle.and.pencil.and.ellipsis", "Remplissage automatique en retard", problem, .autofill))
        }
        if vault.unreadableDeposits > 0 {
            let isOne = vault.unreadableDeposits == 1
            notices.append((
                "tray.full.fill",
                counted(vault.unreadableDeposits, "enregistrement illisible venu", "enregistrements illisibles venus") + " de Safari ou d'une app",
                "KeyForge \(isOne ? "le" : "les") garde et réessaiera.", .autofill
            ))
        }
        return notices
    }

    var body: some View {
        let notices = notices
        if !notices.isEmpty {
            ForgeSection(title: "À savoir", symbol: "info.circle.fill") {
                ForEach(Array(notices.enumerated()), id: \.offset) { index, notice in
                    if index > 0 { ControlDivider() }
                    ControlRow(title: notice.title, detail: notice.detail, symbol: notice.symbol, color: .warning) {
                        open(notice.route)
                    }
                }
            }
        }
    }
}

private struct ContentCard: View {
    let digest: HomeDigest
    let open: (ControlRoute) -> Void

    var body: some View {
        ForgeSection(title: "Contenu", symbol: "tray.full.fill") {
            ControlRow(title: counted(digest.active, "entrée", "entrées"), detail: kinds, symbol: "lock.shield.fill") {
                open(.vault)
            }
            if digest.overview.trashed > 0 {
                ControlDivider()
                ControlRow(
                    title: "\(counted(digest.overview.trashed, "entrée", "entrées")) à la corbeille",
                    detail: "Chacune s'efface trente jours après sa suppression.", symbol: "trash.fill", color: .textSecondary
                ) { open(.trash) }
            }
        }
        .entrance(delay: 0.1)
    }

    private var kinds: String {
        let kinds = digest.overview.items.sorted { $0.count > $1.count }
            .map { "\($0.kind.label)\u{A0}: \($0.count.formatted())" }
        let vaults = digest.overview.vaults > 1 ? ["\(digest.overview.vaults)\u{A0}coffres"] : []
        return (kinds + vaults).joined(separator: " · ")
    }
}

private struct ActivityCard: View {
    let digest: HomeDigest
    let open: (ControlRoute) -> Void

    var body: some View {
        ForgeSection(title: "Activité récente", symbol: "clock.arrow.circlepath") {
            ForEach(Array(digest.overview.recent.enumerated()), id: \.element.id) { index, entry in
                if index > 0 { ControlDivider() }
                JournalRow(entry: entry, names: digest.names, showsDay: true, open: open)
            }
            Button { open(.journal) } label: { Text("Ouvrir le journal").wideLabel() }
                .buttonStyle(.bordered)
                .tint(.ember)
        }
        .entrance(delay: 0.12)
    }
}

/// L'état de la synchronisation, connu même coffre fermé.
struct CloudCard: View {
    let open: (ControlRoute) -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var isSyncing = false

    private var sync: SyncStatus { vault.status?.sync ?? SyncStatus() }

    var body: some View {
        ForgeSection(title: "iCloud", symbol: "icloud.fill") {
            ControlRow(title: sync.title, detail: sync.detail, symbol: sync.symbol, color: color) { open(.sync) }
            if sync.mode == .on, vault.isOpen {
                Button(action: syncNow) {
                    Label(isSyncing ? "Synchronisation…" : "Synchroniser maintenant", systemImage: "arrow.triangle.2.circlepath")
                        .wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.ember)
                .disabled(isSyncing)
            }
        }
        .entrance(delay: 0.06)
    }

    private var color: Color {
        switch sync.mode {
        case .off: .textSecondary
        case .waiting: .gold
        case .on: sync.isIncomplete ? .warning : .success
        }
    }

    private func syncNow() {
        isSyncing = true
        Task {
            defer { isSyncing = false }
            await vault.syncNow()
            // La raison d'un échec s'affiche dans la carte.
            guard sync.problem == nil, vault.isOpen else { return Haptics.warning() }
            Haptics.success()
            toasts.show("Coffre à jour", symbol: "checkmark.icloud.fill")
        }
    }
}

/// Des raccourcis, en tuiles.
struct QuickAccess: View {
    let routes: [ControlRoute]
    let open: (ControlRoute) -> Void
    @ScaledMetric(relativeTo: .caption) private var side: CGFloat = 104

    var body: some View {
        ForgeSection(title: "Accès rapides", symbol: "bolt.fill") {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: min(side, 240)), spacing: 10)], spacing: 10) {
                ForEach(routes, id: \.self) { route in
                    if case .newItem = route {
                        Menu { NewItemButtons { open(.newItem($0, $1)) } } label: { tile(route) }
                    } else {
                        Button { open(route) } label: { tile(route) }.buttonStyle(PressableStyle())
                    }
                }
            }
        }
        .entrance(delay: 0.05)
    }

    private func tile(_ route: ControlRoute) -> some View {
        let (title, symbol) = Self.name(route)
        return VStack(spacing: 8) {
            Image(systemName: symbol)
                .font(.title3.weight(.semibold))
                .foregroundStyle(Theme.ember)
                .accessibilityHidden(true)
            Text(title)
                .font(.caption.weight(.semibold))
                .foregroundStyle(Color.textPrimary)
                .multilineTextAlignment(.center)
        }
        .padding(10)
        .frame(maxWidth: .infinity, minHeight: 76)
        .background(RoundedRectangle(cornerRadius: 16, style: .continuous).fill(Color.surfaceHigh))
        .contentShape(.hoverEffect, RoundedRectangle(cornerRadius: 16, style: .continuous))
        .hoverEffect(.lift)
    }

    private static func name(_ route: ControlRoute) -> (title: String, symbol: String) {
        switch route {
        case .newItem: ("Ajouter", "plus.circle.fill")
        case .generator: ("Générer", "wand.and.stars")
        case .codes: ("Codes", "clock.badge.checkmark.fill")
        case .tool(let tool): (tool.title, tool.symbol)
        case .share: ("Envoyer", "paperplane.fill")
        case .privacy: ("Confidentialité", "hand.raised.fill")
        case .crypto: ("Protections", "cpu.fill")
        case .security: ("Sécurité", "shield.lefthalf.filled")
        case .leaks: ("Fuites", "magnifyingglass")
        case .journal: ("Journal", "list.bullet.rectangle.fill")
        case .vault, .item: ("Coffre", "lock.shield.fill")
        case .trash: ("Corbeille", "trash.fill")
        case .identity: ("Identités", "person.text.rectangle.fill")
        case .contact: ("Contacts", "person.2.fill")
        case .backUp: ("Sauvegarder", "lock.doc.fill")
        case .verifyBackup: ("Vérifier", "checkmark.shield.fill")
        case .restore: ("Restaurer", "square.and.arrow.down.fill")
        case .sync: ("iCloud", "icloud.fill")
        case .autofill: ("Remplissage", "rectangle.and.pencil.and.ellipsis")
        case .licences: ("Licences", "doc.text.fill")
        case .asideVaults: ("Mis de côté", "archivebox.fill")
        }
    }
}

// MARK: - Coffre vide

private struct EmptyHomeCard: View {
    let open: (ControlRoute) -> Void

    var body: some View {
        VStack(spacing: 16) {
            Image(systemName: "key.viewfinder")
                .font(.system(size: 54, weight: .semibold))
                .foregroundStyle(Theme.ember)
                .accessibilityHidden(true)
            VStack(spacing: 6) {
                Text("Votre coffre est prêt")
                    .font(.title3.weight(.bold))
                    .foregroundStyle(Color.textPrimary)
                    .accessibilityAddTraits(.isHeader)
                Text("Ajoutez un premier identifiant, ou reprenez une sauvegarde. Le score, les échéances et les conseils viendront avec.")
                    .font(.subheadline)
                    .foregroundStyle(Color.textSecondary)
            }
            .multilineTextAlignment(.center)
            Button { open(.newItem(.login)) } label: { Label("Ajouter un identifiant", systemImage: "plus") }
                .buttonStyle(EmberButtonStyle())
            Button { open(.restore) } label: {
                Label("Restaurer une sauvegarde", systemImage: "square.and.arrow.down").wideLabel()
            }
            .buttonStyle(.bordered)
            .tint(.ember)
        }
        .frame(maxWidth: .infinity)
        .forgeCard()
        .entrance()
    }
}

// MARK: - Coffre fermé

/// Rien de ce que le coffre contient n'est dit, pas même un nombre : seulement comment l'ouvrir, ce qui
/// se sait sans lui, et ce qui marche sans lui.
private struct LockedHome: View {
    let open: (ControlRoute) -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(AppSettings.self) private var settings

    private var isBusy: Bool { vault.phase != .closed }

    var body: some View {
        ControlPage {
            VStack(spacing: 16) {
                Image(systemName: "lock.shield.fill")
                    .font(.system(size: 54, weight: .bold))
                    .foregroundStyle(Theme.ember)
                    .accessibilityHidden(true)
                VStack(spacing: 6) {
                    Text("Coffre verrouillé")
                        .font(.title3.weight(.bold))
                        .foregroundStyle(Color.textPrimary)
                        .accessibilityAddTraits(.isHeader)
                    Text("Le score, les échéances et l'activité s'affichent une fois le coffre ouvert.")
                        .font(.subheadline)
                        .foregroundStyle(Color.textSecondary)
                    if let note = vault.status?.state.interruptionNote {
                        Text(note).font(.footnote).foregroundStyle(Color.gold)
                    }
                }
                .multilineTextAlignment(.center)
                UnlockButton(title: asks ? "Déverrouiller avec \(BiometricAuth.label)" : "Ouvrir le coffre", action: unlock)
                    .disabled(isBusy)
            }
            .frame(maxWidth: .infinity)
            .forgeCard()
            .entrance()
        } side: {
            QuickAccess(routes: [.generator, .privacy, .crypto], open: open)
            CloudCard(open: open)
        }
    }

    private var asks: Bool { settings.biometricLock || vault.status?.needsAuthentication == true }

    private func unlock() {
        Haptics.tap(.medium)
        Task {
            if await vault.unlock() { Haptics.success() }
        }
    }
}
