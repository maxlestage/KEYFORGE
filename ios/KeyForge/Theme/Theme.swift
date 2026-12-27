import SwiftUI

// MARK: - Palette

/// Une teinte sRGB et son opacité, en valeurs pures : les tests en calculent le contraste.
struct ThemeTone: Equatable, Sendable {
    let hex: UInt32
    var opacity: Double = 1

    var red: Double { Double((hex >> 16) & 0xFF) / 255 }
    var green: Double { Double((hex >> 8) & 0xFF) / 255 }
    var blue: Double { Double(hex & 0xFF) / 255 }
}

/// Les rôles de couleur de KeyForge, chacun avec sa teinte claire et sa teinte sombre.
/// Une vue ne nomme jamais une couleur, seulement un rôle (`Color.surface`, `Color.gold`…).
/// `ThemeContrastTests` vérifie que chaque texte reste lisible sur ses fonds.
enum ThemeRole: String, CaseIterable, Sendable {
    // Fonds, du plus profond au plus haut.
    case ink, surface, surfaceHigh
    /// Le creux d'un champ de saisie ou d'un bloc de code, posé sur une surface.
    case well
    /// Le papier d'un QR code, toujours blanc pour rester lisible par un appareil photo.
    case paper

    // Traits.
    case line
    /// La partie vide d'une jauge.
    case track
    /// Le contour d'une case vide, d'un point inactif.
    case outline
    case shadow

    // Textes.
    case textPrimary, textSecondary, textPlaceholder

    // Accents, lisibles en texte et en icône sur tous les fonds.
    case ember, gold, forgePink, violet
    /// Ce qui repose sur un dégradé d'accent.
    case onAccent
    /// Le reflet qui traverse un bouton d'accent.
    case shine
    /// Le bouton d'un curseur.
    case knob

    // États.
    case success, onSuccess, statusReady, warning, danger
    /// Le message d'une opération qui a échoué.
    case failure

    // Robustesse.
    case strengthVeryWeak, strengthWeak, strengthFair, strengthStrong, strengthExcellent

    /// Les symboles d'un secret affiché (les lettres sont en texte principal, les
    /// chiffres en or).
    case characterSymbol

    // Lueurs et étincelles : du décor, jamais du texte.
    case glowEmber, glowGold, glowPink, glowViolet

    // Le logo, le même que l'icône de l'app.
    case logoStart, logoMiddle, logoEnd

    func tone(dark: Bool) -> ThemeTone {
        dark ? darkTone : lightTone
    }

    private var darkTone: ThemeTone {
        switch self {
        case .ink: ThemeTone(hex: 0x0B0A12)
        case .surface: ThemeTone(hex: 0x15131F)
        case .surfaceHigh: ThemeTone(hex: 0x1E1B2B)
        case .well: ThemeTone(hex: 0x0B0A12, opacity: 0.7)
        case .paper: ThemeTone(hex: 0xFFFFFF)
        case .line, .track: ThemeTone(hex: 0xFFFFFF, opacity: 0.08)
        case .outline: ThemeTone(hex: 0xFFFFFF, opacity: 0.2)
        case .shadow: ThemeTone(hex: 0x000000, opacity: 0.35)
        case .textPrimary: ThemeTone(hex: 0xFFFFFF)
        case .textSecondary: ThemeTone(hex: 0xFFFFFF, opacity: 0.62)
        case .textPlaceholder: ThemeTone(hex: 0xFFFFFF, opacity: 0.48)
        case .ember, .glowEmber: ThemeTone(hex: 0xFF6B2C)
        case .gold, .glowGold: ThemeTone(hex: 0xFFB547)
        case .forgePink, .glowPink, .failure: ThemeTone(hex: 0xFF2E7E)
        case .violet, .glowViolet: ThemeTone(hex: 0x7C5CFF)
        case .onAccent, .knob: ThemeTone(hex: 0xFFFFFF)
        case .shine: ThemeTone(hex: 0xFFFFFF, opacity: 0.35)
        case .success: ThemeTone(hex: 0x30D158)
        case .onSuccess: ThemeTone(hex: 0x0B0A12)
        case .statusReady: ThemeTone(hex: 0x00DAC3)
        case .warning: ThemeTone(hex: 0xFF9230)
        case .danger: ThemeTone(hex: 0xFF4245)
        case .strengthVeryWeak: ThemeTone(hex: 0xFF4D4D)
        case .strengthWeak: ThemeTone(hex: 0xFF9A3C)
        case .strengthFair: ThemeTone(hex: 0xFFD447)
        case .strengthStrong: ThemeTone(hex: 0x4ADE80)
        case .strengthExcellent: ThemeTone(hex: 0x2DD4BF)
        case .characterSymbol: ThemeTone(hex: 0xFF7AA8)
        case .logoStart: ThemeTone(hex: 0x7C5CFF)
        case .logoMiddle: ThemeTone(hex: 0xFF2E7E)
        case .logoEnd: ThemeTone(hex: 0xFF8A3D)
        }
    }

    /// Les fonds du site en clair ; les accents y sont assombris, jusqu'à se lire en texte.
    private var lightTone: ThemeTone {
        switch self {
        case .ink: ThemeTone(hex: 0xFBF8F4)
        case .surface: ThemeTone(hex: 0xFFFFFF)
        case .surfaceHigh, .well: ThemeTone(hex: 0xF4EFE8)
        case .paper: ThemeTone(hex: 0xFFFFFF)
        case .line, .track: ThemeTone(hex: 0x16121F, opacity: 0.1)
        case .outline: ThemeTone(hex: 0x16121F, opacity: 0.5)
        case .shadow: ThemeTone(hex: 0x16121F, opacity: 0.25)
        case .textPrimary: ThemeTone(hex: 0x16121F)
        case .textSecondary: ThemeTone(hex: 0x5C5570)
        case .textPlaceholder: ThemeTone(hex: 0x6B6480)
        case .ember: ThemeTone(hex: 0xB03806)
        case .gold: ThemeTone(hex: 0x744B00)
        case .forgePink, .failure: ThemeTone(hex: 0xB21050)
        case .violet: ThemeTone(hex: 0x5B3FD9)
        case .onAccent, .knob: ThemeTone(hex: 0xFFFFFF)
        case .shine: ThemeTone(hex: 0xFFFFFF, opacity: 0.14)
        case .success: ThemeTone(hex: 0x166534)
        case .onSuccess: ThemeTone(hex: 0xFFFFFF)
        case .statusReady: ThemeTone(hex: 0x0F6B64)
        case .warning: ThemeTone(hex: 0xA84600)
        case .danger: ThemeTone(hex: 0xC1121F)
        case .strengthVeryWeak: ThemeTone(hex: 0xC1121F)
        case .strengthWeak: ThemeTone(hex: 0xA84600)
        case .strengthFair: ThemeTone(hex: 0x755E00)
        case .strengthStrong: ThemeTone(hex: 0x15773A)
        case .strengthExcellent: ThemeTone(hex: 0x0F6B64)
        case .characterSymbol: ThemeTone(hex: 0xB4236A)
        case .glowEmber: ThemeTone(hex: 0xFF6B2C)
        case .glowGold: ThemeTone(hex: 0xFFB547)
        case .glowPink: ThemeTone(hex: 0xFF2E7E)
        case .glowViolet: ThemeTone(hex: 0x7C5CFF)
        case .logoStart: ThemeTone(hex: 0x7C5CFF)
        case .logoMiddle: ThemeTone(hex: 0xFF2E7E)
        case .logoEnd: ThemeTone(hex: 0xFF8A3D)
        }
    }

    /// Le dégradé d'accent : braise, rose, violet.
    static let accentGradient: [ThemeRole] = [.ember, .forgePink, .violet]

    /// La force des lueurs du fond : plus douces en clair, où elles passent sous du texte.
    static func glowStrength(dark: Bool) -> Double {
        dark ? 0.55 : 0.26
    }
}

// MARK: - Couleurs

extension Color {
    /// La couleur d'un rôle : elle suit l'apparence claire ou sombre là où elle est dessinée.
    init(role: ThemeRole) {
        let light = UIColor(tone: role.tone(dark: false))
        let dark = UIColor(tone: role.tone(dark: true))
        self.init(uiColor: UIColor { traits in traits.userInterfaceStyle == .dark ? dark : light })
    }

    static let ink = Color(role: .ink)
    static let surface = Color(role: .surface)
    static let surfaceHigh = Color(role: .surfaceHigh)
    static let well = Color(role: .well)
    static let paper = Color(role: .paper)

    static let line = Color(role: .line)
    static let track = Color(role: .track)
    static let outline = Color(role: .outline)
    static let shadow = Color(role: .shadow)

    static let textPrimary = Color(role: .textPrimary)
    static let textSecondary = Color(role: .textSecondary)
    static let textPlaceholder = Color(role: .textPlaceholder)

    /// L'accent de l'app : boutons, liens, sélection.
    static let ember = Color(role: .ember)
    static let gold = Color(role: .gold)
    static let forgePink = Color(role: .forgePink)
    static let violet = Color(role: .violet)
    static let onAccent = Color(role: .onAccent)
    static let shine = Color(role: .shine)
    static let knob = Color(role: .knob)

    static let success = Color(role: .success)
    static let onSuccess = Color(role: .onSuccess)
    static let statusReady = Color(role: .statusReady)
    static let warning = Color(role: .warning)
    static let danger = Color(role: .danger)
    static let failure = Color(role: .failure)

    static let glowEmber = Color(role: .glowEmber)
    static let glowGold = Color(role: .glowGold)
    static let glowPink = Color(role: .glowPink)
    static let glowViolet = Color(role: .glowViolet)
}

private extension UIColor {
    convenience init(tone: ThemeTone) {
        self.init(
            red: CGFloat(tone.red),
            green: CGFloat(tone.green),
            blue: CGFloat(tone.blue),
            alpha: CGFloat(tone.opacity)
        )
    }
}

enum Theme {
    /// Ember → pink → violet: buttons, logo, highlights.
    static let ember = LinearGradient(
        colors: ThemeRole.accentGradient.map { Color(role: $0) },
        startPoint: .topLeading,
        endPoint: .bottomTrailing
    )

    /// Le dégradé du logo (violet → rose → orange, d'en bas à gauche à en haut à droite).
    static let logo = LinearGradient(
        colors: [Color(role: .logoStart), Color(role: .logoMiddle), Color(role: .logoEnd)],
        startPoint: UnitPoint(x: 4 / 60, y: 56 / 60),
        endPoint: UnitPoint(x: 56 / 60, y: 4 / 60)
    )

    static let corner: CGFloat = 22

    /// La largeur d'une colonne de cartes sur un grand écran.
    static let columnWidth: CGFloat = 680
}

extension SecretStrength {
    var color: Color {
        switch self {
        case .veryWeak: Color(role: .strengthVeryWeak)
        case .weak: Color(role: .strengthWeak)
        case .fair: Color(role: .strengthFair)
        case .strong: Color(role: .strengthStrong)
        case .excellent: Color(role: .strengthExcellent)
        }
    }

    var symbol: String {
        switch self {
        case .veryWeak: "exclamationmark.octagon.fill"
        case .weak: "exclamationmark.triangle.fill"
        case .fair: "checkmark.circle.fill"
        case .strong: "checkmark.shield.fill"
        case .excellent: "crown.fill"
        }
    }
}

extension Color {
    /// La couleur d'un caractère d'un secret affiché : chiffres et symboles ressortent.
    static func secret(_ character: Character) -> Color {
        guard character.isASCII, !character.isLetter, !character.isWhitespace else { return .textPrimary }
        return character.isNumber ? .gold : Color(role: .characterSymbol)
    }
}

extension Text {
    /// L'indication d'un champ vide. Celle d'iOS est trop pâle pour se lire (moins de 4,5:1).
    static func hint(_ text: String) -> Text {
        Text(text).foregroundColor(.textPlaceholder)
    }
}

// MARK: - Mise en page

/// A rounded, slightly glowing surface.
struct ForgeCard: ViewModifier {
    var padding: CGFloat = 18

    func body(content: Content) -> some View {
        content
            .padding(padding)
            .background(
                RoundedRectangle(cornerRadius: Theme.corner, style: .continuous)
                    .fill(Color.surface.opacity(0.92))
            )
            .overlay(
                RoundedRectangle(cornerRadius: Theme.corner, style: .continuous)
                    .strokeBorder(Color.line, lineWidth: 1)
            )
    }
}

/// Une rangée qui devient une colonne aux tailles de texte d'accessibilité, pour que ses
/// libellés ne soient pas coupés.
struct AdaptiveRow<Content: View>: View {
    var alignment: VerticalAlignment = .center
    var spacing: CGFloat? = 12
    /// Où se rangent les éléments une fois en colonne.
    var column: HorizontalAlignment = .center
    @ViewBuilder let content: Content
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: column, spacing: spacing))
            : AnyLayout(HStackLayout(alignment: alignment, spacing: spacing))
        layout { content }
    }
}

/// Un texte où peut se trouver une adresse, coupée sans tiret. VoiceOver le lit tel qu'il est.
struct AddressText: View {
    let text: String
    /// Le texte entier est une valeur, comme un nom d'utilisateur.
    var isValue = false

    init(_ text: String, isValue: Bool = false) {
        self.text = text
        self.isValue = isValue
    }

    var body: some View {
        Text(isValue ? text.withBreakableKeys : text.withBreakableAddresses).accessibilityLabel(text)
    }
}

extension View {
    func forgeCard(padding: CGFloat = 18) -> some View {
        modifier(ForgeCard(padding: padding))
    }

    /// Appears with a fade and a slide, `delay` seconds after the view shows up.
    func entrance(delay: Double = 0) -> some View {
        modifier(Entrance(delay: delay))
    }

    /// Une colonne centrée, de largeur lisible sur un iPad.
    func forgeColumn() -> some View {
        frame(maxWidth: Theme.columnWidth).frame(maxWidth: .infinity)
    }

    /// Agrandit la zone tactile d'une petite icône (44 points au moins) sans déplacer ce
    /// qui l'entoure : `margin` points de plus de chaque côté.
    func tapTarget(margin: CGFloat = 13) -> some View {
        contentShape(Rectangle().inset(by: -margin))
    }

    /// Le libellé d'un bouton bordé, sur toute la largeur : 44 points de haut avec son cadre.
    func wideLabel() -> some View {
        frame(maxWidth: .infinity, minHeight: 30).fixedSize(horizontal: false, vertical: true)
    }

    /// Le même, à la largeur de ses mots.
    func barLabel() -> some View { frame(minHeight: 30) }

    /// Le libellé d'un bouton sans cadre, dans une carte : 44 points de haut, tous sensibles.
    func linkLabel() -> some View {
        font(.subheadline.weight(.semibold)).frame(minHeight: 44).contentShape(Rectangle())
    }

    /// Un écran centré qui défile seulement quand le texte agrandi ne tient plus.
    func scrollsWhenTooTall() -> some View {
        ViewThatFits(in: .vertical) {
            self
            ScrollView { self }
        }
    }

    /// L'en-tête, la note ou la valeur d'un formulaire. En clair, le gris d'iOS est trop
    /// pâle pour se lire (moins de 4,5:1) : le texte secondaire de la forge le remplace.
    func formNote() -> some View {
        modifier(FormNote())
    }
}

private struct FormNote: ViewModifier {
    @Environment(\.colorScheme) private var colorScheme

    func body(content: Content) -> some View {
        if colorScheme == .light {
            content.foregroundStyle(Color.textSecondary)
        } else {
            content
        }
    }
}

struct Entrance: ViewModifier {
    /// Tout est là d'emblée. Pour les captures des tests, qui saisiraient sinon un écran à moitié apparu.
    @MainActor static var isImmediate = false

    let delay: Double
    @State private var shown = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        content
            .opacity(shown || Self.isImmediate ? 1 : 0)
            .offset(y: shown || reduceMotion || Self.isImmediate ? 0 : 18)
            .onAppear {
                withAnimation(.spring(response: 0.6, dampingFraction: 0.82).delay(delay)) {
                    shown = true
                }
            }
    }
}

/// Shrinks a little while pressed.
struct PressableStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.92 : 1)
            .animation(.spring(response: 0.25, dampingFraction: 0.6), value: configuration.isPressed)
    }
}
