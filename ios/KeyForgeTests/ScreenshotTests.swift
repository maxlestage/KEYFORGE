import SwiftUI
import UIKit
import XCTest
@testable import KeyForge

/// Les écrans, dessinés dans l'app pendant les tests et joints aux résultats : la CI les
/// publie (artefact « KeyForge-captures »), pour les regarder sans Mac ni appareil.
@MainActor
final class ScreenshotTests: XCTestCase {
    private static let phone = CGSize(width: 402, height: 874)
    private static let pad = CGSize(width: 1032, height: 1376)

    private let settings = AppSettings(defaults: UserDefaults(suiteName: "ScreenshotTests")!, cloud: nil)
    private let entry = VaultItem(
        title: "Banque", username: "ada@example.com", website: "https://banque.example",
        password: "Tr0uv3-moi!Si_tu(Peux)", notes: "Code client 0042",
        totp: "otpauth://totp/Banque:ada?secret=JBSWY3DPEHPK3PXP&issuer=Banque", isFavorite: true
    )

    func testScreens() throws {
        try shoot("generer", GeneratorView())
        try shoot("coffre", VaultView())
        try shoot("analyse", AnalyzerView())
        try shoot("reglages", SettingsView())
        try shoot("accueil", OnboardingView {})
        try shoot("editeur", VaultEditView(item: entry, isNew: false) { _ in })
    }

    /// Les très grands textes : rien ne doit disparaître ni se chevaucher.
    func testLargestText() throws {
        try shoot("generer-grand", GeneratorView().dynamicTypeSize(.accessibility3), styles: [.light])
        try shoot("reglages-grand", SettingsView().dynamicTypeSize(.accessibility3), styles: [.light])
    }

    func testWideScreen() throws {
        try shoot("generer-ipad", GeneratorView(), size: Self.pad, styles: [.light])
        try shoot("reglages-ipad", SettingsView(), size: Self.pad, styles: [.dark])
    }

    // MARK: Dessin

    private func shoot(
        _ name: String, _ screen: some View, size: CGSize = phone,
        styles: [UIUserInterfaceStyle] = [.light, .dark]
    ) throws {
        for style in styles {
            let image = try render(screen, size: size, style: style)
            XCTAssertTrue(hasContent(image), "\(name) est vide")
            let attachment = XCTAttachment(image: image)
            attachment.name = "\(name)-\(style == .light ? "clair" : "sombre")"
            attachment.lifetime = .keepAlways
            add(attachment)
        }
    }

    private func render(_ screen: some View, size: CGSize, style: UIUserInterfaceStyle) throws -> UIImage {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(origin: .zero, size: size)
        window.overrideUserInterfaceStyle = style
        let host = UIHostingController(
            rootView: screen
                .environment(settings)
                .environment(VaultStore())
                .environment(GeneratorModel(settings: settings))
                .environment(ToastCenter())
                .environment(IdentityStore())
                .tint(.ember)
        )
        window.rootViewController = host
        window.isHidden = false
        window.layoutIfNeeded()
        // Les marges viennent de l'appareil simulé, qui n'a pas la taille dessinée ici.
        let real = window.safeAreaInsets
        host.additionalSafeAreaInsets = UIEdgeInsets(
            top: 59 - real.top, left: -real.left, bottom: 34 - real.bottom, right: -real.right
        )
        defer { window.isHidden = true }
        // Le temps que les apparitions en cascade se terminent.
        RunLoop.main.run(until: Date().addingTimeInterval(6))
        let format = UIGraphicsImageRendererFormat()
        format.scale = 2
        return UIGraphicsImageRenderer(size: size, format: format).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
    }

    /// Vrai si l'image n'est pas d'une seule couleur.
    private func hasContent(_ image: UIImage) -> Bool {
        let side = 24
        var pixels = [UInt8](repeating: 0, count: side * side * 4)
        guard let source = image.cgImage,
              let context = CGContext(
                data: &pixels, width: side, height: side, bitsPerComponent: 8, bytesPerRow: side * 4,
                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
              )
        else { return false }
        context.draw(source, in: CGRect(x: 0, y: 0, width: side, height: side))
        let greens = stride(from: 1, to: pixels.count, by: 4).map { pixels[$0] }
        return Int(greens.max() ?? 0) - Int(greens.min() ?? 0) > 12
    }
}
