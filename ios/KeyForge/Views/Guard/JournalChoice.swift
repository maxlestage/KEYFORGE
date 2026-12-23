import Foundation

/// Ce que l'on choisit de voir du journal.
struct JournalChoice: Equatable, Sendable {
    enum Period: String, CaseIterable, Identifiable, Sendable {
        case today, week, month, all

        var id: Self { self }

        var label: String {
            switch self {
            case .today: "Aujourd'hui"
            case .week: "7 derniers jours"
            case .month: "30 derniers jours"
            case .all: "Tout"
            }
        }

        /// Le premier instant montré : minuit, pour ne pas couper une journée en deux.
        func start(now: Date, calendar: Calendar) -> Date? {
            let days: Int? = switch self {
            case .today: 0
            case .week: 6
            case .month: 29
            case .all: nil
            }
            return days.flatMap { calendar.date(byAdding: .day, value: -$0, to: calendar.startOfDay(for: now)) }
        }
    }

    /// Le nombre de lignes lues d'un coup. Le cœur en garde 2 000 au plus.
    static let page = 100

    var category: EventCategory?
    var severity = EventSeverity.info
    var period = Period.all
    var limit = Self.page

    /// Vrai si le choix cache quelque chose.
    var isFiltering: Bool { category != nil || severity != .info || period != .all }

    func filter(now: Date = Date(), calendar: Calendar = .current) -> JournalFilter {
        JournalFilter(
            category: category, minSeverity: severity == .info ? nil : severity,
            from: period.start(now: now, calendar: calendar), limit: limit
        )
    }
}

/// Une page du journal, son résumé, et le nom de ce qu'elle cite.
struct JournalPage: Equatable, Sendable {
    struct Day: Equatable, Identifiable, Sendable {
        var start: Date
        var entries: [JournalEntry]
        var id: Date { start }
    }

    var entries: [JournalEntry]
    var summary: JournalSummary
    var names: [UUID: NamedSubject]
    /// Vrai si des lignes plus anciennes attendent.
    var hasMore: Bool

    /// Du plus récent au plus ancien.
    func days(calendar: Calendar = .current) -> [Day] {
        var days: [Day] = []
        for entry in entries {
            let start = calendar.startOfDay(for: entry.at)
            if days.last?.start == start {
                days[days.count - 1].entries.append(entry)
            } else {
                days.append(Day(start: start, entries: [entry]))
            }
        }
        return days
    }

    /// Les événements les plus fréquents : « 12 × Secret révélé ou copié ».
    func highlights(_ count: Int = 3) -> [String] {
        summary.byKind.prefix(count).map { "\($0.count.formatted()) × \(Self.labels[$0.kind] ?? "")" }
    }

    private static let labels = Dictionary(journalEvents().map { ($0.kind, $0.label) }) { first, _ in first }
}

extension KeyForgeSession {
    func journalPage(_ choice: JournalChoice, now: Date = Date()) throws -> JournalPage {
        var filter = choice.filter(now: now)
        // Une ligne de plus que la page dit s'il en reste.
        filter.limit = choice.limit + 1
        let found = try journal(filter: filter)
        filter.limit = nil
        let summary = try journalSummary(
            filter: filter, utcOffsetMinutes: Int32(TimeZone.current.secondsFromGMT(for: now) / 60)
        )
        let entries = Array(found.prefix(choice.limit))
        return JournalPage(
            entries: entries, summary: summary, names: try names(of: Set(entries.compactMap(\.subject))),
            hasMore: found.count > entries.count
        )
    }
}

extension JournalEntry {
    /// Ce que la ligne précise : le nom de l'élément, un nombre de fois, une quantité.
    func detail(_ names: [UUID: NamedSubject]) -> String? {
        var parts: [String] = []
        if let subject, let named = names[subject] { parts.append(named.name) }
        if let count = count.map({ Int(clamping: $0) }), count > 1 || (!isRepetition && subject == nil) {
            parts.append(isRepetition ? "\(count.formatted()) fois" : counted(count, quantity.one, quantity.many))
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private var quantity: (one: String, many: String) {
        switch kind {
        case .journalCleared: ("ligne", "lignes")
        case .itemCreated, .itemUpdated, .itemTrashed, .itemRestored, .itemPurged, .imported, .exported, .vaultDeleted:
            ("entrée", "entrées")
        case .synced: ("changement", "changements")
        default: ("élément", "éléments")
        }
    }
}

extension EventCategory {
    var label: String {
        switch self {
        case .access: "Ouvertures"
        case .items: "Entrées et coffres"
        case .usage: "Usage des secrets"
        case .backup: "Sauvegardes et exports"
        case .identity: "Identités et contacts"
        case .share: "Partage"
        case .security: "Clés et réglages"
        }
    }

    var symbol: String {
        switch self {
        case .access: "lock.fill"
        case .items: "tray.full.fill"
        case .usage: "eye.fill"
        case .backup: "externaldrive.fill"
        case .identity: "person.text.rectangle.fill"
        case .share: "paperplane.fill"
        case .security: "key.fill"
        }
    }
}

extension EventSeverity {
    /// À partir de cette attention.
    var filterLabel: String {
        switch self {
        case .info: "Tout"
        case .notice: "À remarquer"
        case .warning: "Refus et anomalies"
        }
    }
}
