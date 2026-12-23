import SwiftUI

/// Relire une sauvegarde en entier, sans rien écrire dans le coffre : est-elle bonne, et que contient-elle ?
/// Une feuille complète.
struct VerifyBackupView: View {
    var body: some View {
        VerifyBackup().toolSheet("Vérifier une sauvegarde")
    }
}

private struct VerifyBackup: View {
    private struct Found {
        var preview: BackupPreview
        var isKnown: Bool
    }

    @Environment(VaultStore.self) private var vault
    @State private var isPicking = false
    @State private var file: PickedFile?
    @State private var info: BackupInfo?
    @State private var phrase: SecretString = ""
    @State private var reveals = false
    @State private var operation = LongOperation()
    @State private var found: Found?
    @State private var problem: String?
    /// La dernière vérification n'est pas allée à son terme.
    @State private var halt: OperationHalt?
    /// Le fichier est en cause, et pas la saisie : à refaire.
    @State private var isBad = false

    var body: some View {
        ToolScroll {
            if operation.isRunning {
                OperationView(
                    title: "Vérification", note: "Le fichier est déchiffré et contrôlé en entier. Votre coffre ne change pas.",
                    operation: operation
                )
                .forgeCard()
            } else if let found {
                result(found)
            } else {
                form
            }
        }
        .interactiveDismissDisabled(operation.isRunning)
        // Personne n'attend plus la réponse, et le coffre est occupé.
        .onDisappear(perform: operation.stop)
        .fileImporter(isPresented: $isPicking, allowedContentTypes: [.data, .text]) { result in
            switch result {
            case .success(let url): take(url)
            case .failure(let error): problem = error.localizedDescription
            }
        }
    }

    private var form: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label("Le fichier à relire", systemImage: "doc.badge.gearshape.fill").font(.headline)
            Text("Un fichier .keyforge, ou une sauvegarde texte de KeyForge 1. Rien n'est restauré, et le coffre ne change pas.")
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
            Button { isPicking = true } label: {
                Label(info == nil ? "Choisir un fichier" : "Choisir un autre fichier", systemImage: "folder").wideLabel()
            }
            .buttonStyle(.bordered)
            .tint(.ember)
            if let info, let file {
                RemarkLine(
                    "\(file.name) · \(fileSize(info.size))",
                    symbol: "doc.fill", color: .success
                )
                PhraseField(phrase: $phrase, reveals: $reveals)
                if info.isCostly {
                    RemarkLine("La phrase de ce fichier demande un très long calcul. L'app pourrait manquer de mémoire.", symbol: "exclamationmark.triangle.fill", color: .warning)
                }
            }
            if let halt { HaltLine(halt.message("La vérification", "Elle ne dit rien de ce fichier\u{A0}: recommencez.")) }
            if let problem { ErrorLine(message: problem) }
            if isBad {
                RemarkLine("Ne comptez plus sur ce fichier\u{A0}: faites une nouvelle sauvegarde.", symbol: "lifepreserver.fill")
            }
            Button(action: check) { Label("Vérifier", systemImage: "checkmark.seal.fill") }
                .buttonStyle(EmberButtonStyle())
                .disabled(info == nil || phrase.isEmpty)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
    }

    private func result(_ found: Found) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            AnimatedCheck(checked: true, size: 64)
                .frame(maxWidth: .infinity)
                .padding(.top, 6)
                .accessibilityHidden(true)
            Text("Cette sauvegarde est bonne")
                .font(.title3.weight(.bold))
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
            Text("\(found.preview.mode.label) du \(found.preview.createdAt.formatted(date: .long, time: .shortened))")
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
            Divider().overlay(Color.line)
            ForEach(found.preview.lines, id: \.label) { line in
                Label(line.label, systemImage: line.symbol).font(.subheadline)
            }
            if found.isKnown {
                RemarkLine("Faite depuis cet appareil\u{A0}: elle est maintenant notée comme vérifiée.", symbol: "checkmark.seal.fill", color: .success)
            }
            Button {
                (self.found, file, info) = (nil, nil, nil)
            } label: {
                Text("Vérifier un autre fichier").wideLabel()
            }
            .buttonStyle(.bordered)
            .tint(.ember)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
    }

    private func take(_ url: URL) {
        let picked = PickedFile(url: url)
        (file, info, problem, isBad, halt) = (picked, nil, nil, false, nil)
        Task {
            do {
                try await picked.waitForDownload()
                let read = try await Task.detached { try picked.access { try inspectBackup(file: $0) } }.value
                // Un autre fichier a pu être choisi pendant que celui-ci arrivait.
                if file?.url == url { info = read }
            } catch {
                guard file?.url == url else { return }
                Haptics.warning()
                problem = error.localizedDescription
            }
        }
    }

    private func check() {
        guard let file, let info else { return }
        let phrase = phrase
        // Un calcul plus lourd que conseillé a été annoncé au-dessus du bouton.
        let limit = info.isCostly ? info.cost : nil
        (problem, isBad, halt) = (nil, false, nil)
        Task {
            do {
                let (preview, isKnown) = try await operation.run { trackers in
                    try await vault.keepingOpen {
                        // `change` : une sauvegarde faite ici est notée comme vérifiée.
                        try await vault.change(.none) { session in
                            try file.access {
                                try session.checkBackup(
                                    $0, phrase: phrase, format: info.format, limit: limit, tracker: trackers[0]
                                )
                            }
                        }
                    }
                }
                found = Found(preview: preview, isKnown: isKnown)
                self.phrase = ""
                Haptics.success()
            } catch {
                Haptics.warning()
                halt = OperationHalt(error)
                problem = halt == nil ? error.localizedDescription : nil
                isBad = (error as? KeyForgeError)?.code == .damaged
            }
        }
    }
}
