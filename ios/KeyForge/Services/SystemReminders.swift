import Foundation
import UserNotifications

/// Les notifications locales d'iOS. Rien ne part sur le réseau, et rien d'autre de l'app n'y touche.
final class SystemReminders: NSObject, ReminderCenter, UNUserNotificationCenterDelegate {
    private let tap: ReminderTap

    /// À créer avant la fin du lancement : iOS dit alors aussi quel rappel l'a lancée.
    init(tap: ReminderTap) {
        self.tap = tap
        super.init()
        UNUserNotificationCenter.current().delegate = self
    }

    func permission() async -> ReminderPermission {
        switch await UNUserNotificationCenter.current().notificationSettings().authorizationStatus {
        case .notDetermined: .unasked
        case .denied: .refused
        default: .granted
        }
    }

    func requestPermission() async -> Bool {
        (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])) ?? false
    }

    func replaceAll(with plan: [PlannedReminder]) async {
        let center = UNUserNotificationCenter.current()
        center.removeAllPendingNotificationRequests()
        center.removeAllDeliveredNotifications()
        for (index, reminder) in plan.enumerated() {
            let content = UNMutableNotificationContent()
            content.body = reminder.text
            content.sound = .default
            // Un jour déjà passé, neuf heures sonnées, ne se déclenche jamais.
            let trigger = UNCalendarNotificationTrigger(dateMatching: reminder.at, repeats: false)
            // Un rappel refusé n'empêche pas les autres.
            try? await center.add(UNNotificationRequest(identifier: "rappel-\(index)", content: content, trigger: trigger))
        }
    }

    // MARK: UNUserNotificationCenterDelegate

    func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        Task { @MainActor [tap] in
            tap.note()
            completionHandler()
        }
    }

    /// L'app ouverte montre aussi le rappel : il ne dit rien de plus qu'ailleurs.
    func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([.banner, .list])
    }
}
