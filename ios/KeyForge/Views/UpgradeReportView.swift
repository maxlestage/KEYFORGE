import SwiftUI

/// Le compte rendu de la mise à jour depuis KeyForge 1 : ce qui a été repris, et s'il a été relu.
struct UpgradeReportView: View {
    let report: MigrationReport
    let onDone: () -> Void
    @Environment(VaultStore.self) private var vault
    /// Les titres des entrées remarquées.
    @State private var titles: [UUID: String] = [:]

    private var lines: [(symbol: String, text: String)] {
        var lines: [(String, String)] = []
        if report.readCloud > 0 { lines.append(("icloud.fill", "La copie d'iCloud a été réunie avec celle de cet appareil.")) }
        if report.identity != nil { lines.append(("atom", "Votre identité post-quantique est reprise.")) }
        if report.settings { lines.append(("gearshape.fill", "Vos réglages sont repris.")) }
        if report.history > 0 {
            lines.append(("clock.arrow.circlepath", counted(report.history, "version plus ancienne gardée", "versions plus anciennes gardées") + " dans l'historique."))
        }
        if report.trashed > 0 {
            lines.append(("trash.fill", counted(report.trashed, "entrée supprimée dans KeyForge 1, mise", "entrées supprimées dans KeyForge 1, mises") + " à la corbeille."))
        }
        if report.deleted > 0 {
            lines.append(("minus.circle.fill", counted(report.deleted, "entrée supprimée dans KeyForge 1, non reprise.", "entrées supprimées dans KeyForge 1, non reprises.")))
        }
        return lines
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 20) {
                Image(systemName: report.verified ? "checkmark.seal.fill" : "exclamationmark.triangle.fill")
                    .font(.system(size: 64, weight: .bold))
                    .foregroundStyle(report.verified ? Color.success : Color.warning)
                    .accessibilityHidden(true)
                Text(report.headline)
                    .font(.title2.weight(.bold))
                    .multilineTextAlignment(.center)
                    .accessibilityAddTraits(.isHeader)
                Text(report.verified
                    ? "L'ancien coffre s'effacera à une prochaine ouverture, après une nouvelle vérification."
                    : "Toutes les entrées n'ont pas été retrouvées à la relecture. L'ancien coffre est gardé, et KeyForge recommencera à la prochaine ouverture.")
                    .font(.subheadline)
                    .foregroundStyle(Color.textSecondary)
                    .multilineTextAlignment(.center)
                if !lines.isEmpty {
                    VStack(alignment: .leading, spacing: 12) {
                        ForEach(lines, id: \.text) { line in
                            Label(line.text, systemImage: line.symbol).font(.subheadline)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .forgeCard()
                }
                if !report.notices.isEmpty {
                    VStack(alignment: .leading, spacing: 12) {
                        SectionTitle(title: "À savoir", symbol: "info.circle.fill")
                        ForEach(Array(report.notices.enumerated()), id: \.offset) { _, notice in
                            VStack(alignment: .leading, spacing: 2) {
                                if let title = titles[notice.item] { Text(title).font(.subheadline.weight(.semibold)) }
                                Text(notice.message).font(.footnote).foregroundStyle(Color.textSecondary)
                            }
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .forgeCard()
                }
                Button("Continuer", action: onDone)
                    .buttonStyle(EmberButtonStyle())
            }
            .padding(24)
            .padding(.top, 32)
            .forgeColumn()
        }
        .background(ForgeBackground(intensity: 0.8))
        .task(id: vault.isOpen) {
            let ids = report.notices.map(\.item)
            // Ce compte rendu reste au-dessus du coffre verrouillé : il n'en dit alors plus rien.
            guard !ids.isEmpty, vault.isOpen else { return titles = [:] }
            titles = (try? await vault.read { session in
                ids.reduce(into: [:]) { $0[$1] = try? session.itemSummary(id: $1).title }
            }) ?? [:]
        }
    }
}

extension MigrationReport {
    /// « 48 entrées reprises et vérifiées ».
    var headline: String {
        let count = created + updated + unchanged
        guard count > 0 else { return "Votre coffre est à jour" }
        return counted(count, "entrée reprise", "entrées reprises") + (verified ? (count > 1 ? " et vérifiées" : " et vérifiée") : "")
    }
}
