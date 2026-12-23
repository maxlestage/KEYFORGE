import SwiftUI
import UniformTypeIdentifiers

/// Compare les mots de passe à une liste d'empreintes que l'utilisateur a téléchargée. Rien ne part de
/// l'appareil.
struct LeakCheckView: View {
    let open: (ControlRoute) -> Void

    var body: some View {
        VaultGate(opensAtOnce: true) { LeakCheckPane(open: open) }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ForgeBackground(intensity: 0.5))
            .navigationTitle("Fuites connues")
            .navigationBarTitleDisplayMode(.inline)
    }
}

private struct LeakCheckPane: View {
    let open: (ControlRoute) -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var check = LeakCheck()
    @State private var isChoosing = false

    private static let source = URL(string: "https://haveibeenpwned.com/Passwords")

    var body: some View {
        ControlPage {
            switch check.phase {
            case .idle: introduction
            case .preparing: running(nil)
            case .reading(let progress): running(progress)
            case .done(let outcome): result(outcome)
            case .cancelled:
                again("Comparaison arrêtée", "Rien n'a été gardé. Vous pouvez la reprendre du début.", "stop.circle.fill", .gold)
            case .stopped(let message):
                again("Comparaison interrompue", message, "exclamationmark.octagon.fill", .danger)
            }
        } side: {
            explanation
        }
        .animation(.snappy, value: check.isRunning)
        .fileImporter(isPresented: $isChoosing, allowedContentTypes: [.plainText, .text, .data]) { choice in
            switch choice {
            case .success(let list): compare(list)
            case .failure(let error): toasts.show(error)
            }
        }
        // Une liste de plusieurs gigaoctets se lit plus longtemps que l'écran ne reste allumé.
        .onChange(of: check.isRunning) { _, isRunning in UIApplication.shared.isIdleTimerDisabled = isRunning }
        .onDisappear {
            UIApplication.shared.isIdleTimerDisabled = false
            // Ouvrir une entrée trouvée cache cet écran aussi : le résultat l'attend.
            check.cancel()
        }
    }

    // MARK: Avant

    private var introduction: some View {
        VStack(alignment: .leading, spacing: 14) {
            ControlLabel(
                title: "Une liste que vous téléchargez vous-même",
                detail: "KeyForge la lit sur cet appareil et y cherche l'empreinte de vos mots de passe. Il n'envoie rien, et n'en garde rien.",
                symbol: "doc.text.magnifyingglass"
            )
            .accessibilityElement(children: .combine)
            chooseButton("Choisir la liste").buttonStyle(EmberButtonStyle())
        }
        .forgeCard()
        .entrance()
    }

    private func chooseButton(_ title: String) -> some View {
        Button {
            Haptics.tap()
            isChoosing = true
        } label: {
            Label(title, systemImage: "folder.fill")
        }
    }

    private var explanation: some View {
        VStack(alignment: .leading, spacing: 18) {
            ForgeSection(title: "Quelle liste", symbol: "list.bullet.rectangle.fill") {
                note("Un fichier texte d'empreintes SHA-1, une par ligne, au format «\u{A0}empreinte:nombre\u{A0}» du site Have I Been Pwned.")
                note("La liste complète pèse environ 40\u{A0}Go\u{A0}: téléchargez-la plutôt sur un ordinateur, puis ouvrez-la d'ici, par exemple sur un disque externe.")
                if let source = Self.source {
                    Link(destination: source) {
                        Label("Ouvrir le site dans Safari", systemImage: "safari.fill").wideLabel()
                    }
                    .buttonStyle(.bordered)
                    .tint(.ember)
                }
            }
            ForgeSection(title: "Ce que cela prouve", symbol: "questionmark.circle.fill") {
                note("Un mot de passe trouvé dans la liste a déjà circulé\u{A0}: changez-le partout où il sert.")
                note("Un mot de passe absent n'est pas prouvé sûr. La liste peut être ancienne ou partielle, et une fuite récente n'y est pas.")
            }
        }
    }

    private func note(_ text: String) -> some View {
        Text(text)
            .font(.footnote)
            .foregroundStyle(Color.textSecondary)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    // MARK: Pendant

    /// `nil` : la liste n'est pas encore ouverte.
    private func running(_ progress: LeakProgress?) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(progress == nil ? "Ouverture de la liste" : "Comparaison en cours")
                .font(.headline)
                .foregroundStyle(Color.textPrimary)
            if let progress {
                ProgressView(value: progress.fraction)
                    .tint(.ember)
                    .accessibilityLabel("Avancement")
                    .accessibilityValue(progress.fraction.formatted(.percent.precision(.fractionLength(0))))
                Text("\(size(progress.read)) lus sur \(size(progress.total))")
                    .font(.footnote.monospacedDigit())
                    .foregroundStyle(Color.textSecondary)
            } else {
                ProgressView().frame(maxWidth: .infinity)
            }
            note("Restez sur cet écran\u{A0}: le coffre est occupé, et quitter KeyForge arrête la comparaison.")
            Button {
                Haptics.warning()
                check.cancel()
            } label: {
                Text("Arrêter").wideLabel()
            }
            .buttonStyle(.bordered)
            .tint(.ember)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
    }

    private func size(_ bytes: UInt64) -> String {
        Int64(clamping: bytes).formatted(.byteCount(style: .file))
    }

    // MARK: Après

    private func again(_ title: String, _ message: String, _ symbol: String, _ color: Color) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            ControlLabel(title: title, detail: message, symbol: symbol, color: color)
                .accessibilityElement(children: .combine)
            chooseButton("Choisir la liste").buttonStyle(EmberButtonStyle())
        }
        .forgeCard()
    }

    @ViewBuilder
    private func result(_ outcome: LeakOutcome) -> some View {
        let exposed = outcome.report.exposed.sorted { $0.seen > $1.seen }
        VStack(alignment: .leading, spacing: 14) {
            ControlLabel(
                title: exposed.isEmpty
                    ? "Aucun de vos mots de passe dans cette liste"
                    : counted(exposed.count, "mot de passe a déjà circulé", "mots de passe ont déjà circulé"),
                detail: "\(counted(outcome.report.passwords, "mot de passe comparé", "mots de passe comparés")) à \(counted(Int(clamping: outcome.report.hashes), "empreinte", "empreintes")). \(exposed.isEmpty ? "Cela ne vaut que pour cette liste." : "Changez-les sur chaque site où ils servent.")",
                symbol: exposed.isEmpty ? "checkmark.seal.fill" : "exclamationmark.octagon.fill",
                color: exposed.isEmpty ? .success : .danger
            )
            .accessibilityElement(children: .combine)
            ForEach(exposed, id: \.item) { leak in
                ControlDivider()
                ControlRow(
                    title: outcome.names[leak.item]?.name ?? "Sans titre",
                    detail: "Vu \(leak.seen.formatted()) fois", symbol: "key.fill", color: .danger
                ) { open(.item(leak.item)) }
            }
        }
        .forgeCard()
        .entrance()
        chooseButton("Comparer à une autre liste").buttonStyle(.bordered).tint(.ember).frame(minHeight: 44)
    }

    // MARK: Comparer

    private func compare(_ list: URL) {
        Task {
            let isScoped = list.startAccessingSecurityScopedResource()
            defer { if isScoped { list.stopAccessingSecurityScopedResource() } }
            await check.start(list, in: vault) { list, stopper in try Self.bringHere(list, stopper) }
            if case .done(let outcome) = check.phase, outcome.report.exposed.isEmpty { Haptics.success() } else { Haptics.warning() }
        }
    }

    /// Attend que la liste soit sur l'appareil, si elle est dans iCloud Drive.
    private nonisolated static func bringHere(_ list: URL, _ stopper: LeakStopper) throws {
        let coordinator = NSFileCoordinator(filePresenter: nil)
        stopper.whenStopped { coordinator.cancel() }
        var error: NSError?
        coordinator.coordinate(readingItemAt: list, options: .withoutChanges, error: &error) { _ in }
        if let error { throw error }
    }
}
