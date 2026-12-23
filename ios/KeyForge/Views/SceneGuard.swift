import SwiftUI
import UIKit
import UIKit.UIGestureRecognizerSubclass

/// Ce que SwiftUI ne voit pas de sa fenêtre : cacher tout le contenu, feuilles comprises, et savoir que
/// quelqu'un se sert de l'app.
struct SceneGuard: UIViewRepresentable {
    /// Vrai quand rien ne doit être visible : sélecteur d'apps, capture d'écran, retour en cours.
    let isCovered: Bool
    let appearance: AppAppearance
    /// À chaque geste ou frappe : repousse le verrouillage par inactivité.
    let onActivity: @MainActor () -> Void

    func makeUIView(context: Context) -> Anchor {
        let anchor = Anchor()
        anchor.isUserInteractionEnabled = false
        anchor.isAccessibilityElement = false
        return anchor
    }

    func updateUIView(_ anchor: Anchor, context: Context) {
        anchor.onActivity = onActivity
        anchor.style = switch appearance {
        case .system: .unspecified
        case .light: .light
        case .dark: .dark
        }
        anchor.isCovered = isCovered
    }

    static func dismantleUIView(_ anchor: Anchor, coordinator: ()) {
        anchor.isCovered = false
    }

    /// Une vue vide, posée dans la fenêtre de l'app pour l'atteindre.
    final class Anchor: UIView {
        var onActivity: @MainActor () -> Void = {}
        var style = UIUserInterfaceStyle.unspecified
        var isCovered = false {
            didSet { if isCovered != oldValue { cover() } }
        }

        private var curtain: UIWindow?
        private weak var watched: UIWindow?
        private let watcher = TouchWatcher(target: nil, action: nil)

        override func didMoveToWindow() {
            super.didMoveToWindow()
            guard let window, window !== watched else { return }
            watched?.removeGestureRecognizer(watcher)
            watcher.cancelsTouchesInView = false
            watcher.delaysTouchesEnded = false
            watcher.onTouch = { [weak self] in self?.onActivity() }
            window.addGestureRecognizer(watcher)
            watched = window
            cover()
        }

        /// Une fenêtre au-dessus des autres : une couche de la même fenêtre passerait sous les feuilles.
        private func cover() {
            guard isCovered, let scene = window?.windowScene else {
                curtain?.isHidden = true
                curtain = nil
                return
            }
            guard curtain == nil else { return }
            let curtain = UIWindow(windowScene: scene)
            curtain.windowLevel = UIWindow.Level(rawValue: UIWindow.Level.alert.rawValue + 1)
            curtain.overrideUserInterfaceStyle = style
            curtain.rootViewController = UIHostingController(rootView: PrivacyOverlay())
            curtain.isHidden = false
            self.curtain = curtain
        }
    }

    /// Voit passer les touchers sans jamais les prendre.
    private final class TouchWatcher: UIGestureRecognizer {
        var onTouch: @MainActor () -> Void = {}

        override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
            onTouch()
            state = .failed
        }
    }
}

/// Le contenu caché, dans le sélecteur d'apps et chaque fois que l'app n'est pas active.
struct PrivacyOverlay: View {
    var body: some View {
        ZStack {
            Color.ink
            VStack(spacing: 14) {
                LogoMark(size: 84, animated: false)
                Text("KeyForge")
                    .font(.title2.weight(.bold))
                    .foregroundStyle(Color.textPrimary)
            }
        }
        .ignoresSafeArea()
        .accessibilityHidden(true)
    }
}
