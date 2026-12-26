import Foundation
import Observation

// Les rappels : coffre fermé, iOS dit qu'une échéance approche. Seuls des jours et des natures neutres sortent du
// coffre (`KeyForgeSession.reminders`) : ni titre, ni site, ni nom, ni nombre.

/// Un rappel tel qu'iOS le gardera : un jour, l'heure de tous, et une phrase neutre.
struct PlannedReminder: Equatable, Sendable {
    /// Neuf heures, pour tous.
    static let hour = 9

    /// L'année, le mois, le jour et l'heure, à l'heure de l'appareil.
    var at: DateComponents
    var text: String

    init(_ day: ReminderDay) {
        // Le cœur compte dans ce calendrier, quel que soit celui de l'appareil.
        at = DateComponents(calendar: Calendar(identifier: .gregorian), year: Int(day.year), month: Int(day.month), day: Int(day.day), hour: Self.hour)
        text = day.kinds.map(\.sentence).joined(separator: " ")
    }
}

extension ReminderKind {
    var sentence: String {
        switch self {
        case .expiresToday: "Une échéance tombe aujourd'hui."
        case .expiresInWeek: "Une échéance tombe dans une semaine."
        case .expiresInMonth: "Une échéance tombe dans trente jours."
        case .rotationDue: "Un renouvellement est prévu aujourd'hui."
        case .backupDue: "Votre sauvegarde est à refaire."
        }
    }
}

extension TimeZone {
    /// Le décalage de l'heure locale maintenant, puis à chaque changement d'heure : le cœur compte en jours d'ici.
    /// Vingt changements couvrent dix ans, et tout est refait à chaque ouverture.
    func reminderShifts(from now: Date = Date()) -> [ZoneShift] {
        var shifts: [ZoneShift] = [], next: Date? = now
        while let date = next, shifts.count <= 20 {
            shifts.append(ZoneShift(from: date, utcOffsetMinutes: Int32(secondsFromGMT(for: date) / 60)))
            // Certaines plateformes rendent l'instant même qu'on leur donne.
            next = nextDaylightSavingTimeTransition(after: date).flatMap { $0 > date ? $0 : nil }
        }
        return shifts
    }
}

/// Ce qu'iOS permet.
enum ReminderPermission: Sendable {
    case unasked, granted, refused
}

/// Les notifications de l'appareil. `SystemReminders` dans l'app ; une liste en mémoire dans les tests.
protocol ReminderCenter: Sendable {
    func permission() async -> ReminderPermission
    /// Pose la question d'iOS, une seule fois dans la vie de l'app. Vrai : accordé.
    func requestPermission() async -> Bool
    /// Remplace tous les rappels, montrés compris, par ceux-ci.
    func replaceAll(with plan: [PlannedReminder]) async
}

/// Un rappel touché : l'app s'ouvre sur l'accueil. Retenu jusqu'à ce qu'une fenêtre le prenne, l'app étant peut-être
/// en train de se lancer.
@MainActor
@Observable
final class ReminderTap {
    private(set) var isWaiting = false

    func note() { isWaiting = true }

    /// Vrai une seule fois par rappel touché.
    func take() -> Bool {
        defer { isWaiting = false }
        return isWaiting
    }
}

/// Un appareil sans notifications.
struct NoReminders: ReminderCenter {
    func permission() async -> ReminderPermission { .unasked }
    func requestPermission() async -> Bool { false }
    func replaceAll(with plan: [PlannedReminder]) async {}
}

/// Tient les rappels d'iOS à jour. Un coffre fermé garde les derniers ; coupés, ou le coffre effacé, il n'en reste
/// aucun.
@MainActor
final class ReminderPlanner {
    private let settings: AppSettings
    private let center: any ReminderCenter
    /// Le dernier remplacement demandé : un autre attend sa fin, et le dernier demandé l'emporte.
    private var last: Task<Void, Never>?

    init(settings: AppSettings, center: any ReminderCenter) {
        (self.settings, self.center) = (settings, center)
    }

    func permission() async -> ReminderPermission { await center.permission() }

    /// Refait tout d'après le coffre ouvert. `read` échoue si le coffre se ferme : les derniers rappels restent.
    func replan(_ read: () async throws -> [ReminderDay]) async {
        guard settings.reminders, let days = try? await read(), settings.reminders else { return }
        await replace(with: days.map(PlannedReminder.init))
    }

    /// Active les rappels, après la question d'iOS si elle n'a jamais été posée. Faux : iOS les refuse, et le
    /// réglage reste coupé.
    func turnOn() async -> Bool {
        let isAllowed = switch await center.permission() {
        case .granted: true
        case .refused: false
        case .unasked: await center.requestPermission()
        }
        if isAllowed { settings.reminders = true }
        return isAllowed
    }

    func turnOff() async {
        settings.reminders = false
        await clear()
    }

    /// Plus aucun rappel. Le réglage ne change pas : un nouveau coffre aura les siens.
    func clear() async { await replace(with: []) }

    private func replace(with plan: [PlannedReminder]) async {
        let task = Task { [last, center] in
            await last?.value
            await center.replaceAll(with: plan)
        }
        last = task
        await task.value
    }
}
