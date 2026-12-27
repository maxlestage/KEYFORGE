import SwiftUI

/// Une ligne de la fiche : un nom, une valeur, de quoi la copier. Un secret reste masqué jusqu'à ce qu'on
/// le demande, se masque de nouveau après le délai choisi, et ne se montre ni ne se copie sans
/// l'authentification que la politique de confidentialité exige.
struct SecretField: View {
    let item: UUID
    let field: ItemField
    @Environment(VaultStore.self) private var vault
    @Environment(AppSettings.self) private var settings
    @Environment(ToastCenter.self) private var toasts
    /// Quand le secret a été montré. `nil` : il est masqué.
    @State private var revealedAt: Date?

    private var isSecret: Bool { field.kind == .secret || field.kind == .password }
    /// Une clé privée ou une note : pas de lettres animées une à une.
    private var isLong: Bool { field.value.value.count > 140 }
    private var isShown: Bool { !isSecret || revealedAt != nil || settings.policy.showsSecretsAtOnce }

    var body: some View {
        if isSecret { secret } else { plain }
    }

    private var plain: some View {
        HStack {
            VStack(alignment: .leading, spacing: 4) {
                title.accessibilityHidden(true)
                if field.isCode {
                    // Sans sélection, qui emporterait les coupures invisibles : le bouton copie la valeur.
                    Text(field.value.value.breakable).spoken(field.label, field.value.value, isSpelled: true)
                } else {
                    Text(field.value.value).textSelection(.enabled).spoken(field.label, field.value.value)
                }
            }
            Spacer()
            if let site {
                Link(destination: site) {
                    Image(systemName: "safari").foregroundStyle(Color.gold).tapTarget()
                }
                .accessibilityLabel("Ouvrir \(field.value.value)")
                .padding(.trailing, 14)
            }
            Button {
                if field.isPersonal { return copy() }
                Clipboard.copyPublic(field.value.value)
                Haptics.success()
                toasts.show("Copié", symbol: "doc.on.doc.fill")
            } label: {
                Image(systemName: "doc.on.doc").foregroundStyle(Color.gold).tapTarget()
            }
            .accessibilityLabel("Copier\u{A0}: \(field.label)")
        }
    }

    /// L'adresse à ouvrir, si c'en est une du web.
    private var site: URL? {
        guard field.symbol == "globe", let url = ExportedLogin.address(field.value.value),
              ["http", "https"].contains(url.scheme?.lowercased()), url.host != nil
        else { return nil }
        return url
    }

    private var secret: some View {
        VStack(alignment: .leading, spacing: 10) {
            title.accessibilityHidden(true)
            Group {
                if isShown, isLong {
                    Text(field.value.value)
                        .font(.system(.footnote, design: .monospaced))
                        .spoken(field.label, field.value.value)
                } else {
                    SecretText(
                        value: isShown ? field.value.value : String(repeating: "•", count: min(field.value.value.count, 24)),
                        name: field.label, isMasked: !isShown, alignment: .leading
                    )
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if field.kind == .password { StrengthBar(strength: .of(field.value), height: 6) }
            AdaptiveRow {
                if !settings.policy.showsSecretsAtOnce {
                    Button(action: toggle) {
                        Label(isShown ? "Masquer" : "Afficher", systemImage: isShown ? "eye.slash" : "eye")
                            .contentTransition(.symbolEffect(.replace))
                            .tapTarget()
                    }
                    .accessibilityLabel(isShown ? "Masquer\u{A0}: \(field.label)" : "Afficher\u{A0}: \(field.label)")
                }
                Spacer(minLength: 0)
                Button(action: copy) {
                    Label("Copier", systemImage: "doc.on.doc").tapTarget()
                }
                .accessibilityLabel("Copier\u{A0}: \(field.label)")
            }
            .font(.subheadline.weight(.semibold))
        }
        .task(id: revealedAt) {
            guard revealedAt != nil else { return }
            try? await Task.sleep(for: .seconds(settings.policy.revealTimeout))
            if !Task.isCancelled { withAnimation(.snappy) { revealedAt = nil } }
        }
        // Un autre contenu ne profite pas de ce qui avait été montré.
        .onChange(of: field.value) { revealedAt = nil }
    }

    private var title: some View {
        Label(field.label, systemImage: field.symbol)
            .font(.caption.weight(.semibold))
            .foregroundStyle(Color.textSecondary)
    }

    private func toggle() {
        Haptics.tap()
        guard revealedAt == nil else { return withAnimation(.snappy) { revealedAt = nil } }
        Task {
            guard await vault.authorize(.reveal, reason: "Affichez ce secret") else { return }
            withAnimation(.snappy) { revealedAt = Date() }
            await vault.noteSecretAccess(item)
        }
    }

    private func copy() {
        Task { await vault.copySecret(field.value, of: item, settings, toasts) }
    }
}

extension VaultStore {
    /// Copie un secret d'une entrée : autorisé, effacé à temps, et inscrit au journal.
    func copySecret(_ secret: SecretString, of item: UUID, _ settings: AppSettings, _ toasts: ToastCenter) async {
        guard await authorize(.copy, reason: "Copiez ce secret") else { return }
        Clipboard.copy(secret, policy: settings.policy)
        Haptics.success()
        toasts.show("Copié · effacé dans \(durationLabel(settings.policy.clipboardClear))", symbol: "doc.on.doc.fill")
        await noteSecretAccess(item)
    }
}
