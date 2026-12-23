import SwiftUI

/// Exporter les entrées en clair, en CSV ou en JSON : l'avertissement d'abord, le fichier ensuite, puis son
/// effacement. Une feuille complète.
struct PlaintextExportView: View {
    var body: some View {
        PlaintextExporter().toolSheet("Exporter en clair")
    }
}

private struct PlaintextExporter: View {
    @Environment(VaultStore.self) private var vault
    @State private var format = PlaintextFormat.csv
    /// `nil` : tous les coffres.
    @State private var home: UUID?
    @State private var includesAll = false
    @State private var isConfirming = false
    @State private var isWorking = false
    @State private var export: PlaintextExport?
    @State private var presence = ScreenPresence()
    @State private var problem: String?

    var body: some View {
        ToolScroll {
            if let export {
                PlaintextFileCard(
                    file: export.path, contents: counted(export.count, "entrée", "entrées"), remarks: export.remarks
                ) { self.export = nil }
            } else {
                warning
                options
            }
        }
        .interactiveDismissDisabled(isWorking)
        .tracksPresence(presence)
        .confirmationDialog("Écrire vos secrets en clair\u{202F}?", isPresented: $isConfirming, titleVisibility: .visible) {
            Button("Exporter sans protection", role: .destructive, action: run)
        } message: {
            Text("Quiconque obtient ce fichier lit tous vos mots de passe, sans phrase ni code.")
        }
    }

    private var warning: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label("Ce fichier n'est pas protégé", systemImage: "exclamationmark.octagon.fill")
                .font(.headline)
                .foregroundStyle(Color.danger)
            Text("Mots de passe, codes et notes y sont écrits en toutes lettres. Ne l'envoyez pas, ne le laissez pas dans un dossier partagé, et supprimez-le dès qu'il a servi.")
                .font(.subheadline)
            RemarkLine("Pour garder une copie de votre coffre, faites plutôt une sauvegarde\u{A0}: elle est chiffrée, et plus complète.", symbol: "lock.doc.fill", color: .success)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
        .overlay(
            RoundedRectangle(cornerRadius: Theme.corner, style: .continuous).strokeBorder(Color.danger.opacity(0.5))
        )
    }

    private var options: some View {
        VStack(alignment: .leading, spacing: 16) {
            Picker("Format", selection: $format) {
                ForEach(PlaintextFormat.allCases, id: \.self) { Text($0.title).tag($0) }
            }
            .pickerStyle(.segmented)
            Text(format.detail).font(.footnote).foregroundStyle(Color.textSecondary)
            if vault.vaults.count > 1 {
                AdaptiveRow {
                    Text("Coffre").font(.subheadline.weight(.medium))
                    Picker("Coffre", selection: $home) {
                        Text("Tous les coffres").tag(UUID?.none)
                        ForEach(vault.vaults) { Text($0.details.name).tag(Optional($0.id)) }
                    }
                    .pickerStyle(.menu)
                    .frame(maxWidth: .infinity, minHeight: 44, alignment: .trailing)
                }
            }
            OptionToggle(
                title: "Archives et corbeille", detail: "Coupé, seules les entrées en usage sont écrites.", isOn: $includesAll
            )
            if let problem { ErrorLine(message: problem) }
            Button { isConfirming = true } label: { Label("Exporter en clair", systemImage: "lock.open.fill").wideLabel() }
                .buttonStyle(.bordered)
                .tint(.danger)
                .disabled(isWorking)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
    }

    private func run() {
        let format = format, filter = ItemFilter(state: includesAll ? .all : .active, vault: home)
        (problem, isWorking) = (nil, true)
        Task {
            defer { isWorking = false }
            guard await vault.authorize(.export, reason: "Exportez votre coffre en clair") else { return }
            do {
                export = try await vault.writeCopy(for: presence) { try $0.exportPlaintext(format: format, filter: filter) }
                Haptics.warning()
            } catch {
                Haptics.warning()
                problem = error.localizedDescription
            }
        }
    }
}
