import SwiftUI

/// La sécurité du coffre : le score, chaque point perdu, les constats par gravité, et ce que KeyForge ne
/// peut pas savoir. Chaque constat ouvre ce qu'il faut corriger.
struct GuardView: View {
    let open: (ControlRoute) -> Void

    var body: some View {
        VaultGate(opensAtOnce: true) { GuardReport(open: open) }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ForgeBackground(intensity: 0.5))
            .navigationTitle("Sécurité")
            .navigationBarTitleDisplayMode(.inline)
    }
}

private struct GuardReport: View {
    let open: (ControlRoute) -> Void
    @Environment(VaultStore.self) private var vault
    @State private var digest: SecurityDigest?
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
                WorkingView(title: "Examen du coffre", message: "Tout se calcule sur cet appareil.")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task(id: Version(revision: vault.revision, isOpen: vault.isOpen, attempt: attempt)) { await load() }
    }

    private func load() async {
        guard vault.isOpen else { return }
        do {
            let digest = try await vault.read { try $0.securityDigest() }
            guard !Task.isCancelled else { return }
            (self.digest, problem) = (digest, nil)
        } catch {
            if vault.isOpen, !Task.isCancelled { problem = error.localizedDescription }
        }
    }

    private func page(_ digest: SecurityDigest) -> some View {
        ControlPage {
            if let problem { ControlProblem(message: problem) { attempt += 1 } }
            summary(digest)
            if let score = digest.report.score, !score.deductions.isEmpty { LostPointsCard(score: score) }
            LeaksCard(explanation: digest.report.leaks, hasPasswords: digest.report.passwords > 0) { open(.leaks) }
            BlindSpotsCard()
        } side: {
            let groups = digest.groups
            if groups.isEmpty {
                VStack(spacing: 12) {
                    Image(systemName: "checkmark.shield.fill")
                        .font(.system(size: 48, weight: .bold))
                        .foregroundStyle(Color.success)
                        .accessibilityHidden(true)
                    Text("Rien à corriger")
                        .font(.headline)
                        .foregroundStyle(Color.textPrimary)
                    Text("Parmi ce qui se vérifie hors ligne, KeyForge n'a rien trouvé à redire.")
                        .font(.subheadline)
                        .foregroundStyle(Color.textSecondary)
                }
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
                .forgeCard()
                .accessibilityElement(children: .combine)
            }
            ForEach(severities(groups), id: \.self) { severity in
                SeverityHeader(severity: severity)
                ForEach(groups.filter { $0.id.severity == severity }) { group in
                    FindingCard(group: group, names: digest.names, open: open)
                }
            }
        }
    }

    private func severities(_ groups: [SecurityDigest.Group]) -> [FindingSeverity] {
        FindingSeverity.allCases.sorted { $0.rank > $1.rank }
            .filter { severity in groups.contains { $0.id.severity == severity } }
    }

    private func summary(_ digest: SecurityDigest) -> some View {
        AdaptiveRow(spacing: 18) {
            if let score = digest.report.score { ScoreRing(score: score) }
            VStack(alignment: .leading, spacing: 6) {
                Text(digest.report.score?.verdict ?? "Rien à noter encore")
                    .font(.title2.weight(.bold))
                    .foregroundStyle(Color.textPrimary)
                Text(examined(digest.report))
                    .font(.subheadline)
                    .foregroundStyle(Color.textSecondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .forgeCard()
        .accessibilityElement(children: .combine)
        .entrance()
    }

    private func examined(_ report: SecurityReport) -> String {
        guard report.score != nil else {
            return "Le score viendra avec votre première entrée ou votre première identité."
        }
        let items = counted(report.items, "entrée examinée", "entrées examinées")
        return "\(items), dont \(counted(report.passwords, "mot de passe", "mots de passe")). Archives et corbeille ne comptent pas."
    }
}

// MARK: - Points perdus

/// Le calcul du score, ligne à ligne : 100 moins ces retraits, qui se refont à la main.
private struct LostPointsCard: View {
    let score: SecurityScore

    var body: some View {
        ForgeSection(title: "Points perdus", symbol: "minus.circle.fill") {
            ForEach(Array(score.deductions.enumerated()), id: \.offset) { index, line in
                if index > 0 { ControlDivider() }
                LeadingRow(alignment: .top) {
                    Text("−\(Int(line.points))")
                        .font(.headline.monospacedDigit())
                        .foregroundStyle(line.severity.color)
                        .frame(minWidth: 44, alignment: .leading)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(line.category.label)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(Color.textPrimary)
                        Text(line.explanation)
                            .font(.footnote)
                            .foregroundStyle(Color.textSecondary)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("\(line.category.label), moins \(counted(Int(line.points), "point", "points"))")
                .accessibilityValue(line.explanation)
            }
            ControlDivider()
            Text("100 − \(100 - Int(score.value)) = \(Int(score.value))")
                .font(.subheadline.weight(.bold).monospacedDigit())
                .foregroundStyle(Color.textPrimary)
                .accessibilityLabel("Cent moins \(100 - Int(score.value)) égale \(Int(score.value))")
        }
        .entrance(delay: 0.05)
    }
}

// MARK: - Constats

private struct SeverityHeader: View {
    let severity: FindingSeverity

    var body: some View {
        Label(severity.label, systemImage: "circle.fill")
            .font(.headline)
            .foregroundStyle(severity.color)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.top, 4)
            .accessibilityAddTraits(.isHeader)
    }
}

/// Un type de constat : pourquoi, quoi faire, et chaque élément à corriger.
private struct FindingCard: View {
    let group: SecurityDigest.Group
    let names: [UUID: NamedSubject]
    let open: (ControlRoute) -> Void
    @State private var showsAll = false

    private static let few = 5

    /// Les constats montrés. Un groupe d'entrées qui partagent un mot de passe reste entier.
    private var shown: [[SecuritySubject]] {
        if showsAll || group.count <= Self.few { return group.clusters }
        if group.isShared { return Array(group.clusters.prefix(2)).map { Array($0.prefix(Self.few)) } }
        // Tous les comptes sans second facteur sont dans un seul constat.
        var left = Self.few
        return group.clusters.compactMap { cluster in
            guard left > 0 else { return nil }
            defer { left -= min(left, cluster.count) }
            return Array(cluster.prefix(left))
        }
    }

    private var shownCount: Int { shown.reduce(0) { $0 + $1.count } }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 6) {
                ControlLabel(
                    title: group.title, detail: group.points > 0 ? "−\(counted(group.points, "point", "points"))" : nil,
                    symbol: group.id.kind.symbol, color: group.id.severity.color
                )
                Text(group.advice)
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .accessibilityElement(children: .combine)

            if let remedy = group.id.kind.remedy {
                Button { open(remedy) } label: {
                    Text(remedy == .backUp ? "Sauvegarder maintenant" : "Vérifier la sauvegarde").wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.ember)
                if group.id.kind == .backupOutdated { changes }
            } else {
                ForEach(Array(shown.enumerated()), id: \.offset) { _, cluster in
                    if group.isShared {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(shared)
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(Color.textSecondary)
                            rows(cluster)
                        }
                        .padding(12)
                        .background(RoundedRectangle(cornerRadius: 16, style: .continuous).fill(Color.surfaceHigh))
                    } else {
                        rows(cluster)
                    }
                }
            }
            if canExpand { expand }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
    }

    private var canExpand: Bool {
        group.id.kind.remedy == nil && (showsAll || shownCount < group.count) && group.count > Self.few
    }

    private var expand: some View {
        Button {
            withAnimation(.snappy) { showsAll.toggle() }
        } label: {
            Text(showsAll ? "Réduire" : "Tout afficher (\(group.count))").linkLabel()
        }
    }

    /// Ce que la dernière sauvegarde ne contient pas : à lire, sans rien à y corriger.
    private var changes: some View {
        let known = group.clusters.joined().compactMap { names[$0.id]?.name }
        let more = known.count > Self.few ? " et \(counted(known.count - Self.few, "autre", "autres"))" : ""
        return Text(known.prefix(Self.few).map { "«\u{A0}\($0)\u{A0}»" }.joined(separator: ", ") + more)
            .font(.footnote)
            .foregroundStyle(Color.textSecondary)
    }

    /// Ce que les entrées d'un groupe ont en commun.
    private var shared: String {
        switch group.id.kind {
        case .sharedSecret: "La même valeur"
        case .similarPassword: "Mots de passe presque identiques"
        default: "Le même mot de passe"
        }
    }

    private func rows(_ subjects: [SecuritySubject]) -> some View {
        ForEach(Array(subjects.enumerated()), id: \.offset) { index, subject in
            let named = names[subject.id]
            if index > 0 { ControlDivider() }
            ControlRow(
                title: named?.name ?? "Élément introuvable", detail: named?.detail, symbol: symbol(subject),
                action: named?.route.map { route in { open(route) } }
            )
        }
    }

    private func symbol(_ subject: SecuritySubject) -> String {
        switch subject {
        case .item: "key.fill"
        case .identity: "person.text.rectangle.fill"
        case .contact: "person.crop.circle.fill"
        case .backup: "externaldrive.fill"
        }
    }
}

// MARK: - Ce qui ne se sait pas

private struct LeaksCard: View {
    let explanation: String
    let hasPasswords: Bool
    let compare: () -> Void

    var body: some View {
        ForgeSection(title: "Fuites connues", symbol: "wifi.slash") {
            Text(explanation)
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
            if hasPasswords {
                Button(action: compare) {
                    Label("Comparer à une liste", systemImage: "doc.text.magnifyingglass").wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.ember)
            }
        }
        .entrance(delay: 0.08)
    }
}

/// Les limites de l'audit, dites avant qu'on ne se fie trop au score.
private struct BlindSpotsCard: View {
    private static let spots = [
        "Si un site a laissé fuir votre mot de passe.",
        "Si un site propose la validation en deux étapes ou les passkeys.",
        "Si le mot de passe rangé ici est bien celui du site.",
        "Si vous vous servez d'un même mot de passe ailleurs, hors de KeyForge.",
        "Ce que valent les secrets écrits dans une note ou un champ libre\u{A0}: ils ne sont pas examinés.",
    ]

    var body: some View {
        ForgeSection(title: "Ce que KeyForge ne peut pas savoir", symbol: "eye.slash.fill") {
            ForEach(Self.spots, id: \.self) { spot in
                Label {
                    Text(spot)
                        .foregroundStyle(Color.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                } icon: {
                    Image(systemName: "questionmark.circle").foregroundStyle(Color.violet)
                }
                .font(.footnote)
            }
            Text("KeyForge ne se connecte à rien\u{A0}: un score de 100 veut dire qu'aucun défaut visible d'ici n'a été trouvé.")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(Color.textPrimary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .entrance(delay: 0.1)
    }
}
