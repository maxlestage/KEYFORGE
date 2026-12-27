import SwiftUI

// MARK: - Logo

/// The KeyForge mark, the same as the app icon and the website's logo
/// (`site/public/assets/logo.svg`): a white key and a spark on a violet → pink → orange
/// gradient, with a breathing glow.
struct LogoMark: View {
    var size: CGFloat = 64
    var animated = true
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: size * 16 / 60, style: .continuous)
                .fill(Theme.logo)
            RoundedRectangle(cornerRadius: size * 16 / 60, style: .continuous)
                .strokeBorder(Color.onAccent.opacity(0.22), lineWidth: 1)
            LogoKey()
                .stroke(Color.onAccent, style: StrokeStyle(lineWidth: size * 4.5 / 60, lineCap: .round, lineJoin: .round))
            LogoSpark()
                .fill(Color.onAccent)
                .phaseAnimator(animated && !reduceMotion ? [1.0, 0.55] : [1.0]) { view, opacity in
                    view.opacity(opacity)
                } animation: { _ in
                    .easeInOut(duration: 1.1)
                }
        }
        .frame(width: size, height: size)
        .phaseAnimator(animated && !reduceMotion ? [false, true] : [false]) { view, glowing in
            view.shadow(color: Color.glowPink.opacity(glowing ? 0.6 : 0.28), radius: glowing ? size * 0.32 : size * 0.18)
        } animation: { _ in
            .easeInOut(duration: 1.6)
        }
        .accessibilityHidden(true)
    }
}

/// Maps the logo's coordinates (the SVG's 2…62 square) into `rect`.
private func logoPoint(_ x: CGFloat, _ y: CGFloat, in rect: CGRect) -> CGPoint {
    CGPoint(x: rect.minX + (x - 2) / 60 * rect.width, y: rect.minY + (y - 2) / 60 * rect.height)
}

/// The key of the logo: its ring, its shaft and its two teeth.
private struct LogoKey: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        let center = logoPoint(23, 40, in: rect)
        let radius = 9 / 60 * rect.width
        path.addEllipse(in: CGRect(x: center.x - radius, y: center.y - radius, width: radius * 2, height: radius * 2))
        for (from, to) in [((29.5, 33.5), (46.0, 17.0)), ((40.0, 23.0), (45.0, 28.0)), ((44.5, 18.5), (48.5, 22.5))] {
            path.move(to: logoPoint(from.0, from.1, in: rect))
            path.addLine(to: logoPoint(to.0, to.1, in: rect))
        }
        return path
    }
}

/// The four-pointed spark of the logo.
private struct LogoSpark: Shape {
    func path(in rect: CGRect) -> Path {
        let points: [(CGFloat, CGFloat)] = [
            (48, 38.5), (49.6, 42.5), (53.6, 44.1), (49.6, 45.7),
            (48, 49.7), (46.4, 45.7), (42.4, 44.1), (46.4, 42.5),
        ]
        var path = Path()
        path.addLines(points.map { logoPoint($0.0, $0.1, in: rect) })
        path.closeSubpath()
        return path
    }
}

/// The glow of the logo keeps breathing as long as it is on screen.
struct BreathingLogo: View {
    var size: CGFloat = 64
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        LogoMark(size: size)
            .phaseAnimator(reduceMotion ? [1.0] : [1.0, 1.06]) { view, scale in
                view.scaleEffect(scale)
            } animation: { _ in
                .easeInOut(duration: 1.4)
            }
    }
}

// MARK: - Buttons

/// The main call to action: an ember gradient that shimmers, and squeezes when pressed.
struct EmberButtonStyle: ButtonStyle {
    var compact = false
    /// Un halo autour du bouton ; sans, là où il serait coupé.
    var glows = true

    func makeBody(configuration: Configuration) -> some View {
        EmberButtonBody(configuration: configuration, compact: compact, glows: glows)
    }

    private struct EmberButtonBody: View {
        let configuration: ButtonStyleConfiguration
        let compact: Bool
        let glows: Bool
        @State private var shine = false
        @Environment(\.isEnabled) private var isEnabled
        @Environment(\.accessibilityReduceMotion) private var reduceMotion
        /// Une capsule tant que le libellé tient sur une ligne ; au-delà, ses coins ne le rognent pas.
        private let shape = RoundedRectangle(cornerRadius: 28, style: .continuous)

        var body: some View {
            configuration.label
                .font(.headline)
                .foregroundStyle(Color.onAccent)
                .multilineTextAlignment(.center)
                .padding(.vertical, compact ? 10 : 16)
                .padding(.horizontal, compact ? 16 : 22)
                .frame(maxWidth: compact ? nil : .infinity, minHeight: 44)
                // Toute sa hauteur, même à l'étroit : ni tassé par ses voisins, ni coupé si son libellé est long.
                .fixedSize(horizontal: false, vertical: true)
                .background {
                    shape
                        .fill(Theme.ember)
                        .overlay {
                            // Le reflet traverse par son dégradé, sans rien déplacer : une bande qui sort du bouton
                            // agrandirait la zone que VoiceOver annonce.
                            shape.fill(LinearGradient(
                                colors: [.clear, .shine, .clear],
                                startPoint: UnitPoint(x: shine ? 1.2 : -0.5, y: 0.5),
                                endPoint: UnitPoint(x: shine ? 1.55 : -0.15, y: 0.5)
                            ))
                        }
                }
                .shadow(color: glows ? .ember.opacity(configuration.isPressed ? 0.2 : 0.45) : .clear, radius: configuration.isPressed ? 6 : 16, y: 6)
                .scaleEffect(configuration.isPressed ? 0.95 : 1)
                .opacity(isEnabled ? 1 : 0.4)
                .animation(.spring(response: 0.3, dampingFraction: 0.6), value: configuration.isPressed)
                .onAppear {
                    guard !reduceMotion else { return }
                    withAnimation(.easeInOut(duration: 2.4).repeatForever(autoreverses: false).delay(1)) {
                        shine = true
                    }
                }
        }
    }
}

/// A round secondary action (copy, save…), with a bouncing symbol.
struct RoundAction: View {
    let title: String
    let symbol: String
    var tint: Color = .textPrimary
    var bounce = 0
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(spacing: 8) {
                Image(systemName: symbol)
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(tint)
                    .frame(width: 56, height: 56)
                    .background(Circle().fill(Color.surfaceHigh))
                    .overlay(Circle().strokeBorder(Color.line))
                    .contentTransition(.symbolEffect(.replace))
                    .symbolEffect(.bounce, value: bounce)
                Text(title)
                    .font(.caption.weight(.medium))
                    // Quatre actions côte à côte : un mot rétrécit plutôt que de se couper.
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                    .foregroundStyle(Color.textSecondary)
            }
        }
        .buttonStyle(PressableStyle())
        .accessibilityLabel(title)
    }
}

// MARK: - Strength

/// Une barre qui se remplit et change de couleur avec l'entropie.
struct StrengthBar: View {
    let strength: StrengthReading
    var height: CGFloat = 10

    var body: some View {
        let color = strength.level.color
        GeometryReader { proxy in
            ZStack(alignment: .leading) {
                Capsule().fill(Color.track)
                Capsule()
                    .fill(LinearGradient(colors: [color.opacity(0.7), color], startPoint: .leading, endPoint: .trailing))
                    .frame(width: max(height, proxy.size.width * strength.gauge))
                    .shadow(color: color.opacity(0.6), radius: 6)
                // Les seuils des niveaux.
                ForEach([28.0, 36, 60], id: \.self) { mark in
                    Rectangle()
                        .fill(Color.ink.opacity(0.7))
                        .frame(width: 2)
                        .offset(x: proxy.size.width * mark / 128)
                }
            }
        }
        .frame(height: height)
        .animation(.spring(response: 0.55, dampingFraction: 0.75), value: strength)
        .accessibilityElement()
        .accessibilityLabel("Robustesse")
        .accessibilityValue("\(strength.title), \(Int(strength.bits)) bits")
    }
}

/// Le niveau d'un secret : une icône, son nom et son entropie en bits. Aux tailles d'accessibilité,
/// l'entropie passe dessous : aucun des deux mots ne se coupe lettre par lettre.
struct StrengthLabel: View {
    let strength: StrengthReading
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6))
            : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 8))
        layout {
            HStack(spacing: 8) {
                Image(systemName: strength.level.symbol)
                    .contentTransition(.symbolEffect(.replace))
                Text(strength.title)
                    .contentTransition(.interpolate)
            }
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(strength.level.color)
            .frame(maxWidth: .infinity, alignment: .leading)
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text("\(Int(strength.bits.rounded()))")
                    .font(.subheadline.monospacedDigit().weight(.bold))
                    .contentTransition(.numericText(value: strength.bits))
                Text("bits")
                    .font(.caption)
                    .foregroundStyle(Color.textSecondary)
            }
            // Le niveau prend toute la largeur : sans cela, ce nombre rétrécirait pour lui laisser la place.
            .fixedSize()
        }
        // Un mot rétrécit un peu avant de se couper.
        .lineLimit(1)
        .minimumScaleFactor(0.6)
        .animation(.snappy, value: strength)
        // `StrengthBar`, qui l'accompagne toujours, le dit à VoiceOver.
        .accessibilityHidden(true)
    }
}

extension StrengthReading {
    /// La solidité d'un mot de passe tapé. Rien n'est gardé ni envoyé.
    static func of(_ password: SecretString) -> StrengthReading {
        (try? reviewPassword(password: password).strength) ?? strengthOf(bits: 0)
    }
}

// MARK: - Secrets

/// A secret, character by character: letters in the main text colour, digits in gold,
/// symbols in pink. When it changes, it "decodes": random glyphs settle from left to right.
struct SecretText: View {
    let value: String
    /// Ce que c'est, pour VoiceOver, qui le dit avant de l'épeler.
    let name: String
    /// Une phrase de passe se lit mot à mot.
    var isSpelled = true
    /// Des points à la place du secret : VoiceOver le dit au lieu de les compter.
    var isMasked = false
    var font: Font = .system(.title2, design: .monospaced).weight(.semibold)
    /// Brouille les caractères un instant quand le secret change.
    var isAnimated = true
    /// Rétrécit un peu plutôt que de passer à la ligne.
    var fitsLine = false
    var alignment: TextAlignment = .center
    @State private var shown: [Character] = []
    @State private var task: Task<Void, Never>?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private static let glyphs = Array("ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789#$%&*+=?@")

    var body: some View {
        // Trop long pour sa ligne, il se coupe où il peut : iOS y ajouterait sinon un tiret qu'il n'a pas.
        // Une phrase de passe garde ses mots entiers.
        let isOneLine = isMasked || fitsLine, keepsWords = value.looksLikeWords
        return shown.reduce(Text("")) { text, character in
            let cut = isOneLine || keepsWords && character.isLetter ? "" : "\u{200B}"
            return text + Text(String(character) + cut).foregroundColor(.secret(character))
        }
        .font(font)
        .multilineTextAlignment(alignment)
        // Des points sur deux lignes ne diraient rien de plus.
        .lineLimit(isMasked || fitsLine ? 1 : nil)
        .minimumScaleFactor(isMasked ? 0.3 : fitsLine ? 0.7 : 1)
        .fixedSize(horizontal: false, vertical: true)
        // Pas de sélection : copié par le menu d'iOS, il échapperait à la politique du presse-papiers.
        .spoken(name, isMasked ? "Masqué" : value, isSpelled: isSpelled && !isMasked)
        .onAppear { shown = Array(value) }
        .onChange(of: value) { _, newValue in scramble(to: newValue) }
        .onDisappear { task?.cancel() }
    }

    private func scramble(to target: String) {
        task?.cancel()
        let final = Array(target)
        guard isAnimated, !reduceMotion, final.count <= 140 else {
            shown = final
            return
        }
        task = Task { @MainActor in
            let frames = 12
            for frame in 1...frames {
                if Task.isCancelled { return }
                let settled = final.count * frame / frames
                shown = final.enumerated().map { index, character in
                    index < settled || character == " " ? character : Self.glyphs.randomElement()!
                }
                try? await Task.sleep(for: .milliseconds(28))
            }
            shown = final
        }
    }
}

// MARK: - Toast

@MainActor
@Observable
final class ToastCenter {
    struct Toast: Equatable {
        let id = UUID()
        let message: String
        let symbol: String
    }

    private(set) var current: Toast?
    /// La fenêtre et les feuilles ouvertes par-dessus, dans l'ordre : la dernière montre le message, que
    /// les autres cacheraient.
    private(set) var stages: [UUID] = []
    @ObservationIgnored private var dismissTask: Task<Void, Never>?

    /// Un échec, dit tel que le cœur le dit. Un refus de s'authentifier ne s'affiche pas.
    func show(_ error: any Error) {
        guard error as? VaultStoreError != .authenticationRefused else { return }
        Haptics.warning()
        show(error.localizedDescription, symbol: "exclamationmark.triangle.fill")
    }

    func show(_ message: String, symbol: String = "checkmark.circle.fill") {
        dismissTask?.cancel()
        withAnimation(.spring(response: 0.45, dampingFraction: 0.75)) {
            current = Toast(message: message, symbol: symbol)
        }
        VoiceOver.say(message)
        // Un message long reste le temps de le lire.
        let time = min(max(2.2, Double(message.count) / 14), 8)
        dismissTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(time))
            guard !Task.isCancelled else { return }
            withAnimation(.easeInOut(duration: 0.3)) { self?.current = nil }
        }
    }

    fileprivate func enter(_ stage: UUID) {
        if !stages.contains(stage) { stages.append(stage) }
    }

    fileprivate func leave(_ stage: UUID) { stages.removeAll { $0 == stage } }
}

/// Ce que VoiceOver dit sans qu'on ait à le chercher : un message qui passe, un échec qui apparaît.
@MainActor
enum VoiceOver {
    static func say(_ text: String) { UIAccessibility.post(notification: .announcement, argument: text) }
}

extension View {
    /// Montre les messages de `ToastCenter` en haut de cette fenêtre ou de cette feuille.
    func showsToasts() -> some View { modifier(ToastStage()) }
}

private struct ToastStage: ViewModifier {
    @Environment(ToastCenter.self) private var toasts
    @State private var id = UUID()

    func body(content: Content) -> some View {
        content
            .overlay(alignment: .top) {
                if let toast = toasts.current, toasts.stages.last == id {
                    ToastView(toast: toast)
                        .padding(.horizontal, 16)
                        .padding(.top, 8)
                        .transition(.move(edge: .top).combined(with: .opacity))
                        .id(toast.id)
                        .zIndex(20)
                        // Il passe devant la barre de navigation : ses boutons répondent encore.
                        .allowsHitTesting(false)
                }
            }
            .onAppear { toasts.enter(id) }
            .onDisappear { toasts.leave(id) }
    }
}

struct ToastView: View {
    let toast: ToastCenter.Toast

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: toast.symbol)
                .foregroundStyle(Color.gold)
                .symbolEffect(.bounce, value: toast.id)
            Text(toast.message)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Color.textPrimary)
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 12)
        // Une capsule rognerait les coins d'un message de plusieurs lignes.
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 22, style: .continuous).strokeBorder(Theme.ember, lineWidth: 1))
        .shadow(color: .ember.opacity(0.35), radius: 14, y: 6)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isStaticText)
    }
}

// MARK: - Check mark

/// A check mark that draws itself when `checked` becomes true.
struct AnimatedCheck: View {
    let checked: Bool
    var size: CGFloat = 22

    var body: some View {
        ZStack {
            Circle()
                .strokeBorder(checked ? Color.clear : Color.outline, lineWidth: 1.5)
            Circle()
                .fill(SecretStrength.strong.color)
                .scaleEffect(checked ? 1 : 0.2)
                .opacity(checked ? 1 : 0)
            CheckShape()
                .trim(from: 0, to: checked ? 1 : 0)
                .stroke(Color.onSuccess, style: StrokeStyle(lineWidth: 2.4, lineCap: .round, lineJoin: .round))
                .padding(size * 0.27)
        }
        .frame(width: size, height: size)
        .animation(.spring(response: 0.4, dampingFraction: 0.65), value: checked)
    }

    private struct CheckShape: Shape {
        func path(in rect: CGRect) -> Path {
            var path = Path()
            path.move(to: CGPoint(x: rect.minX, y: rect.midY))
            path.addLine(to: CGPoint(x: rect.minX + rect.width * 0.38, y: rect.maxY))
            path.addLine(to: CGPoint(x: rect.maxX, y: rect.minY))
            return path
        }
    }
}

// MARK: - Section title

struct SectionTitle: View {
    let title: String
    var symbol: String?

    var body: some View {
        HStack(spacing: 8) {
            if let symbol {
                Image(systemName: symbol).foregroundStyle(Theme.ember)
            }
            Text(title.uppercased())
                .font(.caption.weight(.bold))
                .tracking(1.4)
                .foregroundStyle(Color.textSecondary)
            Spacer()
        }
        // Le titre tel qu'il s'écrit : en capitales, VoiceOver peut l'épeler.
        .accessibilityElement()
        .accessibilityLabel(title)
        .accessibilityAddTraits(.isHeader)
    }
}
