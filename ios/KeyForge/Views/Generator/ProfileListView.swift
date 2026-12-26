import SwiftUI

/// Des réglages gardés sous un nom, les vôtres puis ceux qui sont prêts : en choisir un règle le générateur,
/// et tire un secret. Une clé SSH ou une identité se crée aussi d'ici.
struct ProfileListView: View {
    private struct NewIdentity: Identifiable {
        let kind: NewIdentityKind
        var id: NewIdentityKind { kind }
    }

    private struct CreatedIdentity: Identifiable { let id: UUID }

    @Environment(GeneratorModel.self) private var model
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.dismiss) private var dismiss
    @State private var isNaming = false
    /// Celui qui change de nom. `nil` : le réglage affiché, à garder.
    @State private var renamed: GeneratorProfile?
    @State private var name = ""
    @State private var creating: NewIdentity?
    /// L'identité neuve, à montrer une fois la feuille fermée.
    @State private var next: UUID?
    @State private var created: CreatedIdentity?

    private static let ready = secretProfiles()

    var body: some View {
        ToolScroll {
            own
            SectionTitle(title: "Prêts à l'emploi", symbol: "wand.and.stars")
            CardGrid {
                ForEach(Self.ready, id: \.profile) { profile in
                    card(profile.title, profile.explanation, profile.profile.symbol, profile.recipe)
                }
            }
            SectionTitle(title: "Paires de clés", symbol: "person.text.rectangle.fill")
            CardGrid {
                pair("Clé SSH", "Se connecter à un serveur, à GitHub ou GitLab.", "terminal.fill", .ssh(.ed25519))
                pair(
                    "Identité cryptographique", "Signer un document, ou recevoir des secrets chiffrés.",
                    "person.badge.key.fill", .brocolis
                )
            }
            ForgeNote("Une paire de clés se range dans le coffre, parmi les identités.")
        }
        .background(ForgeBackground(intensity: 0.4))
        .alert("Nom du profil", isPresented: $isNaming) {
            TextField("Nom", text: $name, prompt: Text(renamed?.name ?? model.mode.title))
            Button("Enregistrer", action: keep)
            Button("Annuler", role: .cancel) {}
        }
        .sheet(item: $creating, onDismiss: showCreated) { new in
            CreateIdentityView(kind: new.kind) { next = $0 }
        }
        .sheet(item: $created) { identity in
            ControlScreen(route: .identity(identity.id)) { route in
                if case .identity(let id) = route { created = CreatedIdentity(id: id) }
            }
            .inSheet("Identité")
        }
        .inSheet("Profils")
    }

    // MARK: Les siens

    @ViewBuilder
    private var own: some View {
        Button {
            Haptics.tap()
            (renamed, name, isNaming) = (nil, "", true)
        } label: {
            Label("Garder le réglage actuel", systemImage: "plus").wideLabel()
        }
        .buttonStyle(.bordered)
        .tint(.ember)
        .disabled(model.problem != nil)
        .accessibilityHint("Un profil de plus, avec le mode et les options du générateur")
        let profiles = model.profiles.compactMap { profile in profile.recipe.map { (profile: profile, recipe: $0) } }
        if !profiles.isEmpty {
            SectionTitle(title: "Mes profils", symbol: "bookmark.fill")
            CardGrid {
                ForEach(profiles, id: \.profile.id) { profile, recipe in
                    card(profile.name, "\(recipe.mode.title)\u{A0}: \(recipe.summary)", recipe.mode.symbol, recipe)
                        .contextMenu { menu(profile) }
                }
            }
            ForgeNote("Ils restent sur cet appareil, sans aucun secret. Tenez un profil appuyé pour le changer ou le supprimer.")
        }
    }

    @ViewBuilder
    private func menu(_ profile: GeneratorProfile) -> some View {
        Button { (renamed, name, isNaming) = (profile, profile.name, true) } label: { Label("Renommer", systemImage: "pencil") }
        Button {
            model.updateProfile(profile.id)
            Haptics.success()
            toasts.show("Profil mis à jour", symbol: "bookmark.fill")
        } label: {
            Label("Y mettre le réglage actuel", systemImage: "arrow.triangle.2.circlepath")
        }
        .disabled(model.problem != nil)
        Button(role: .destructive) { withAnimation(.snappy) { model.deleteProfile(profile.id) } } label: {
            Label("Supprimer", systemImage: "trash")
        }
    }

    private func keep() {
        if let renamed {
            // Un nom vide laisse l'ancien : il n'y a rien à annoncer.
            guard !name.trimmed.isEmpty else { return }
            model.renameProfile(renamed.id, to: name)
        } else {
            model.saveProfile(named: name)
        }
        Haptics.success()
        toasts.show(renamed == nil ? "Profil enregistré" : "Profil renommé", symbol: "bookmark.fill")
    }

    // MARK: Cartes

    private func card(_ title: String, _ detail: String, _ symbol: String, _ recipe: SecretRecipe) -> some View {
        let isSelected = model.matches(recipe)
        return Button {
            Haptics.tap(.medium)
            model.apply(recipe)
            dismiss()
        } label: {
            ToolCard(title: title, detail: detail, symbol: symbol, note: isSelected ? "Réglage actuel" : nil)
        }
        .buttonStyle(PressableStyle())
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }

    private func pair(_ title: String, _ detail: String, _ symbol: String, _ kind: NewIdentityKind) -> some View {
        Button {
            Haptics.tap()
            creating = NewIdentity(kind: kind)
        } label: {
            ToolCard(title: title, detail: detail, symbol: symbol)
        }
        .buttonStyle(PressableStyle())
    }

    /// Sa fiche d'abord : la clé publique s'y copie, pour l'installer sur un serveur.
    private func showCreated() {
        created = next.map(CreatedIdentity.init)
        next = nil
    }
}
