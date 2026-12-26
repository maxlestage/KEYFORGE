import AVFoundation
import LocalAuthentication
import SwiftUI

/// Ce que KeyForge peut atteindre hors de lui-même : ce qu'iOS lui accorde, et ce que vous avez activé.
/// Chaque ligne dit où elle en est, et mène à ce qui la change.
struct AccessSection: View {
    let open: (ControlRoute) -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.openURL) private var openURL
    /// `nil` : pas encore lu.
    @State private var access: SystemAccess?

    var body: some View {
        Section {
            ForEach(access?.lines(sync: vault.status?.sync ?? SyncStatus()) ?? []) { line in
                ControlRow(
                    title: line.title, detail: line.detail, symbol: line.symbol, color: line.isRefused ? .warning : .ember,
                    action: line.link.map { link in { follow(link) } }
                )
            }
        } header: {
            Text("Accès").formNote()
        } footer: {
            Text("KeyForge ne demande rien d'autre à iOS, sauf de coller un texte quand vous touchez «\u{A0}Coller\u{A0}». Un fichier ou une photo ne lui arrive que si vous le choisissez.").formNote()
        }
        .listRowBackground(Color.surface)
        // Au retour des Réglages d'iOS, l'état est relu.
        .task(id: scenePhase) {
            if access == nil { access = .now() }
            guard scenePhase == .active else { return }
            var access = SystemAccess.now()
            access.fillsPasswords = await AutoFillProvider.isEnabled()
            access.notifications = await vault.reminderPermission()
            self.access = access
        }
    }

    private func follow(_ link: SystemAccess.Link) {
        switch link {
        case .page(let route): open(route)
        case .systemSettings:
            if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
        }
    }
}

private extension SystemAccess {
    /// Ce qui se lit tout de suite, sans rien demander à l'utilisateur.
    static func now() -> SystemAccess {
        SystemAccess(camera: camera, biometry: biometry)
    }

    private static var camera: Camera {
        switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized: .allowed
        case .denied: .refused
        case .restricted: .restricted
        default: .unasked
        }
    }

    private static var biometry: Biometry {
        let context = LAContext()
        var error: NSError?
        let canUse = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error)
        let name: String? = switch context.biometryType {
        case .faceID: "Face ID"
        case .touchID: "Touch ID"
        case .opticID: "Optic ID"
        default: nil
        }
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: nil) else { return .noPasscode }
        guard let name else { return .unused }
        // Trop d'essais ratés : elle revient après le code.
        if canUse || error?.code == LAError.biometryLockout.rawValue { return .allowed(name) }
        return error?.code == LAError.biometryNotAvailable.rawValue ? .refused(name) : .unused
    }
}
