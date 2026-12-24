import SwiftUI

/// Éprouve un mot de passe tapé par l'utilisateur. Rien n'est gardé ni envoyé. À montrer dans une pile de
/// navigation.
struct AnalyzerView: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.scenePhase) private var scenePhase
    @State private var password = ""
    /// L'analyse du texte affiché.
    @State private var review: PasswordReview = AnalyzerView.analyze("")
    @State private var visible = false
    @FocusState private var focused: Bool
    @ScaledMetric(relativeTo: .largeTitle) private var gaugeSize: CGFloat = 210
    @ScaledMetric(relativeTo: .largeTitle) private var bitsSize: CGFloat = 52

    private nonisolated static func analyze(_ password: String) -> PasswordReview {
        (try? reviewPassword(password: SecretString(password))) ?? PasswordReview(
            strength: strengthOf(bits: 0), crackSeconds: 0, isCommon: false, hasPatterns: false, rules: [],
            suggestions: []
        )
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 20) {
                input.entrance()
                gauge.entrance(delay: 0.06)
                criteria.entrance(delay: 0.12)
                tips.entrance(delay: 0.18)
                Label("Analyse 100\u{A0}% locale\u{A0}: rien n'est enregistré ni envoyé.", systemImage: "wifi.slash")
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
                    .entrance(delay: 0.24)
            }
            .padding(20)
            .forgeColumn()
        }
        .scrollDismissesKeyboard(.interactively)
        .background(ForgeBackground(intensity: 0.6))
        .navigationTitle("Analyser")
        .navigationBarTitleDisplayMode(.inline)
        .onTapGesture { focused = false }
        // Changer d'onglet garde la saisie ; quitter l'app l'oublie.
        .onChange(of: scenePhase) { _, phase in if phase == .background { password = "" } }
        .onChange(of: password) { _, password in review = Self.analyze(password) }
    }

    private var input: some View {
        HStack(spacing: 12) {
            Image(systemName: "key.fill")
                .foregroundStyle(Theme.ember)
                .accessibilityHidden(true)
            Group {
                if visible {
                    TextField("Tapez un mot de passe", text: $password, prompt: .hint(typeSize > .large ? "Mot de passe" : "Tapez un mot de passe"))
                } else {
                    SecureField("Tapez un mot de passe", text: $password, prompt: .hint(typeSize > .large ? "Mot de passe" : "Tapez un mot de passe"))
                }
            }
            .font(.system(.body, design: .monospaced))
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .focused($focused)
            .submitLabel(.done)
            if !password.isEmpty {
                Button {
                    withAnimation(.snappy) { password = "" }
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(Color.textSecondary)
                        .tapTarget()
                }
                .accessibilityLabel("Effacer")
                .transition(.scale.combined(with: .opacity))
            }
            Button {
                visible.toggle()
            } label: {
                Image(systemName: visible ? "eye.slash.fill" : "eye.fill")
                    .foregroundStyle(Color.gold)
                    .contentTransition(.symbolEffect(.replace))
                    .tapTarget()
            }
            .accessibilityLabel(visible ? "Masquer" : "Afficher")
        }
        .forgeCard(padding: 16)
        .overlay(
            RoundedRectangle(cornerRadius: Theme.corner, style: .continuous)
                .strokeBorder(focused ? AnyShapeStyle(Theme.ember) : AnyShapeStyle(Color.clear), lineWidth: 1.5)
        )
        .animation(.snappy, value: focused)
        .animation(.snappy, value: password.isEmpty)
    }

    private var gauge: some View {
        let strength = review.strength
        let level = strength.level
        let progress = password.isEmpty ? 0 : strength.gauge
        return VStack(spacing: 16) {
            ZStack {
                Circle()
                    .trim(from: 0, to: 0.75)
                    .stroke(Color.track, style: StrokeStyle(lineWidth: 16, lineCap: .round))
                    .rotationEffect(.degrees(135))
                Circle()
                    .trim(from: 0, to: 0.75 * progress)
                    .stroke(
                        AngularGradient(colors: [.forgePink, .ember, .gold, level.color], center: .center, startAngle: .degrees(0), endAngle: .degrees(270)),
                        style: StrokeStyle(lineWidth: 16, lineCap: .round)
                    )
                    .rotationEffect(.degrees(135))
                    .shadow(color: level.color.opacity(0.5), radius: 10)
                VStack(spacing: 4) {
                    Text("\(Int(strength.bits.rounded()))")
                        .font(.system(size: bitsSize, weight: .heavy, design: .rounded))
                        .contentTransition(.numericText(value: strength.bits))
                    Text("bits d'entropie")
                        .font(.caption)
                        .foregroundStyle(Color.textSecondary)
                }
                .lineLimit(1)
                .minimumScaleFactor(0.5)
                .frame(maxWidth: min(gaugeSize, 280) * 0.7)
            }
            // L'anneau grandit avec le texte, sans dépasser l'écran.
            .frame(width: min(gaugeSize, 280), height: min(gaugeSize, 280))
            .padding(.top, 8)

            if password.isEmpty {
                Text("Votre mot de passe tient-il le choc\u{202F}?")
                    .font(.headline)
                    .multilineTextAlignment(.center)
                    .foregroundStyle(Color.textSecondary)
            } else {
                HStack(spacing: 8) {
                    Image(systemName: level.symbol)
                        .contentTransition(.symbolEffect(.replace))
                    Text(strength.title).contentTransition(.interpolate)
                }
                .font(.title3.weight(.bold))
                .foregroundStyle(level.color)
                .modifier(Shake(amount: review.isCommon ? 1 : 0))

                VStack(spacing: 2) {
                    Text("Craqué en moyenne en")
                        .font(.caption)
                        .foregroundStyle(Color.textSecondary)
                    Text(strength.crackTime)
                        .font(.headline)
                        .contentTransition(.interpolate)
                }
            }
        }
        .frame(maxWidth: .infinity)
        .forgeCard()
        .animation(.spring(response: 0.5, dampingFraction: 0.8), value: strength.bits)
        .accessibilityElement(children: .combine)
    }

    private var criteria: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionTitle(title: "Critères", symbol: "checklist")
            ForEach(review.rules, id: \.title) { rule in
                let ok = !password.isEmpty && rule.passed
                HStack(spacing: 12) {
                    AnimatedCheck(checked: ok)
                    Text(rule.title)
                        .font(.subheadline)
                        .foregroundStyle(ok ? Color.textPrimary : Color.textSecondary)
                    Spacer()
                }
                .accessibilityElement(children: .combine)
                .accessibilityValue(ok ? "respecté" : "non respecté")
            }
        }
        .forgeCard()
    }

    @ViewBuilder
    private var tips: some View {
        if !password.isEmpty {
            VStack(alignment: .leading, spacing: 12) {
                SectionTitle(title: "Conseils", symbol: "lightbulb.fill")
                ForEach(review.suggestions, id: \.self) { tip in
                    HStack(alignment: .top, spacing: 10) {
                        Image(systemName: "sparkle").foregroundStyle(Color.gold).accessibilityHidden(true)
                        Text(tip).font(.subheadline)
                    }
                    .transition(.move(edge: .leading).combined(with: .opacity))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .forgeCard()
            .animation(.spring(response: 0.4, dampingFraction: 0.8), value: review.suggestions)
            .transition(.opacity.combined(with: .move(edge: .bottom)))
        }
    }
}

/// A horizontal shake, for a very common password.
private struct Shake: ViewModifier, Animatable {
    var amount: Double

    var animatableData: Double {
        get { amount }
        set { amount = newValue }
    }

    func body(content: Content) -> some View {
        content.offset(x: sin(amount * .pi * 6) * 8)
    }
}
