import XCTest
@testable import KeyForge

/// Le contraste WCAG 2 de chaque texte et icône sur ses fonds, en clair et en sombre :
/// 4,5:1 pour un texte, 3:1 pour une icône ou un grand titre.
final class ThemeContrastTests: XCTestCase {
    /// Une couleur opaque, après composition.
    private struct Pixel {
        var red, green, blue: Double

        init(_ tone: ThemeTone, over background: Pixel? = nil) {
            let under = background ?? Pixel(red: 0, green: 0, blue: 0)
            let alpha = background == nil ? 1 : tone.opacity
            red = tone.red * alpha + under.red * (1 - alpha)
            green = tone.green * alpha + under.green * (1 - alpha)
            blue = tone.blue * alpha + under.blue * (1 - alpha)
        }

        private init(red: Double, green: Double, blue: Double) {
            (self.red, self.green, self.blue) = (red, green, blue)
        }

        static func mix(_ a: Pixel, _ b: Pixel, _ t: Double) -> Pixel {
            Pixel(
                red: a.red + (b.red - a.red) * t,
                green: a.green + (b.green - a.green) * t,
                blue: a.blue + (b.blue - a.blue) * t
            )
        }

        var luminance: Double {
            func linear(_ c: Double) -> Double { c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4) }
            return 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue)
        }

        func contrast(with other: Pixel) -> Double {
            let (a, b) = (luminance, other.luminance)
            return (max(a, b) + 0.05) / (min(a, b) + 0.05)
        }
    }

    private struct Background {
        let name: String
        let pixel: Pixel
    }

    private func pixel(_ role: ThemeRole, dark: Bool, opacity: Double = 1, over background: Pixel? = nil) -> Pixel {
        var tone = role.tone(dark: dark)
        tone.opacity *= opacity
        return Pixel(tone, over: background)
    }

    private func check(
        _ role: ThemeRole, opacity: Double = 1, on backgrounds: [Background], atLeast minimum: Double, dark: Bool,
        line: UInt = #line
    ) {
        for background in backgrounds {
            let ratio = pixel(role, dark: dark, opacity: opacity, over: background.pixel).contrast(with: background.pixel)
            XCTAssertGreaterThanOrEqual(
                ratio, minimum,
                "\(role) sur \(background.name), \(dark ? "sombre" : "clair") : \(String(format: "%.2f", ratio))",
                line: line
            )
        }
    }

    // MARK: Fonds

    private func plain(_ role: ThemeRole, dark: Bool) -> Background {
        Background(name: "\(role)", pixel: pixel(role, dark: dark))
    }

    /// Une carte laisse passer un peu du fond, et de sa lueur la plus forte.
    private func surfaces(dark: Bool) -> [Background] {
        let glows = glowing(dark: dark)
        return [plain(.surface, dark: dark)] + glows.map {
            Background(name: "carte sur \($0.name)", pixel: pixel(.surface, dark: dark, opacity: 0.85, over: $0.pixel))
        }
    }

    private func wells(dark: Bool) -> [Background] {
        [Background(name: "creux", pixel: pixel(.well, dark: dark, over: pixel(.surface, dark: dark)))]
    }

    /// Le fond animé, au plus fort de chaque lueur (`ForgeBackground`, jusqu'à 1,2).
    private func glowing(intensity: Double = 1.2, dark: Bool) -> [Background] {
        let ink = pixel(.ink, dark: dark)
        let strength = 0.55 * ThemeRole.glowStrength(dark: dark) * intensity
        return [ThemeRole.glowEmber, .glowPink, .glowViolet].map {
            Background(name: "\($0)", pixel: pixel($0, dark: dark, opacity: strength, over: ink))
        }
    }

    /// Un bouton bordé posé sur `under`, teinté par son propre texte.
    private func tinted(_ role: ThemeRole, on under: ThemeRole, dark: Bool) -> [Background] {
        let base = pixel(under, dark: dark)
        return [Background(name: "bouton bordé", pixel: pixel(role, dark: dark, opacity: 0.18, over: base))]
    }

    // MARK: Tests

    func testTextIsReadableOnEveryBackground() {
        for dark in [false, true] {
            let cards = surfaces(dark: dark)
            let page = [plain(.ink, dark: dark)] + glowing(dark: dark)
            let everywhere = page + cards + wells(dark: dark) + [plain(.surfaceHigh, dark: dark)]

            check(.textPrimary, on: everywhere, atLeast: 4.5, dark: dark)
            check(.textPrimary, opacity: 0.85, on: cards, atLeast: 4.5, dark: dark)
            check(.textSecondary, on: everywhere, atLeast: 4.5, dark: dark)
            check(.textPlaceholder, on: wells(dark: dark) + cards, atLeast: 4.5, dark: dark)
            // La teinte des liens et des boutons, dans une barre au-dessus du fond animé
            // (intensité 0,6 au plus), une carte ou un bouton bordé.
            check(.ember, on: glowing(intensity: 0.6, dark: dark) + cards, atLeast: 4.5, dark: dark)
            check(.ember, on: tinted(.ember, on: .surface, dark: dark), atLeast: 4.5, dark: dark)
            check(.forgePink, on: tinted(.forgePink, on: .ink, dark: dark), atLeast: 4.5, dark: dark)
            check(.gold, on: everywhere, atLeast: 4.5, dark: dark)
            check(.gold, opacity: 0.85, on: wells(dark: dark), atLeast: 4.5, dark: dark)
            check(.characterSymbol, on: cards, atLeast: 4.5, dark: dark)
            check(.failure, on: cards, atLeast: 4.5, dark: dark)
            check(.warning, on: cards, atLeast: 4.5, dark: dark)
            check(.danger, on: cards, atLeast: 4.5, dark: dark)
            check(.statusReady, on: page, atLeast: 4.5, dark: dark)
            for level in [ThemeRole.strengthVeryWeak, .strengthWeak, .strengthFair, .strengthStrong, .strengthExcellent] {
                check(level, on: cards, atLeast: 4.5, dark: dark)
            }
        }
    }

    func testIconsAreVisible() {
        for dark in [false, true] {
            let icons = surfaces(dark: dark) + [plain(.surfaceHigh, dark: dark)]
            for role in [ThemeRole.ember, .gold, .forgePink, .violet, .success] {
                check(role, on: icons, atLeast: 3, dark: dark)
            }
            check(.onSuccess, on: [plain(.strengthStrong, dark: dark)], atLeast: 3, dark: dark)
        }
    }

    /// Le bouton d'accent, tout au long de son dégradé. En sombre, c'est le dégradé
    /// d'origine, gardé tel quel : 3:1 en son milieu, là où se trouve le libellé.
    func testAccentGradientCarriesItsText() {
        func gradient(at t: Double, dark: Bool) -> Pixel {
            let stops = ThemeRole.accentGradient.map { pixel($0, dark: dark) }
            let position = t * Double(stops.count - 1)
            let index = min(Int(position), stops.count - 2)
            return .mix(stops[index], stops[index + 1], position - Double(index))
        }
        for step in 0...20 {
            let t = Double(step) / 20
            let light = gradient(at: t, dark: false)
            XCTAssertGreaterThanOrEqual(pixel(.onAccent, dark: false).contrast(with: light), 4.5, "clair, à \(t)")
            // Le même dégradé dessine aussi des icônes et de grands chiffres.
            for dark in [false, true] {
                let ratio = gradient(at: t, dark: dark).contrast(with: pixel(.surface, dark: dark))
                XCTAssertGreaterThanOrEqual(ratio, 3, "dégradé sur une carte, à \(t)")
            }
        }
        XCTAssertGreaterThanOrEqual(pixel(.onAccent, dark: true).contrast(with: gradient(at: 0.5, dark: true)), 3)
    }

    /// Le réglage est retenu, et l'app suit le système tant que rien n'est choisi.
    @MainActor
    func testAppearanceIsRemembered() throws {
        let suite = "ThemeContrastTests"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defaults.removePersistentDomain(forName: suite)
        defer { defaults.removePersistentDomain(forName: suite) }
        XCTAssertEqual(AppSettings(defaults: defaults, cloud: nil).appearance, .system)
        let settings = AppSettings(defaults: defaults, cloud: nil)
        settings.appearance = .light
        XCTAssertEqual(AppSettings(defaults: defaults, cloud: nil).appearance, .light)
    }
}
