import SwiftUI

/// Les rappels d'échéance : coupés tant qu'on ne les demande pas. La question d'iOS ne vient qu'à ce moment-là.
struct RemindersSection: View {
    @Environment(AppSettings.self) private var settings
    @Environment(VaultStore.self) private var vault
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.openURL) private var openURL
    @State private var permission: ReminderPermission?
    /// On vient de les demander, et iOS a dit non.
    @State private var wasRefused = false
    @State private var isChanging = false

    var body: some View {
        Section {
            OptionToggle(
                title: "Rappeler les échéances",
                detail: "Une notification à \(PlannedReminder.hour) h pour une échéance, un renouvellement ou une sauvegarde à refaire.",
                isOn: Binding(get: { settings.reminders }, set: change)
            )
            .disabled(isChanging)
            if permission == .refused, settings.reminders || wasRefused {
                RemarkLine.warning("iOS refuse les notifications de KeyForge\u{A0}: aucun rappel ne peut s'afficher. Autorisez-les dans ses réglages, puis revenez ici.", symbol: "bell.slash.fill")
                Button("Ouvrir les réglages de notification") {
                    if let url = URL(string: UIApplication.openNotificationSettingsURLString) { openURL(url) }
                }
            }
        } header: {
            Text("Rappels").formNote()
        } footer: {
            Text("Ils ne disent ni quoi, ni où, ni combien\u{A0}: seulement qu'il est temps d'ouvrir KeyForge. iOS les garde sur cet appareil, coffre fermé compris\u{202F}; ils se mettent à jour à chaque ouverture du coffre.").formNote()
        }
        .tint(.ember)
        .listRowBackground(Color.surface)
        // Au retour des Réglages d'iOS, l'autorisation est relue.
        .task(id: scenePhase) {
            if scenePhase == .active { permission = await vault.reminderPermission() }
        }
    }

    private func change(_ isOn: Bool) {
        isChanging = true
        Task {
            defer { isChanging = false }
            let isDone = await vault.setReminders(isOn)
            permission = await vault.reminderPermission()
            wasRefused = !isDone
            if isDone { Haptics.success() } else { Haptics.warning() }
        }
    }
}
