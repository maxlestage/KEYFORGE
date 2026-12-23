import SwiftUI

/// Les gestes sur des entrées, avec ce qu'il faut en dire : les mêmes dans la liste, la fiche et la
/// sélection.
@MainActor
struct ItemActions {
    let vault: VaultStore
    let toasts: ToastCenter

    init(_ vault: VaultStore, _ toasts: ToastCenter) {
        (self.vault, self.toasts) = (vault, toasts)
    }

    /// Fait `body`, puis dit `done`, ou l'échec.
    func run(
        _ done: String? = nil, symbol: String = "checkmark.circle.fill", _ body: @escaping @MainActor () async throws -> Void
    ) {
        toasts.perform(done, symbol: symbol, isFelt: false, body)
    }

    func trash(_ ids: [UUID], then: @escaping @MainActor () -> Void = {}) {
        Haptics.warning()
        run(ids.count > 1 ? "\(ids.count) entrées à la corbeille pour trente jours" : "À la corbeille pour trente jours", symbol: "trash") {
            try await vault.trash(ids)
            then()
        }
    }

    func putBack(_ ids: [UUID]) {
        run(ids.count > 1 ? "\(ids.count) entrées remises en place" : "Entrée remise en place", symbol: "arrow.uturn.backward") {
            try await vault.restore(ids)
        }
    }

    func setFavorite(_ ids: [UUID], _ isFavorite: Bool) {
        Haptics.tap()
        run { try await vault.setFavorite(ids, isFavorite) }
    }

    func setArchived(_ ids: [UUID], _ isArchived: Bool) {
        let many = ids.count > 1 ? "\(ids.count) entrées " : ""
        let done = isArchived ? (many.isEmpty ? "Archivée" : many + "archivées") : (many.isEmpty ? "Sortie des archives" : many + "sorties des archives")
        run(done, symbol: "archivebox") { try await vault.setArchived(ids, isArchived) }
    }

    func move(_ ids: [UUID], to home: VaultSummary) {
        run("Dans le coffre «\u{A0}\(home.details.name)\u{A0}»", symbol: "tray.and.arrow.down.fill") {
            try await vault.move(ids, to: home.id)
        }
    }

    func duplicate(_ id: UUID) {
        run("Copie ajoutée", symbol: "plus.square.on.square") { try await vault.duplicate(id) }
    }

    /// Après confirmation.
    func purge(_ ids: [UUID], then: @escaping @MainActor () -> Void = {}) {
        Task {
            guard await vault.authorize(.delete, reason: ids.count > 1 ? "Effacez ces entrées" : "Effacez cette entrée") else { return }
            run(ids.count > 1 ? "\(ids.count) entrées effacées" : "Entrée effacée", symbol: "trash.fill") {
                try await vault.purge(ids)
                then()
            }
        }
    }
}

/// Les autres coffres où ranger des entrées. Rien s'il n'y en a pas.
struct MoveMenu: View {
    let ids: [UUID]
    /// Le coffre où elles sont déjà ; `nil` : plusieurs.
    var home: UUID?
    var isInBar = false
    var onMove: () -> Void = {}
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts

    private var others: [VaultSummary] { vault.vaults.filter { $0.id != home } }

    var body: some View {
        if vault.vaults.count > 1, !others.isEmpty {
            Menu {
                ForEach(others) { other in
                    Button {
                        ItemActions(vault, toasts).move(ids, to: other)
                        onMove()
                    } label: {
                        Label(other.details.name, systemImage: other.details.symbol)
                    }
                }
            } label: {
                // Le style va au libellé seul : les lignes du menu gardent celui d'iOS.
                if isInBar {
                    Label("Déplacer", systemImage: "tray.and.arrow.down").labelStyle(BarLabelStyle())
                } else {
                    Label("Déplacer", systemImage: "tray.and.arrow.down")
                }
            }
        }
    }
}

extension View {
    /// Demande de confirmer un effacement définitif. `ids` vide ou nul : rien à demander.
    func confirmsPurge(of ids: Binding<[UUID]?>, title: String? = nil, _ purge: @escaping ([UUID]) -> Void) -> some View {
        confirmationDialog(
            "Effacer définitivement\u{202F}?",
            isPresented: Binding(get: { ids.wrappedValue != nil }, set: { if !$0 { ids.wrappedValue = nil } }),
            titleVisibility: .visible, presenting: ids.wrappedValue
        ) { chosen in
            Button(
                chosen.count > 1 ? "Effacer \(chosen.count) entrées" : title.map { "Effacer «\u{A0}\($0)\u{A0}»" } ?? "Effacer",
                role: .destructive
            ) { purge(chosen) }
        } message: { chosen in
            Text(chosen.count > 1
                ? "Ces entrées et leur historique ne pourront pas revenir."
                : "L'entrée et son historique ne pourront pas revenir.")
        }
    }
}
