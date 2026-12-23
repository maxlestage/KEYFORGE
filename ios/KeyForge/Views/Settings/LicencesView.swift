import SwiftUI

/// Les bibliothèques liées dans l'app, lues dans `licences.json`, que `scripts/generer-licences.sh` écrit
/// d'après Cargo.
struct Licences: Decodable {
    struct Component: Decodable, Identifiable, Hashable {
        var name: String
        var version: String
        var licence: String
        var url: String
        /// Le rang du texte de sa licence.
        var text: Int

        var id: String { "\(name) \(version)" }
    }

    var components: [Component]
    var texts: [String]

    static func bundled(in bundle: Bundle = .main) throws -> Licences {
        guard let url = bundle.url(forResource: "licences", withExtension: "json") else {
            throw CocoaError(.fileNoSuchFile)
        }
        return try JSONDecoder().decode(Licences.self, from: Data(contentsOf: url))
    }
}

/// Les mentions de licence : une page des réglages.
struct LicencesView: View {
    @State private var licences: Licences?
    @State private var problem: String?
    @State private var shown: Licences.Component?

    var body: some View {
        Form {
            Section {
                Text("KeyForge s'appuie sur ces logiciels libres. Touchez-en un pour lire sa licence.")
                    .foregroundStyle(Color.textPrimary)
            } footer: {
                Text("Les fichiers sous licence MPL-2.0 (UniFFI, Public Suffix List) sont employés sans modification\u{202F}; leur source est à l'adresse donnée avec leur licence. Le protocole Brocolis 🥦 est du même auteur que KeyForge.").formNote()
            }
            .listRowBackground(Color.surface)
            Section {
                if let problem { ErrorLine(message: problem) }
                ForEach(licences?.components ?? []) { component in
                    Button { shown = component } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(component.id.trimmingCharacters(in: .whitespaces)).foregroundStyle(Color.textPrimary)
                            Text(component.licence).font(.caption).foregroundStyle(Color.textSecondary)
                        }
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityElement(children: .combine)
                }
            }
            .listRowBackground(Color.surface)
        }
        .settingsPage("Licences")
        .task {
            guard licences == nil else { return }
            do {
                licences = try await Task.detached { try Licences.bundled() }.value
            } catch {
                problem = error.localizedDescription
            }
        }
        .sheet(item: $shown) { component in
            LicenceText(component: component, text: licences?.texts[component.text] ?? "")
        }
    }
}

private struct LicenceText: View {
    let component: Licences.Component
    let text: String
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    if let url = URL(string: component.url) {
                        Link(destination: url) { Label(component.url, systemImage: "safari.fill").frame(minHeight: 44) }
                    }
                    Text(text)
                        .font(.system(.footnote, design: .monospaced))
                        .foregroundStyle(Color.textPrimary)
                        .textSelection(.enabled)
                }
                .padding(20)
                .frame(maxWidth: Theme.columnWidth, alignment: .leading)
                .frame(maxWidth: .infinity)
            }
            .background(Color.ink)
            .navigationTitle(component.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Fermer") { dismiss() } }
            }
        }
        .presentationDragIndicator(.visible)
    }
}
