import SwiftUI

/// Les identifiants retrouvés sans leur coffre : les reprendre, plus tard, ou les effacer. Puis ce que la
/// reprise a donné. Rien n'est nommé ici.
///
/// Se montre par-dessus l'app à la première ouverture, ou dans une feuille depuis « Coffres mis de côté ».
struct LeftCopyView: View {
    private enum Work { case taking, erasing }

    let copy: LeftCopy
    /// Ce que dit le bouton qui ne reprend rien.
    var laterTitle = "Plus tard"
    let onLater: () -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var home: UUID?
    /// Ce qui est en cours : un seul geste à la fois.
    @State private var work: Work?
    @State private var isConfirming = false
    @State private var problem: String?

    var body: some View {
        ScrollView {
            VStack(spacing: 20) {
                Image(systemName: "key.viewfinder")
                    .font(.system(size: 60, weight: .bold))
                    .foregroundStyle(Theme.ember)
                    .accessibilityHidden(true)
                Text(copy.headline)
                    .font(.title2.weight(.bold))
                    .foregroundStyle(Color.textPrimary)
                    .multilineTextAlignment(.center)
                    .accessibilityAddTraits(.isHeader)
                Text(copy.isReinstall
                    ? "Le coffre est parti avec l'app, mais le trousseau de cet appareil gardait ceux du remplissage automatique. Vous pouvez les reprendre dans ce coffre."
                    : "L'ancien coffre a été remplacé, mais le trousseau de cet appareil gardait ses identifiants pour le remplissage automatique. Vous pouvez les reprendre dans ce coffre.")
                    .font(.subheadline)
                    .foregroundStyle(Color.textSecondary)
                    .multilineTextAlignment(.center)
                VStack(alignment: .leading, spacing: 12) {
                    RemarkLine("Rien n'est remplacé sans être gardé\u{A0}: ce qui diffère va dans l'historique de l'entrée, et rien n'est doublé.", symbol: "clock.arrow.circlepath")
                    RemarkLine(CopyReport.missing)
                    VaultPicker(title: "Ranger les nouveaux dans", isInCard: true, selection: $home)
                }
                .forgeCard()
                if let problem { ErrorLine(message: problem).forgeCard() }
                choices
            }
            .padding(24)
            .padding(.top, 16)
            .forgeColumn()
        }
        .background(ForgeBackground(intensity: 0.8))
        .interactiveDismissDisabled(work != nil)
        .confirmationDialog(
            "Effacer ces identifiants pour de bon\u{202F}?", isPresented: $isConfirming, titleVisibility: .visible
        ) {
            Button("Effacer définitivement", role: .destructive, action: erase)
        } message: {
            // Cette copie a pu être reprise un autre jour : rien ici ne le dit.
            Text("Ceux qui ne sont ni dans votre coffre, ni dans iCloud, ni dans une sauvegarde, ni dans un autre gestionnaire seront perdus. Votre coffre actuel ne change pas.")
        }
    }

    private var choices: some View {
        VStack(spacing: 12) {
            Button(action: take) {
                if work == .taking {
                    ProgressView().accessibilityLabel("Reprise en cours").frame(maxWidth: .infinity)
                } else {
                    Label("Reprendre", systemImage: BiometricAuth.symbol).frame(maxWidth: .infinity)
                }
            }
            .buttonStyle(EmberButtonStyle())
            .accessibilityHint("Demande de vous authentifier")
            Button(action: onLater) { Text(laterTitle).wideLabel() }
                .buttonStyle(.bordered)
                .tint(.ember)
            if !copy.hasDatabase {
                Button(role: .destructive) { isConfirming = true } label: {
                    if work == .erasing {
                        ProgressView().accessibilityLabel("Effacement en cours").wideLabel()
                    } else {
                        Text("Effacer ces identifiants").wideLabel()
                    }
                }
                .buttonStyle(.bordered)
                .tint(.danger)
            }
            ForgeNote("Tant que vous ne les effacez pas, ils restent dans Outils, Récupération, «\u{A0}Coffres mis de côté\u{A0}».")
        }
        .disabled(work != nil)
    }

    private func take() {
        guard work == nil else { return }
        let (id, home) = (copy.id, home)
        (work, problem) = (.taking, nil)
        Task {
            defer { work = nil }
            do {
                let report = try await vault.importCopy(id, into: home)
                if report.isComplete { Haptics.success() } else { Haptics.warning() }
            } catch VaultStoreError.authenticationRefused {
                // Rien n'a changé.
            } catch {
                Haptics.warning()
                problem = error.localizedDescription
            }
        }
    }

    private func erase() {
        guard work == nil else { return }
        let id = copy.id
        (work, problem) = (.erasing, nil)
        Task {
            defer { work = nil }
            guard await vault.authorize(.delete, reason: "Effacez ces identifiants") else { return }
            do {
                try await vault.eraseCopy(id)
                Haptics.warning()
                toasts.show("Identifiants effacés", symbol: "trash.fill")
                onLater()
            } catch {
                Haptics.warning()
                problem = error.localizedDescription
            }
        }
    }
}

/// Ce que la reprise a donné : repris, déjà là, différents, non repris. Et ce que la copie n'avait pas.
struct CopyReportView: View {
    let report: CopyReport
    let onDone: () -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    /// Les titres des entrées différentes, coffre ouvert seulement.
    @State private var titles: [String] = []
    @State private var isConfirming = false
    @State private var isErasing = false
    @State private var problem: String?

    var body: some View {
        ScrollView {
            VStack(spacing: 20) {
                Image(systemName: report.isComplete ? "checkmark.seal.fill" : "exclamationmark.triangle.fill")
                    .font(.system(size: 64, weight: .bold))
                    .foregroundStyle(report.isComplete ? Color.success : Color.warning)
                    .accessibilityHidden(true)
                Text(report.headline)
                    .font(.title2.weight(.bold))
                    .foregroundStyle(Color.textPrimary)
                    .multilineTextAlignment(.center)
                    .accessibilityAddTraits(.isHeader)
                if !report.verified {
                    RemarkLine.warning("La relecture n'a pas tout retrouvé. L'ancienne copie est gardée\u{A0}: reprenez-la de nouveau depuis «\u{A0}Coffres mis de côté\u{A0}».")
                        .forgeCard()
                }
                if !report.lines.isEmpty {
                    VStack(alignment: .leading, spacing: 12) {
                        ForEach(report.lines, id: \.text) { line in
                            Label {
                                Text(line.text).foregroundStyle(Color.textPrimary)
                            } icon: {
                                Image(systemName: line.symbol).foregroundStyle(color(line.tone))
                            }
                            .font(.subheadline)
                        }
                        NameList(title: "Entrées différentes", names: vault.isOpen ? titles : [], symbol: "clock.arrow.circlepath", tint: .gold)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .forgeCard()
                }
                VStack(alignment: .leading, spacing: 12) {
                    SectionTitle(title: "Ce qui n'y était pas", symbol: "info.circle.fill")
                    ForgeNote(CopyReport.missing)
                }
                .forgeCard()
                if let problem { ErrorLine(message: problem).forgeCard() }
                VStack(spacing: 12) {
                    Button("Continuer", action: onDone).buttonStyle(EmberButtonStyle())
                    if report.canErase {
                        Button(role: .destructive) { isConfirming = true } label: {
                            if isErasing {
                                ProgressView().accessibilityLabel("Effacement en cours").wideLabel()
                            } else {
                                Text("Effacer l'ancienne copie").wideLabel()
                            }
                        }
                        .buttonStyle(.bordered)
                        .tint(.danger)
                        ForgeNote("Tout ce qu'elle contenait est dans votre coffre, et a été relu. La garder ne gêne rien\u{A0}: elle reste dans «\u{A0}Coffres mis de côté\u{A0}».")
                    } else {
                        ForgeNote("L'ancienne copie est gardée dans «\u{A0}Coffres mis de côté\u{A0}».")
                    }
                }
                .disabled(isErasing)
            }
            .padding(24)
            .padding(.top, 16)
            .forgeColumn()
        }
        .background(ForgeBackground(intensity: 0.8))
        .confirmationDialog(
            "Effacer l'ancienne copie\u{202F}?", isPresented: $isConfirming, titleVisibility: .visible
        ) {
            Button("Effacer définitivement", role: .destructive, action: erase)
        } message: {
            Text("Elle sera effacée de cet appareil, sans retour possible. Ce qui a été repris reste dans votre coffre.")
        }
        .task(id: vault.isOpen) {
            let ids = report.conflicts
            // Ce compte rendu reste au-dessus du coffre verrouillé : il n'en nomme alors plus rien.
            guard !ids.isEmpty, vault.isOpen else { return titles = [] }
            titles = (try? await vault.read { session in
                ids.compactMap { try? session.itemSummary(id: $0).title }
            }) ?? []
        }
    }

    private func color(_ tone: CopyReport.Line.Tone) -> Color {
        switch tone {
        case .good: .success
        case .plain: .gold
        case .bad: .warning
        }
    }

    private func erase() {
        guard !isErasing else { return }
        let id = report.id
        (isErasing, problem) = (true, nil)
        Task {
            defer { isErasing = false }
            guard await vault.authorize(.delete, reason: "Effacez l'ancienne copie") else { return }
            do {
                try await vault.eraseCopy(id)
                Haptics.success()
                toasts.show("Ancienne copie effacée", symbol: "trash.fill")
                onDone()
            } catch {
                Haptics.warning()
                problem = error.localizedDescription
            }
        }
    }
}
