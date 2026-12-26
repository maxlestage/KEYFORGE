import Foundation

// Ce que les écrans de Récupération disent du cœur, et ce qu'ils décident sans rien dessiner.

/// La sauvegarde à faire.
struct BackupPlan: Equatable, Sendable {
    enum Extent: CaseIterable, Identifiable, Sendable {
        case complete, chosen, archive

        var id: Self { self }

        var title: String {
            switch self {
            case .complete: "Complète"
            case .chosen: "Choisie"
            case .archive: "Archive"
            }
        }

        var detail: String {
            switch self {
            case .complete: "Coffres, codes, fichiers joints, identités, contacts, projets et réglages, sans les versions passées."
            case .chosen: "Les coffres et les éléments que vous choisissez, avec ce qu'il leur faut pour être restaurés seuls."
            case .archive: "Tout, avec l'historique de chaque entrée. Le fichier est plus gros."
            }
        }

        var symbol: String {
            switch self {
            case .complete: "shippingbox.fill"
            case .chosen: "checklist"
            case .archive: "archivebox.fill"
            }
        }
    }

    var extent = Extent.complete
    var selection = BackupSelection()
    /// La phrase demande plus de calcul, donc coûte plus cher à deviner.
    var isReinforced = false

    /// Faux : rien n'est choisi, le cœur refuserait.
    var hasContent: Bool { extent != .chosen || selection != BackupSelection() }

    func request(withoutDamagedFiles: Bool) -> BackupRequest {
        let scope: BackupScope = switch extent {
        case .complete: .complete
        case .chosen: .selective(selection)
        case .archive: .archive
        }
        return BackupRequest(
            scope: scope, cost: isReinforced ? .high : .standard, withoutDamagedFiles: withoutDamagedFiles
        )
    }
}

/// La phrase d'une nouvelle sauvegarde. Tapée sans se voir, elle se tape deux fois : une faute de frappe
/// donnerait un fichier que personne ne rouvrirait, et la relecture, faite avec la même faute, dirait « bon ».
struct NewBackupPhrase: Equatable {
    /// Le moins que le cœur accepte.
    static let shortest = 8

    var phrase: SecretString = ""
    var again: SecretString = ""
    /// L'utilisateur la voit.
    var isShown = false
    /// Celle tirée au sort : elle garde l'entropie de son tirage tant qu'elle n'est pas retouchée.
    private(set) var forged: ForgedSecret?
    /// Celle qui se lisait quand le délai l'a masquée.
    private var seen: SecretString?

    /// Vrai s'il faut la retaper : ni vue, ni tirée au sort.
    var asksAgain: Bool { !isShown && !isForged && seen != phrase }
    var isLongEnough: Bool { phrase.value.unicodeScalars.count >= Self.shortest }
    /// La seconde ne dit pas la même chose que la première.
    var differs: Bool { asksAgain && !again.isEmpty && again != phrase }
    var isReady: Bool { isLongEnough && (!asksAgain || again == phrase) }

    /// La solidité de son tirage. `nil` : elle est tapée.
    var forgedStrength: StrengthReading? { isForged ? forged?.strength : nil }

    private var isForged: Bool { forged?.value == phrase }

    /// Le délai va la masquer sans qu'on l'ait demandé : elle a été vue. Retouchée ensuite, elle se retape.
    mutating func willMask() { if isShown { seen = phrase } }

    /// Une phrase tirée au sort, montrée pour être notée.
    mutating func forge() {
        let options = PassphraseOptions(wordCount: 6, separator: .hyphen, capitalize: true, includeNumber: true)
        guard let new = try? forgeSecret(recipe: options.recipe) else { return }
        (forged, phrase, again, isShown) = (new, new.value, "", true)
    }
}

extension BackupSelection {
    /// « 2 coffres, 1 contact et les réglages ».
    var summary: String {
        var parts: [String] = []
        func add(_ count: Int, _ one: String, _ many: String) {
            if count > 0 { parts.append(counted(count, one, many)) }
        }
        add(vaults.count, "coffre", "coffres")
        add(items.count, "entrée", "entrées")
        add(identities.count, "identité", "identités")
        add(contacts.count, "contact", "contacts")
        add(projects.count, "projet", "projets")
        if settings { parts.append("les réglages") }
        guard let last = parts.last else { return "Rien n'est choisi" }
        return parts.count == 1 ? last : parts.dropLast().joined(separator: ", ") + " et " + last
    }
}

extension BackupMode {
    var label: String {
        switch self {
        case .complete: "Sauvegarde complète"
        case .selective: "Sauvegarde choisie"
        case .archive: "Archive"
        }
    }
}

extension BackupRecord {
    /// « 48 entrées · 1,2 Mo ».
    var contents: String {
        counted(Int(clamping: items), "entrée", "entrées") + " · " + fileSize(size)
    }
}

extension BackupReport {
    /// Vrai si tout ce que le coffre contenait y est, historique compris : elle permet d'y revenir. Une
    /// sauvegarde choisie, ou sans un fichier endommagé, ne le permet pas.
    var holdsEverything: Bool { record.mode == .archive && omitted.isEmpty && waitingMessages == 0 }

    /// Ce qui n'est pas dans la sauvegarde, et que l'utilisateur croirait y trouver. `nil` : rien.
    var waitingNote: String? {
        guard waitingMessages > 0 else { return nil }
        let count = Int(clamping: waitingMessages)
        return counted(count, "message reçu attend", "messages reçus attendent")
            + " d'être rangé\(count > 1 ? "s" : "")\u{A0}: \(count > 1 ? "ils ne sont" : "il n'est") pas dans cette sauvegarde. "
            + "Ouvrez Partage, rangez-\(count > 1 ? "les" : "le"), puis refaites une sauvegarde."
    }
}

extension RestoreChanges {
    /// Vrai si restaurer fait disparaître, ou recouvre, quelque chose que ce coffre a maintenant.
    var losesContent: Bool { !deleted.isEmpty || summary.replaced > 0 || settings }

    /// Ce qui serait effacé en plus des entrées, une ligne par genre. Une clé part avec son identité.
    var otherDeletions: [(label: String, symbol: String)] {
        let kinds: [(RecordKind, String, String, String)] = [
            (.vault, "coffre", "coffres", "lock.shield.fill"),
            (.file, "fichier joint", "fichiers joints", "doc.fill"),
            (.revision, "version passée", "versions passées", "clock.arrow.circlepath"),
            (.identity, "identité", "identités", "person.text.rectangle.fill"),
            (.contact, "contact", "contacts", "person.2.fill"),
            (.project, "projet", "projets", "curlybraces"),
        ]
        return kinds.compactMap { kind, one, many, symbol in
            let count = deleted.count { $0.kind == kind }
            return count > 0 ? (counted(count, one, many), symbol) : nil
        }
    }

    /// Ce que la sauvegarde contient et qui ne reviendra pas, faute de ce dont il dépend. Le reste de
    /// `skipped` est déjà en place.
    var lostRecords: [String] {
        func line(_ reason: RecordSkipReason, _ one: String, _ many: String) -> String? {
            let count = skipped.count { $0.reason == reason }
            return count > 0 ? counted(count, one, many) : nil
        }
        return [
            line(
                .missingVault, "élément ne sera pas restauré\u{A0}: son coffre n'est ni dans la sauvegarde, ni ici.",
                "éléments ne seront pas restaurés\u{A0}: leur coffre n'est ni dans la sauvegarde, ni ici."
            ),
            line(
                .missingItem, "version passée ne sera pas restaurée\u{A0}: son entrée n'existe plus nulle part.",
                "versions passées ne seront pas restaurées\u{A0}: leur entrée n'existe plus nulle part."
            ),
            line(
                .missingIdentity, "clé privée ne sera pas restaurée\u{A0}: son identité n'existe plus nulle part.",
                "clés privées ne seront pas restaurées\u{A0}: leur identité n'existe plus nulle part."
            ),
        ].compactMap { $0 }
    }
}

/// Ce qu'une restauration ferait, et les entrées qu'elle effacerait, à nommer avant de confirmer.
struct RestoreOutlook: Equatable, Sendable {
    var changes: RestoreChanges
    /// Par titre, corbeille comprise.
    var deletedItems: [ItemSummary] = []
}

extension KeyForgeSession {
    func restoreOutlook(
        of backup: OpenedBackup, _ strategy: RestoreStrategy, tracker: OperationTracker? = nil
    ) throws -> RestoreOutlook {
        let changes = try previewRestore(backup: backup, strategy: strategy, tracker: tracker)
        let deleted = Set(changes.deleted.filter { $0.kind == .item }.map(\.id))
        guard !deleted.isEmpty else { return RestoreOutlook(changes: changes) }
        let items = try self.items(query: ItemQuery(filter: ItemFilter(state: .all), sort: .title))
        return RestoreOutlook(changes: changes, deletedItems: items.filter { deleted.contains($0.id) })
    }
}

/// « 1,2 Mo ».
func fileSize(_ bytes: UInt64) -> String { Int64(clamping: bytes).formatted(.byteCount(style: .file)) }

extension BackupPreview {
    /// Ce que la sauvegarde contient, une ligne par genre présent.
    var lines: [(label: String, symbol: String)] {
        var lines: [(String, String)] = []
        func add(_ count: UInt64, _ one: String, _ many: String, _ symbol: String) {
            if count > 0 { lines.append((counted(Int(clamping: count), one, many), symbol)) }
        }
        add(UInt64(vaults.count), "coffre", "coffres", "lock.shield.fill")
        add(items, "entrée", "entrées", "key.fill")
        add(trashed, "entrée à la corbeille", "entrées à la corbeille", "trash.fill")
        add(revisions, "version passée", "versions passées", "clock.arrow.circlepath")
        add(files, "fichier joint", "fichiers joints", "doc.fill")
        add(identities, "identité", "identités", "person.text.rectangle.fill")
        add(contacts, "contact", "contacts", "person.2.fill")
        add(projects, "projet", "projets", "curlybraces")
        if hasSettings { lines.append(("Les réglages", "gearshape.fill")) }
        add(UInt64(missing.count), "renvoi vers un élément absent", "renvois vers des éléments absents", "questionmark.circle.fill")
        return lines
    }
}

// MARK: - Importer

/// Une colonne d'un CSV que l'utilisateur désigne.
enum CsvField: CaseIterable, Identifiable {
    case title, url, username, password, otp, notes, folder, tags, favorite

    var id: Self { self }

    var label: String {
        switch self {
        case .title: "Titre"
        case .url: "Site web"
        case .username: "Identifiant"
        case .password: "Mot de passe"
        case .otp: "Code de validation"
        case .notes: "Notes"
        case .folder: "Dossier"
        case .tags: "Étiquettes"
        case .favorite: "Favori"
        }
    }

    var column: WritableKeyPath<CsvColumnMap, Int?> {
        switch self {
        case .title: \.title
        case .url: \.url
        case .username: \.username
        case .password: \.password
        case .otp: \.otp
        case .notes: \.notes
        case .folder: \.folder
        case .tags: \.tags
        case .favorite: \.favorite
        }
    }
}

extension CsvColumns {
    /// Le nom d'une colonne. Sans en-tête, la première ligne est une entrée : ses secrets ne se montrent
    /// pas ici.
    func name(_ index: Int, hasHeader: Bool) -> String {
        let name = hasHeader && names.indices.contains(index)
            ? names[index].trimmingCharacters(in: .whitespacesAndNewlines) : ""
        return name.isEmpty ? "Colonne \(index + 1)" : name
    }
}

extension CsvColumnMap {
    /// Désigne une colonne. Une colonne ne sert qu'une fois.
    mutating func assign(_ index: Int?, to field: CsvField) {
        if let index {
            for other in CsvField.allCases where self[keyPath: other.column] == index {
                self[keyPath: other.column] = nil
            }
        }
        self[keyPath: field.column] = index
    }

    /// Vrai si le cœur a de quoi faire des entrées.
    var isUsable: Bool { CsvField.allCases.contains { self[keyPath: $0.column] != nil } }
}

extension ImportPreview {
    func entries(_ status: ImportStatus) -> [ImportLine] { lines.filter { $0.status == status } }

    /// Le nombre d'entrées qui entreraient.
    func count(keepingDuplicates: Bool) -> Int {
        entries(.new).count + (keepingDuplicates ? entries(.duplicate).count : 0)
    }
}

extension ImportOutcome {
    /// « 12 entrées importées, 3 doublons écartés ».
    var summary: String {
        var parts = [counted(created.count, "entrée importée", "entrées importées")]
        if duplicates > 0 { parts.append(counted(duplicates, "doublon écarté", "doublons écartés")) }
        if incomplete > 0 { parts.append(counted(incomplete, "entrée incomplète laissée", "entrées incomplètes laissées")) }
        return parts.joined(separator: ", ")
    }
}

// MARK: - Exporter

extension PlaintextFormat {
    var title: String {
        switch self {
        case .csv: "CSV"
        case .json: "JSON"
        }
    }

    var detail: String {
        switch self {
        case .csv: "Le format de l'app Mots de passe d'Apple, que tous les gestionnaires lisent. Ce qui n'y a pas de colonne va dans les notes."
        case .json: "Le format de KeyForge\u{A0}: tout le contenu des entrées, sauf les fichiers joints."
        }
    }
}

extension PlaintextExport {
    /// Ce qu'il faut savoir du fichier avant de s'en servir.
    var remarks: [String] {
        var lines: [String] = []
        if !flattened.isEmpty {
            lines.append("\(counted(flattened.count, "entrée a une partie de son contenu dans", "entrées ont une partie de leur contenu dans")) les notes, faute de colonne.")
        }
        if !documents.isEmpty {
            lines.append("\(counted(documents.count, "document y figure sans son fichier", "documents y figurent sans leur fichier")).")
        }
        if !formulaLike.isEmpty {
            lines.append("\(counted(formulaLike.count, "entrée commence", "entrées commencent")) comme une formule\u{A0}: n'ouvrez pas ce fichier dans un tableur.")
        }
        return lines
    }
}
