import Foundation

// Les réglages de confidentialité, un à un : leur valeur, leurs choix, et ce qu'un changement fait à la
// protection. Les bornes, les noms et les explications viennent du cœur.

extension PrivacySetting {
    enum Value {
        case seconds(WritableKeyPath<PrivacyPolicy, UInt32>)
        case flag(WritableKeyPath<PrivacyPolicy, Bool>)
    }

    enum Family: CaseIterable, Identifiable {
        case locking, screen, authentication

        var id: Self { self }

        var label: String {
            switch self {
            case .locking: "Verrouillage"
            case .screen: "Écran et copies"
            case .authentication: "Authentification par action"
            }
        }
    }

    var value: Value {
        switch self {
        case .inactivityLock: .seconds(\.inactivityLock)
        case .backgroundLock: .seconds(\.backgroundLock)
        case .sessionLimit: .seconds(\.sessionLimit)
        case .clipboardClear: .seconds(\.clipboardClear)
        case .clipboardLocalOnly: .flag(\.clipboardLocalOnly)
        case .revealTimeout: .seconds(\.revealTimeout)
        case .maskSecrets: .flag(\.maskSecrets)
        case .hideInAppSwitcher: .flag(\.hideInAppSwitcher)
        case .hideWhenCaptured: .flag(\.hideWhenCaptured)
        case .authGrace: .seconds(\.authGrace)
        case .authToReveal: .flag(\.authToReveal)
        case .authToCopy: .flag(\.authToCopy)
        case .authToExport: .flag(\.authToExport)
        case .authToShare: .flag(\.authToShare)
        case .authToDelete: .flag(\.authToDelete)
        case .authToChangeSettings: .flag(\.authToChangeSettings)
        }
    }

    var family: Family {
        switch self {
        case .inactivityLock, .backgroundLock, .sessionLimit: .locking
        case .clipboardClear, .clipboardLocalOnly, .revealTimeout, .maskSecrets, .hideInAppSwitcher, .hideWhenCaptured:
            .screen
        case .authGrace, .authToReveal, .authToCopy, .authToExport, .authToShare, .authToDelete, .authToChangeSettings:
            .authentication
        }
    }

    var symbol: String {
        switch self {
        case .inactivityLock: "hourglass"
        case .backgroundLock: "rectangle.on.rectangle.slash"
        case .sessionLimit: "timer"
        case .clipboardClear: "doc.on.clipboard"
        case .clipboardLocalOnly: "iphone"
        case .revealTimeout: "eye"
        case .maskSecrets: "ellipsis.rectangle.fill"
        case .hideInAppSwitcher: "square.stack.3d.up.slash.fill"
        case .hideWhenCaptured: "record.circle"
        case .authGrace: "clock.arrow.circlepath"
        case .authToReveal: "eye.fill"
        case .authToCopy: "doc.on.doc.fill"
        case .authToExport: "square.and.arrow.up.fill"
        case .authToShare: "paperplane.fill"
        case .authToDelete: "trash.fill"
        case .authToChangeSettings: "slider.horizontal.3"
        }
    }

    /// « 2 min », « Aussitôt », « À chaque fois ».
    func label(_ seconds: UInt32) -> String {
        self == .authGrace && seconds == 0 ? "À chaque fois" : durationLabel(seconds)
    }
}

extension PrivacySettingInfo: Identifiable {
    public var id: PrivacySetting { setting }

    /// Les durées à proposer : des valeurs rondes, les deux bornes, et celle en vigueur.
    func choices(current: UInt32) -> [UInt32] {
        guard let minSeconds, let maxSeconds, minSeconds <= maxSeconds else { return [current] }
        let usual: [UInt32] = [
            0, 5, 10, 15, 30, 45, 60, 120, 180, 300, 600, 900, 1_800, 3_600, 7_200, 14_400, 28_800, 43_200, 86_400,
        ]
        return Set(usual.filter { (minSeconds...maxSeconds).contains($0) } + [minSeconds, maxSeconds, current]).sorted()
    }

    /// « De 15 s à 1 h ». `nil` pour un oui ou non.
    var boundsLabel: String? {
        guard let minSeconds, let maxSeconds else { return nil }
        // « Aussitôt à 15 min » se lirait mal.
        let shortest = minSeconds == 0 ? "0 s" : durationLabel(minSeconds)
        return "De \(shortest) à \(durationLabel(maxSeconds))"
    }
}

extension PrivacyLevelInfo: Identifiable {
    public var id: PrivacyLevel { level }
}

extension PrivacyLevel {
    var symbol: String {
        switch self {
        case .standard: "shield.lefthalf.filled"
        case .reinforced: "shield.fill"
        case .maximal: "lock.shield.fill"
        }
    }
}

extension PrivacyPolicy {
    /// Vrai si un secret se lit sans rien demander. S'authentifier pour révéler suffit à le masquer : le
    /// montrer d'office passerait outre.
    var showsSecretsAtOnce: Bool { !maskSecrets && !authToReveal }

    /// Vrai si ce réglage protège moins ici que dans `other` : une durée plus longue, une protection
    /// coupée.
    func isWeaker(than other: PrivacyPolicy, _ setting: PrivacySetting) -> Bool {
        switch setting.value {
        case .seconds(let path): self[keyPath: path] > other[keyPath: path]
        case .flag(let path): !self[keyPath: path] && other[keyPath: path]
        }
    }

    /// Les réglages moins stricts ici que dans `other`.
    func weaker(than other: PrivacyPolicy) -> [PrivacySetting] {
        PrivacySetting.allCases.filter { isWeaker(than: other, $0) }
    }

    /// Le plus strict des deux, réglage par réglage : aucun ne s'affaiblit.
    func hardened(to other: PrivacyPolicy) -> PrivacyPolicy {
        var policy = self
        for setting in weaker(than: other) {
            switch setting.value {
            case .seconds(let path): policy[keyPath: path] = other[keyPath: path]
            case .flag(let path): policy[keyPath: path] = other[keyPath: path]
            }
        }
        return policy
    }

    /// « Effacement du presse-papiers : 30 s au lieu de 10 s ».
    func difference(from other: PrivacyPolicy, _ info: PrivacySettingInfo) -> String {
        switch info.setting.value {
        case .seconds(let path):
            "\(info.name)\u{A0}: \(info.setting.label(self[keyPath: path])) au lieu de \(info.setting.label(other[keyPath: path]))"
        case .flag(let path):
            "\(info.name)\u{A0}: \(self[keyPath: path] ? "activé" : "coupé")"
        }
    }
}

// MARK: - Accès

/// Ce que KeyForge peut atteindre hors de lui-même.
struct SystemAccess: Equatable, Sendable {
    enum Camera: Sendable { case unasked, allowed, refused, restricted }

    enum Biometry: Equatable, Sendable {
        /// Avec son nom : « Face ID ».
        case allowed(String), refused(String)
        /// Le code de l'appareil la remplace.
        case unused
        case noPasscode
    }

    enum Link: Equatable, Sendable {
        case page(ControlRoute)
        /// La page de KeyForge dans les réglages d'iOS.
        case systemSettings
    }

    struct Line: Identifiable, Equatable, Sendable {
        var id: String { title }
        var title: String
        var detail: String
        var symbol: String
        /// Refusé, une partie de KeyForge ne marche pas.
        var isRefused = false
        /// Où le changer. `nil` : il n'y a rien à y changer.
        var link: Link?
    }

    var camera = Camera.unasked
    var biometry = Biometry.unused
    /// KeyForge est choisi pour le remplissage automatique. `nil` : iOS ne l'a pas encore dit.
    var fillsPasswords: Bool?
    /// Pour les rappels. `nil` : iOS ne l'a pas encore dit.
    var notifications: ReminderPermission?

    func lines(sync: SyncStatus) -> [Line] {
        let camera = switch camera {
        case .unasked: Line(title: "Appareil photo", detail: "Pas encore demandé. iOS posera la question au premier QR code.", symbol: "camera.fill")
        case .allowed: Line(title: "Appareil photo", detail: "Autorisé, pour lire un QR code quand vous le demandez.", symbol: "camera.fill", link: .systemSettings)
        case .refused: Line(title: "Appareil photo", detail: "Refusé\u{A0}: les QR codes ne se lisent pas ici. Touchez pour l'autoriser dans les réglages d'iOS.", symbol: "camera.fill", isRefused: true, link: .systemSettings)
        case .restricted: Line(title: "Appareil photo", detail: "Interdit sur cet appareil, par Temps d'écran ou par une organisation.", symbol: "camera.fill", isRefused: true)
        }
        let biometry = switch biometry {
        case .allowed(let name): Line(title: name, detail: "Autorisé, pour ouvrir le coffre et confirmer un geste.", symbol: "person.badge.shield.checkmark.fill", link: .systemSettings)
        case .refused(let name): Line(title: name, detail: "Refusé\u{A0}: le code de l'appareil le remplace. Touchez pour l'autoriser dans les réglages d'iOS.", symbol: "person.badge.shield.checkmark.fill", isRefused: true, link: .systemSettings)
        case .unused: Line(title: "Biométrie", detail: "Pas configurée sur cet appareil\u{A0}: son code la remplace.", symbol: "person.badge.shield.checkmark.fill")
        case .noPasscode: Line(title: "Biométrie", detail: "Cet appareil n'a pas de code\u{A0}: rien ne peut vérifier que c'est vous.", symbol: "person.badge.shield.checkmark.fill", isRefused: true)
        }
        let fill = switch fillsPasswords {
        case true?: "Activé\u{A0}: KeyForge remplit dans Safari et vos apps, après votre accord."
        case false?: "Pas activé dans iOS."
        case nil: "…"
        }
        let notifications = switch notifications {
        case .unasked?: Line(title: "Notifications", detail: "Pas encore demandées. iOS posera la question si vous activez les rappels.", symbol: "bell.fill")
        case .granted?: Line(title: "Notifications", detail: "Autorisées, pour les rappels que vous activez dans les réglages de KeyForge.", symbol: "bell.fill", link: .systemSettings)
        case .refused?: Line(title: "Notifications", detail: "Refusées\u{A0}: aucun rappel ne s'affiche. Touchez pour les autoriser dans les réglages d'iOS.", symbol: "bell.fill", isRefused: true, link: .systemSettings)
        case nil: Line(title: "Notifications", detail: "…", symbol: "bell.fill")
        }
        return [
            camera, biometry,
            Line(title: "Remplissage automatique", detail: fill, symbol: "rectangle.and.pencil.and.ellipsis", link: .page(.autofill)),
            Line(title: "iCloud", detail: sync.title, symbol: sync.symbol, isRefused: sync.isIncomplete, link: .page(.sync)),
            notifications,
        ]
    }
}
