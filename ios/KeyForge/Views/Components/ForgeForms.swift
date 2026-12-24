import SwiftUI

// Les briques des fiches et des formulaires en cartes.

/// Une feuille : son titre, de quoi la fermer, et des cartes dans une colonne. Le coffre fermé s'y ouvre.
struct ForgeSheet<Content: View>: View {
    let title: String
    var close = "Annuler"
    @ViewBuilder let content: Content

    var body: some View {
        ForgePage { content }.toolSheet(title, close: close)
    }
}

/// Des cartes l'une sous l'autre, dans une colonne de largeur lisible.
struct ForgePage<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        ScrollView {
            VStack(spacing: 18) { content }
                .padding(20)
                .forgeColumn()
        }
        .scrollDismissesKeyboard(.interactively)
    }
}

/// Le bouton principal d'un formulaire : il travaille une fois à la fois, et dit l'échec au-dessus de lui.
/// Un refus de s'authentifier ne dit rien.
struct WorkButton: View {
    let title: String
    let symbol: String
    var isEnabled = true
    /// Ce geste ne se défait pas.
    var isDestructive = false
    /// Un geste secondaire du formulaire.
    var isQuiet = false
    let work: @MainActor () async throws -> Void
    @State private var isWorking = false
    @State private var problem: String?

    var body: some View {
        VStack(spacing: 12) {
            if let problem { ErrorLine(message: problem) }
            if isDestructive || isQuiet {
                Button(role: isDestructive ? .destructive : nil, action: run) { label.wideLabel() }
                    .buttonStyle(.bordered)
                    .tint(isDestructive ? .danger : .ember)
                    .disabled(!isEnabled || isWorking)
            } else {
                Button(action: run) { label.frame(maxWidth: .infinity) }
                    .buttonStyle(EmberButtonStyle())
                    .disabled(!isEnabled || isWorking)
            }
        }
    }

    @ViewBuilder
    private var label: some View {
        if isWorking {
            ProgressView().accessibilityLabel("En cours")
        } else {
            Label(title, systemImage: symbol)
        }
    }

    private func run() {
        withAnimation(.snappy) { problem = nil }
        isWorking = true
        Task {
            defer { isWorking = false }
            do {
                try await work()
            } catch VaultStoreError.authenticationRefused {
                // Rien n'a changé.
            } catch {
                Haptics.warning()
                withAnimation(.snappy) { problem = error.localizedDescription }
            }
        }
    }
}

/// Une explication sous un titre ou un bouton.
struct ForgeNote: View {
    let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .font(.footnote)
            .foregroundStyle(Color.textSecondary)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Un nom et sa valeur, l'un à côté de l'autre, ou l'un sous l'autre quand la place manque.
struct FactRow: View {
    let title: String
    let value: String
    let symbol: String
    /// Une empreinte ou un numéro : épelé par VoiceOver, en chasse fixe.
    var isCode = false

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                name.fixedSize()
                Spacer(minLength: 12)
                content.fixedSize()
            }
            VStack(alignment: .leading, spacing: 4) {
                name
                content
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .accessibilityElement(children: .combine)
    }

    private var name: some View {
        Label(title, systemImage: symbol)
            .font(.subheadline)
            .foregroundStyle(Color.textSecondary)
    }

    @ViewBuilder
    private var content: some View {
        if isCode {
            Text(value.breakable)
                .font(.system(.subheadline, design: .monospaced).weight(.bold))
                .foregroundStyle(Color.gold)
                .accessibilityLabel(Text(value).speechSpellsOutCharacters())
                // Pas de sélection : elle emporterait les coupures invisibles.
                .contextMenu {
                    Button { Clipboard.copyPublic(value) } label: { Label("Copier", systemImage: "doc.on.doc") }
                }
        } else {
            Text(value)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Color.textPrimary)
                .textSelection(.enabled)
        }
    }
}

/// Un geste secondaire d'une fiche, sur toute la largeur.
struct ActionRow: View {
    let title: String
    let symbol: String
    var detail: String?
    var isDestructive = false
    let action: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Button(role: isDestructive ? .destructive : nil, action: action) {
            HStack(spacing: 14) {
                if !typeSize.isAccessibilitySize {
                    Image(systemName: symbol)
                        .foregroundStyle(isDestructive ? Color.danger : Color.ember)
                        .frame(minWidth: 26)
                        .accessibilityHidden(true)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(isDestructive ? Color.danger : Color.textPrimary)
                    if let detail {
                        Text(detail).font(.footnote).foregroundStyle(Color.textSecondary)
                    }
                }
                .multilineTextAlignment(.leading)
                Spacer(minLength: 0)
            }
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressableStyle())
    }
}

/// Un texte public à emporter : une clé, un paquet, une signature, un message chiffré.
struct PublicTextBlock: View {
    let text: String
    /// Ce que c'est, pour VoiceOver et le message de copie : « Clé publique ».
    let name: String
    var lines = 4

    var body: some View {
        Text(text.breakable)
            .font(.system(.caption2, design: .monospaced))
            .lineLimit(lines)
            .truncationMode(.middle)
            .foregroundStyle(Color.gold)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(12)
            .background(Color.well, in: RoundedRectangle(cornerRadius: 14))
            .accessibilityLabel(name)
            .accessibilityValue("\(text.count) caractères")
    }
}

/// Copie un texte public, et le dit.
struct CopyPublicButton: View {
    let text: String
    var title = "Copier"
    let done: String
    @Environment(ToastCenter.self) private var toasts
    @State private var copied = 0

    var body: some View {
        Button {
            Clipboard.copyPublic(text)
            Haptics.success()
            copied += 1
            toasts.show(done, symbol: "doc.on.doc.fill")
        } label: {
            Label(title, systemImage: "doc.on.doc")
                .symbolEffect(.bounce, value: copied)
                .wideLabel()
        }
        .buttonStyle(.bordered)
        .tint(.ember)
    }
}

/// Un champ d'une ligne, dans une carte.
struct WellField: View {
    let title: String
    @Binding var text: String
    var capitalization = TextInputAutocapitalization.sentences

    var body: some View {
        TextField(title, text: $text, prompt: .hint(title))
            .textInputAutocapitalization(capitalization)
            .inWell()
    }
}

/// Texte, entrée ou fichier : des segments, ou un menu quand le texte agrandi n'y tiendrait pas.
struct KindPicker<Value: Hashable>: View {
    let title: String
    let choices: [(value: Value, label: String)]
    @Binding var selection: Value
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let picker = Picker(title, selection: $selection) {
            ForEach(choices, id: \.value) { Text($0.label).tag($0.value) }
        }
        if typeSize.isAccessibilitySize {
            picker.pickerStyle(.menu).tint(.ember)
        } else {
            picker.pickerStyle(.segmented)
        }
    }
}

/// Un éditeur de texte en chasse fixe, avec un texte indicatif.
struct TokenEditor: View {
    @Binding var text: String
    let placeholder: String
    var minHeight: CGFloat = 110

    var body: some View {
        ZStack(alignment: .topLeading) {
            TextEditor(text: $text)
                .font(.system(.footnote, design: .monospaced))
                .scrollContentBackground(.hidden)
                .frame(minHeight: minHeight)
                .padding(8)
                .background(Color.well, in: RoundedRectangle(cornerRadius: 14))
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .accessibilityLabel(placeholder)
            if text.isEmpty {
                Text(placeholder)
                    .font(.system(.footnote, design: .monospaced))
                    .foregroundStyle(Color.textPlaceholder)
                    .padding(16)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
        }
    }
}

/// Le contenu d'un presse-papiers ou d'un petit fichier choisi : une clé, un certificat.
enum Picked {
    enum Problem: LocalizedError {
        case empty, notText

        var errorDescription: String? {
            switch self {
            case .empty: "Le presse-papiers ne contient pas de texte."
            case .notText: "Ce fichier n'est pas du texte."
            }
        }
    }

    @MainActor
    static func pasted() throws -> String {
        guard let text = UIPasteboard.general.string, !text.isEmpty else { throw Problem.empty }
        return text
    }

    static func data(_ url: URL) async throws -> Data {
        try await Task.detached { try PickedFile(url: url).data() }.value
    }

    static func text(_ url: URL) async throws -> String {
        guard let text = String(data: try await data(url), encoding: .utf8) else { throw Problem.notText }
        return text
    }
}
