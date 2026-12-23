import SwiftUI

/// Un secret technique à ranger : une clé d'API, un jeton, des codes de secours. Coffre fermé aussi.
struct StoreSecretView: View {
    let secret: ForgedSecret
    /// Reçoit l'entrée créée.
    let onSaved: ([UUID]) -> Void
    @State private var title = ""
    @State private var name = ""
    @State private var service = ""
    @State private var home: UUID?
    @Environment(VaultStore.self) private var vault

    private var areCodes: Bool { secret.mode == .recoveryCodes }

    var body: some View {
        FormSheet(
            title: areCodes ? "Codes de secours" : "Nouvelle clé", action: "Enregistrer",
            canSave: !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
            hasChanged: !title.isEmpty || !name.isEmpty || !service.isEmpty, save: save
        ) {
            Section {
                TextField("Titre", text: $title, prompt: .hint(areCodes ? "Titre (ex. Secours de la banque)" : "Titre (ex. Paiements)"))
                TextField("Service", text: $service, prompt: .hint("Service (facultatif)"))
                if !areCodes {
                    TextField("NOM_TECHNIQUE", text: $name, prompt: .hint("NOM_TECHNIQUE (facultatif)"))
                        .font(.system(.body, design: .monospaced))
                        .textInputAutocapitalization(.characters)
                        .autocorrectionDisabled()
                }
                VaultPicker(selection: $home)
            } footer: {
                Text(areCodes
                    ? "Chaque code se cochera dans sa fiche une fois utilisé."
                    : "Le secret est rangé comme une clé d'API, hors du remplissage automatique.").formNote()
            }
        }
    }

    private func save() async throws {
        let id = try await vault.add(
            title: title.trimmingCharacters(in: .whitespacesAndNewlines),
            payload: secret.payload(name: name, service: service), to: home
        )
        onSaved([id])
    }
}

/// Un secret forgé, à ranger dans une feuille.
struct SecretToStore: Identifiable {
    let id = UUID()
    var secret: ForgedSecret
}
