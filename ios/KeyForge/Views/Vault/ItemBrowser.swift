import SwiftUI

/// Une liste d'entrées : recherche, filtres, tri et sélection. Quand la largeur le permet, la fiche
/// choisie s'affiche à côté ; sinon elle s'ouvre par-dessus.
struct ItemBrowser<Extras: View, Trailing: View, Low: View, Empty: View>: View {
    let state: ItemState
    /// Le coffre montré, pour l'écran qui l'entoure. `nil` : tous.
    @Binding var home: UUID?
    /// Une entrée à montrer dès que la largeur est connue : à côté de la liste, ou par-dessus (`open`).
    @Binding var arriving: UUID?
    let open: (UUID) -> Void
    /// Les lignes du menu propres à l'écran.
    @ViewBuilder let extras: Extras
    /// Son bouton principal.
    @ViewBuilder let trailing: Trailing
    /// Le même, à portée du pouce, là où il s'y trouve.
    @ViewBuilder let low: Low
    @ViewBuilder let empty: Empty

    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var listing: ItemListing
    @State private var search = ""
    @State private var isSearching = false
    /// `nil` : pas encore lue.
    @State private var items: [ItemSummary]?
    @State private var facets = ItemFacets()
    /// Les entrées dont le mot de passe est facile à deviner.
    @State private var weak: Set<UUID> = []
    @State private var width: CGFloat = 0
    /// La fiche affichée à côté de la liste.
    @State private var shown: UUID?
    @State private var isSelecting = false
    @State private var picked: Set<UUID> = []
    @State private var purging: [UUID]?
    @State private var tagging: Selection?
    @State private var backingUp: Selection?
    @State private var isCheckingFiles = false

    init(
        state: ItemState, home: Binding<UUID?>, arriving: Binding<UUID?> = .constant(nil),
        open: @escaping (UUID) -> Void = { _ in }, @ViewBuilder low: () -> Low,
        @ViewBuilder extras: () -> Extras, @ViewBuilder trailing: () -> Trailing, @ViewBuilder empty: () -> Empty
    ) {
        self.state = state
        _home = home
        _arriving = arriving
        self.open = open
        self.extras = extras()
        self.trailing = trailing()
        self.low = low()
        self.empty = empty()
        _listing = State(initialValue: ItemListing(state: state))
    }

    /// Ce dont la liste dépend. Rouvert, le coffre se relit.
    private struct Request: Equatable {
        var listing: ItemListing
        var text: String
        var revision: Int
        var isOpen: Bool
    }

    private struct Arrival: Equatable {
        var id: UUID?
        var isMeasured: Bool
    }

    /// Deux colonnes, à partir d'une largeur où chacune reste lisible.
    private var isWide: Bool {
        sizeClass == .regular && width >= (typeSize.isAccessibilitySize ? 1000 : 680)
    }

    private var selection: [UUID] { (items ?? []).map(\.id).filter(picked.contains) }

    var body: some View {
        HStack(spacing: 0) {
            column
                .safeAreaInset(edge: .bottom) { bottom }
                .frame(maxWidth: isWide ? max(300, width * 0.38) : .infinity)
            if isWide {
                Divider().overlay(Color.line)
                detail.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .navigationBarTitleDisplayMode(isWide || state != .active ? .inline : .automatic)
        .toolbar { ToolbarItemGroup(placement: .topBarTrailing) { tools } }
        .task(id: Request(listing: listing, text: search, revision: vault.revision, isOpen: vault.isOpen)) { await load() }
        .task(id: Request(listing: ItemListing(vault: listing.vault), text: "", revision: vault.revision, isOpen: vault.isOpen)) {
            await loadFacets()
        }
        .onChange(of: Arrival(id: arriving, isMeasured: width > 0), initial: true) { _, arrival in
            guard arrival.isMeasured, let id = arrival.id else { return }
            arriving = nil
            if isWide { shown = id } else { open(id) }
        }
        .onChange(of: listing.vault) { _, new in home = new }
        .confirmsPurge(of: $purging) { ids in
            ItemActions(vault, toasts).purge(ids) { endSelection() }
        }
        .sheet(item: $tagging) { OrganizeSheet(ids: $0.ids, onDone: endSelection) }
        .sheet(item: $backingUp) { ItemBackupView(ids: $0.ids) }
        .sheet(isPresented: $isCheckingFiles) { DamagedFilesView.sheet() }
    }

    @ViewBuilder
    private var detail: some View {
        if let shown {
            VaultDetailView(id: shown) { self.shown = nil }.id(shown)
        } else {
            ContentUnavailableView {
                Label("Aucune entrée choisie", systemImage: "hand.tap")
            } description: {
                Text("Choisissez une entrée dans la liste pour la lire ici.").formNote()
            }
        }
    }

    // MARK: Lire

    private func load() async {
        guard vault.isOpen else { return }
        // Le temps de taper le mot : une recherche par lettre ne servirait à rien.
        if !search.isEmpty { try? await Task.sleep(for: .milliseconds(120)) }
        guard !Task.isCancelled else { return }
        do {
            let found = try await vault.items(listing.query(search))
            guard !Task.isCancelled else { return }
            withAnimation(items == nil || reduceMotion ? nil : .spring(response: 0.4, dampingFraction: 0.8)) { items = found }
        } catch {
            if vault.isOpen, !Task.isCancelled { toasts.show(error) }
        }
    }

    private func loadFacets() async {
        guard vault.isOpen else { return }
        if let found = try? await vault.facets(state, vault: listing.vault), !Task.isCancelled {
            facets = found
            listing.forgetMissing(in: found, vaults: vault.vaults.map(\.id))
        }
        guard state == .active, let report = try? await vault.read({ try $0.securityReport() }) else { return }
        weak = Set(report.findings.filter { $0.kind == .weakPassword }.flatMap(\.subjects).compactMap {
            if case .item(let id) = $0 { id } else { nil }
        })
    }

    // MARK: Barre

    @ViewBuilder
    private var tools: some View {
        if isSelecting {
            Button(selection.count == items?.count ? "Tout désélectionner" : "Tout sélectionner") {
                picked = selection.count == items?.count ? [] : Set((items ?? []).map(\.id))
            }
            Button("Terminé") { endSelection() }.bold()
        } else {
            if facets.count > 1 || listing.isFiltered { filters }
            menu
            trailing
        }
    }

    private var filters: some View {
        Menu {
            if vault.vaults.count > 1 {
                Picker("Coffre", selection: $listing.vault) {
                    Text("Tous les coffres").tag(UUID?.none)
                    ForEach(vault.vaults) { Text($0.details.name).tag(Optional($0.id)) }
                }
                .pickerStyle(.menu)
            }
            if !facets.folders.isEmpty {
                Picker("Dossier", selection: $listing.folder) {
                    Text("Tous les dossiers").tag(String?.none)
                    ForEach(facets.folders, id: \.self) { Text($0).tag(Optional($0)) }
                    Text("Sans dossier").tag(Optional(""))
                }
                .pickerStyle(.menu)
            }
            if !facets.tags.isEmpty {
                Picker("Étiquette", selection: $listing.tag) {
                    Text("Toutes les étiquettes").tag(String?.none)
                    ForEach(facets.tags, id: \.self) { Text($0).tag(Optional($0)) }
                }
                .pickerStyle(.menu)
            }
            Picker("Trier par", selection: $listing.sort) {
                ForEach(ItemSort.choices, id: \.self) { Text($0.label).tag($0) }
            }
            .pickerStyle(.menu)
            if listing.isFiltered {
                Button { listing.showAll() } label: { Label("Tout afficher", systemImage: "xmark.circle") }
            }
        } label: {
            Image(systemName: listing.isFiltered ? "line.3.horizontal.decrease.circle.fill" : "line.3.horizontal.decrease.circle")
        }
        .accessibilityLabel("Filtrer et trier")
        .accessibilityValue(listing.isFiltered ? listing.summary(vaults: vault.vaults) : "Tout est affiché")
    }

    @ViewBuilder
    private var menu: some View {
        let canSelect = items?.isEmpty == false
        // Un menu sans ligne ne s'ouvrirait pas.
        if canSelect || Extras.self != EmptyView.self {
            Menu {
                if canSelect {
                    Button {
                        withAnimation(reduceMotion ? nil : .snappy) { isSelecting = true }
                    } label: {
                        Label("Sélectionner", systemImage: "checkmark.circle")
                    }
                }
                extras
            } label: {
                Image(systemName: "ellipsis.circle")
            }
            .accessibilityLabel("Plus d'actions")
        }
    }

    private func endSelection() {
        withAnimation(reduceMotion ? nil : .snappy) { isSelecting = false }
        picked = []
    }

    // MARK: Liste

    @ViewBuilder
    private var column: some View {
        if let items, items.isEmpty, search.isEmpty, !listing.isFiltered {
            empty.frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if let items {
            list(items)
        } else {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func list(_ items: [ItemSummary]) -> some View {
        // Les favoris passent devant dans l'ordre alphabétique ; un autre ordre se suit tel quel.
        let splits = state == .active && listing.sort == .title && !listing.favorites && search.isEmpty
        let favorites = splits ? items.filter(\.favorite) : []
        let others = splits ? items.filter { !$0.favorite } : items
        return List {
            if facets.orderedKinds.count > 1 || facets.codes > 0 || listing.isFiltered {
                Section { FilterChips(listing: $listing, facets: facets) }
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets())
            }
            if !favorites.isEmpty {
                Section {
                    ForEach(favorites) { row($0) }
                } header: {
                    Label("Favoris", systemImage: "star.fill").foregroundStyle(Color.gold)
                }
            }
            if !others.isEmpty {
                Section {
                    ForEach(others) { row($0) }
                } header: {
                    Text(header(items.count)).formNote()
                } footer: {
                    if listing.kind == .document {
                        Button { isCheckingFiles = true } label: { Text("Vérifier les fichiers joints").linkLabel() }
                    }
                }
            }
            if items.isEmpty { nothing }
        }
        .scrollContentBackground(.hidden)
        .searchable(text: $search, isPresented: $isSearching, prompt: "Titre, site, étiquette…")
        .background { ShortcutButton(title: "Rechercher", key: "f") { isSearching = true } }
        .scrollDismissesKeyboard(.interactively)
    }

    /// Sous la liste, dont la dernière ligne défile au-dessus : ce qui se fait à la sélection, ou l'ajout.
    @ViewBuilder
    private var bottom: some View {
        if isSelecting {
            SelectionBar(
                state: state, items: (items ?? []).filter { picked.contains($0.id) }, purge: { purging = $0 },
                organize: { tagging = Selection(ids: $0) }, backUp: { backingUp = Selection(ids: $0) }, onDone: endSelection
            )
        } else if !isSearching {
            low.lowAction()
        }
    }

    private func header(_ count: Int) -> String {
        let filters = listing.summary(vaults: vault.vaults)
        return [filters, counted(count, "entrée", "entrées")].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    private var nothing: some View {
        ContentUnavailableView {
            Label("Aucun résultat", systemImage: "magnifyingglass")
        } description: {
            Text(search.isEmpty ? "Aucune entrée pour ces filtres." : "Aucune entrée ne correspond à «\u{A0}\(search)\u{A0}».").formNote()
        } actions: {
            if listing.isFiltered {
                Button { listing.showAll() } label: { Text("Tout afficher").barLabel() }.buttonStyle(.bordered).tint(.ember)
            }
        }
        .listRowBackground(Color.clear)
    }

    @ViewBuilder
    private func row(_ item: ItemSummary) -> some View {
        if isSelecting {
            let isPicked = picked.contains(item.id)
            Button {
                Haptics.selection()
                if isPicked { picked.remove(item.id) } else { picked.insert(item.id) }
            } label: {
                HStack(spacing: 12) {
                    AnimatedCheck(checked: isPicked).accessibilityHidden(true)
                    content(item)
                }
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(isPicked ? .isSelected : [])
            .listRowBackground(Color.surface.opacity(0.85))
        } else if isWide {
            Button { shown = item.id } label: { content(item) }
                .buttonStyle(.plain)
                .accessibilityAddTraits(shown == item.id ? .isSelected : [])
                .listRowBackground(shown == item.id ? Color.surfaceHigh : Color.surface.opacity(0.85))
                .modifier(RowActions(item: item, state: state, purge: { purging = [item.id] }))
        } else {
            NavigationLink(value: VaultRoute.item(item.id)) { content(item) }
                .listRowBackground(Color.surface.opacity(0.85))
                .modifier(RowActions(item: item, state: state, purge: { purging = [item.id] }))
        }
    }

    private func content(_ item: ItemSummary) -> some View {
        let isMixed = listing.vault == nil && vault.vaults.count > 1
        return ItemRow(
            item: item, isWeak: weak.contains(item.id),
            home: isMixed ? vault.vaults.first { $0.id == item.vault }?.details.name : nil
        )
    }
}

/// Les entrées choisies, à ranger.
private struct Selection: Identifiable {
    let id = UUID()
    var ids: [UUID]
}

// MARK: - Filtres

/// Les types présents, en un appui : « Tout », « Favoris », « Identifiants »…
private struct FilterChips: View {
    @Binding var listing: ItemListing
    let facets: ItemFacets

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                chip("Tout", "square.grid.2x2.fill", facets.count, isOn: listing == listing.everything) {
                    listing = listing.everything
                }
                if facets.favorites > 0 {
                    chip("Favoris", "star.fill", facets.favorites, isOn: listing.favorites) { listing.favorites.toggle() }
                }
                if facets.codes > 0 {
                    chip("Avec un code", "clock.badge.checkmark.fill", facets.codes, isOn: listing.codes) { listing.codes.toggle() }
                }
                ForEach(facets.orderedKinds, id: \.self) { kind in
                    chip(kind.plural, kind.symbol, facets.kinds[kind] ?? 0, isOn: listing.kind == kind) {
                        listing.kind = listing.kind == kind ? nil : kind
                    }
                }
            }
            .padding(.horizontal, 4)
            .padding(.vertical, 4)
        }
    }

    private func chip(
        _ title: String, _ symbol: String, _ count: Int, isOn: Bool, action: @escaping () -> Void
    ) -> some View {
        Button {
            Haptics.selection()
            action()
        } label: {
            HStack(spacing: 6) {
                Image(systemName: symbol).foregroundStyle(isOn ? Color.onAccent : Color.ember)
                Text(title)
                Text("\(count)").monospacedDigit().foregroundStyle(isOn ? Color.onAccent : Color.textSecondary)
            }
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(isOn ? Color.onAccent : Color.textPrimary)
            .fixedSize()
            .padding(.horizontal, 14)
            .frame(minHeight: 44)
            .background {
                if isOn { Capsule().fill(Theme.ember) } else { Capsule().fill(Color.surface.opacity(0.92)) }
            }
            .overlay { if !isOn { Capsule().strokeBorder(Color.line) } }
        }
        .buttonStyle(PressableStyle())
        .accessibilityLabel("\(title), \(counted(count, "entrée", "entrées"))")
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }
}

// MARK: - Une ligne

/// Glisser une ligne, ou la tenir : les gestes les plus courants.
private struct RowActions: ViewModifier {
    let item: ItemSummary
    let state: ItemState
    let purge: () -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(AppSettings.self) private var settings
    @Environment(ToastCenter.self) private var toasts

    private var actions: ItemActions { ItemActions(vault, toasts) }

    func body(content: Content) -> some View {
        content
            .swipeActions(edge: .trailing) {
                if state == .trashed {
                    Button(action: purge) { Label("Effacer", systemImage: "trash.slash") }.tint(.danger)
                } else {
                    Button(role: .destructive) { actions.trash([item.id]) } label: { Label("Supprimer", systemImage: "trash") }
                    Button { actions.setArchived([item.id], !item.archived) } label: {
                        Label(item.archived ? "Désarchiver" : "Archiver", systemImage: "archivebox")
                    }
                    .tint(.violet)
                }
            }
            .swipeActions(edge: .leading) {
                if state == .trashed {
                    Button { actions.putBack([item.id]) } label: { Label("Remettre", systemImage: "arrow.uturn.backward") }
                        .tint(.success)
                } else {
                    Button { actions.setFavorite([item.id], !item.favorite) } label: {
                        Label(item.favorite ? "Retirer" : "Favori", systemImage: item.favorite ? "star.slash" : "star.fill")
                    }
                    .tint(.gold)
                }
            }
            .contextMenu {
                if state != .trashed { menu }
            }
    }

    @ViewBuilder
    private var menu: some View {
        if let copying = item.kind.copying {
            Button { copySecret(orSay: copying.missing) } label: { Label(copying.label, systemImage: "doc.on.doc") }
        }
        if item.kind == .login, !item.subtitle.isEmpty {
            Button {
                Clipboard.copyPublic(item.subtitle)
                toasts.show("Identifiant copié", symbol: "person.fill")
            } label: {
                Label("Copier l'identifiant", systemImage: "person")
            }
        }
        if item.hasOtp {
            Button { copyCode() } label: { Label("Copier le code de validation", systemImage: "clock.badge.checkmark") }
        }
        Button { actions.duplicate(item.id) } label: { Label("Dupliquer", systemImage: "plus.square.on.square") }
        MoveMenu(ids: [item.id], home: item.vault)
    }

    private func copySecret(orSay missing: String) {
        actions.run {
            guard let secret = try await vault.item(item.id).payload.copied else {
                return toasts.show(missing, symbol: "key.slash")
            }
            await vault.copySecret(secret, of: item.id, settings, toasts)
        }
    }

    private func copyCode() {
        actions.run {
            // Autorisé d'abord : le temps de s'authentifier, un code aurait expiré, et un code à compteur
            // demandé sans être copié serait perdu.
            guard await vault.authorize(.copy, reason: "Copiez le code de validation") else { return }
            let code = switch try await vault.code(item.id) {
            case .timed(let code, _, _): code
            case .onDemand: try await vault.nextCode(item.id)
            }
            Clipboard.copy(code, policy: settings.policy)
            Haptics.success()
            toasts.show("Code copié", symbol: "doc.on.doc.fill")
            await vault.noteSecretAccess(item.id)
        }
    }
}

// MARK: - Sélection

/// Ce qui se fait aux entrées choisies.
private struct SelectionBar: View {
    let state: ItemState
    let items: [ItemSummary]
    let purge: ([UUID]) -> Void
    let organize: ([UUID]) -> Void
    let backUp: ([UUID]) -> Void
    let onDone: () -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts

    private var ids: [UUID] { items.map(\.id) }
    private var actions: ItemActions { ItemActions(vault, toasts) }

    var body: some View {
        VStack(spacing: 6) {
            Text(items.isEmpty ? "Choisissez des entrées" : counted(items.count, "entrée choisie", "entrées choisies"))
                .font(.footnote.weight(.semibold))
                .foregroundStyle(Color.textSecondary)
                .contentTransition(.numericText())
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 4) { buttons }.padding(.horizontal, 8)
            }
            .disabled(items.isEmpty)
            .opacity(items.isEmpty ? 0.5 : 1)
        }
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity)
        .background(.ultraThinMaterial)
        .overlay(alignment: .top) { Divider().overlay(Color.line) }
    }

    @ViewBuilder
    private var buttons: some View {
        if state == .trashed {
            button("Remettre", "arrow.uturn.backward") {
                actions.putBack(ids)
                onDone()
            }
            button("Effacer", "trash.slash", tint: .danger) { purge(ids) }
        } else {
            let isFavorite = !items.isEmpty && items.allSatisfy(\.favorite)
            button(isFavorite ? "Retirer" : "Favori", isFavorite ? "star.slash" : "star") {
                actions.setFavorite(ids, !isFavorite)
                onDone()
            }
            if vault.vaults.count > 1 {
                let homes = Set(items.map(\.vault))
                MoveMenu(ids: ids, home: homes.count == 1 ? homes.first : nil, isInBar: true, onMove: onDone)
            }
            button("Ranger", "folder.badge.gearshape") { organize(ids) }
            button(state == .archived ? "Désarchiver" : "Archiver", "archivebox") {
                actions.setArchived(ids, state != .archived)
                onDone()
            }
            button("Sauvegarder", "lock.doc") { backUp(ids) }
            button("Supprimer", "trash", tint: .danger) { actions.trash(ids) { onDone() } }
        }
    }

    private func button(_ title: String, _ symbol: String, tint: Color = .ember, action: @escaping () -> Void) -> some View {
        Button(action: action) { Label(title, systemImage: symbol) }
            .labelStyle(BarLabelStyle())
            .tint(tint)
    }
}

/// Le symbole au-dessus du mot, pour la barre de sélection.
struct BarLabelStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        VStack(spacing: 4) {
            configuration.icon.font(.title3)
            configuration.title.font(.caption)
        }
        .fixedSize()
        .padding(.horizontal, 10)
        .frame(minWidth: 64, minHeight: 48)
        .contentShape(Rectangle())
    }
}

/// La sauvegarde chiffrée de ces seules entrées. Son contenu peut encore se compléter.
struct ItemBackupView: View {
    let ids: [UUID]

    var body: some View {
        ForgeSheet(title: "Sauvegarder", close: "Fermer") {
            CreateBackupPane(plan: BackupPlan(extent: .chosen, selection: BackupSelection(items: Set(ids))))
        }
    }
}

// MARK: - Ranger

/// Les étiquettes et le dossier de plusieurs entrées à la fois.
private struct OrganizeSheet: View {
    let ids: [UUID]
    let onDone: () -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.dismiss) private var dismiss
    @State private var items: [ItemSummary] = []
    @State private var facets = ItemFacets()
    @State private var newTag = ""
    @State private var newFolder = ""

    private var actions: ItemActions { ItemActions(vault, toasts) }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    AdaptiveRow {
                        TextField("Nouvelle étiquette", text: $newTag, prompt: .hint("Nouvelle étiquette"))
                            .onSubmit(addTag)
                        Button("Ajouter", action: addTag).disabled(newTag.trimmed.isEmpty)
                    }
                    ForEach(facets.tags, id: \.self) { tag in tagRow(tag) }
                } header: {
                    Text("Étiquettes").formNote()
                } footer: {
                    Text("Une étiquette cochée est sur toutes les entrées choisies.").formNote()
                }
                Section {
                    AdaptiveRow {
                        TextField("Nouveau dossier", text: $newFolder, prompt: .hint("Nouveau dossier (Travail/Clients)"))
                            .onSubmit(useFolder)
                        Button("Ranger", action: useFolder).disabled(newFolder.trimmed.isEmpty)
                    }
                    ForEach(facets.folders, id: \.self) { folder in folderRow(folder, folder, "folder.fill") }
                    if items.contains(where: { !$0.folder.isEmpty }) { folderRow("", "Sans dossier", "folder.badge.minus") }
                } header: {
                    Text("Dossier").formNote()
                }
            }
            .scrollContentBackground(.hidden)
            .background(Color.ink)
            .navigationTitle(counted(ids.count, "entrée", "entrées"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Terminé") {
                        dismiss()
                        onDone()
                    }
                    .bold()
                }
            }
        }
        .presentationDragIndicator(.visible)
        .showsToasts()
        .task(id: vault.revision) { await load() }
    }

    private func load() async {
        let ids = Set(ids)
        guard let all = try? await vault.items(ItemListing(state: .all).query()),
              let facets = try? await vault.facets(.all), !Task.isCancelled
        else { return }
        items = all.filter { ids.contains($0.id) }
        self.facets = facets
    }

    private func tagRow(_ tag: String) -> some View {
        let isOnAll = !items.isEmpty && items.allSatisfy { $0.tags.contains(tag) }
        return Button {
            actions.run {
                if isOnAll { try await vault.removeTag(tag, from: ids) } else { try await vault.addTag(tag, to: ids) }
            }
        } label: {
            HStack {
                Label(tag, systemImage: "tag.fill").foregroundStyle(Color.textPrimary)
                Spacer()
                if isOnAll {
                    Image(systemName: "checkmark").foregroundStyle(Color.ember)
                } else if items.contains(where: { $0.tags.contains(tag) }) {
                    Image(systemName: "minus").foregroundStyle(Color.textSecondary).accessibilityLabel("Sur certaines")
                }
            }
        }
        .accessibilityAddTraits(isOnAll ? .isSelected : [])
    }

    private func folderRow(_ folder: String, _ title: String, _ symbol: String) -> some View {
        let isHere = !items.isEmpty && items.allSatisfy { $0.folder == folder }
        return Button { move(to: folder) } label: {
            HStack {
                Label(title, systemImage: symbol).foregroundStyle(Color.textPrimary)
                Spacer()
                if isHere { Image(systemName: "checkmark").foregroundStyle(Color.ember) }
            }
        }
        .accessibilityAddTraits(isHere ? .isSelected : [])
    }

    private func addTag() {
        let tag = newTag.trimmed
        guard !tag.isEmpty else { return }
        actions.run {
            try await vault.addTag(tag, to: ids)
            newTag = ""
        }
    }

    private func useFolder() {
        let folder = newFolder.trimmed
        guard !folder.isEmpty else { return }
        newFolder = ""
        move(to: folder)
    }

    private func move(to folder: String) {
        let isOne = ids.count == 1
        let done = folder.isEmpty
            ? (isOne ? "Sortie de son dossier" : "Sorties de leur dossier")
            : "\(isOne ? "Rangée" : "Rangées") dans «\u{A0}\(folder)\u{A0}»"
        actions.run(done, symbol: "folder.fill") {
            try await vault.setFolder(folder, of: ids)
        }
    }
}
