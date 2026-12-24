import SwiftUI

// Les réglages d'un secret à tirer, partagés par le générateur, les éditeurs du coffre et l'extension de
// remplissage.

// MARK: Les quatre modes d'origine

struct PasswordControls: View {
    @Binding var options: PasswordOptions

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            LengthSlider(title: "Longueur", value: $options.length, range: PasswordOptions.lengthRange, unit: "caractères")
            OptionLine()
            OptionToggle(title: "Majuscules", detail: "A–Z", isOn: $options.uppercase)
            OptionToggle(title: "Minuscules", detail: "a–z", isOn: $options.lowercase)
            OptionToggle(title: "Chiffres", detail: "0–9", isOn: $options.digits)
            OptionToggle(title: "Symboles", detail: "!@#$%…", isOn: $options.symbols)
            OptionToggle(title: "Exclure les caractères ambigus", detail: "0 O o 1 l I |", isOn: $options.excludeAmbiguous)
        }
    }
}

struct PassphraseControls: View {
    @Binding var options: PassphraseOptions

    private static let words = passphraseWords().count

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            LengthSlider(title: "Nombre de mots", value: $options.wordCount, range: PassphraseOptions.wordRange, unit: "mots")
            OptionLine()
            SeparatorPicker(selection: $options.separator)
            OptionToggle(title: "Capitaliser", detail: "Chaque mot commence par une majuscule", isOn: $options.capitalize)
            OptionToggle(title: "Ajouter un chiffre", detail: "Un chiffre au hasard dans un mot", isOn: $options.includeNumber)
            OptionNote("Liste de \(Self.words) mots français\u{A0}: \(Int(log2(Double(Self.words)))) bits par mot.")
        }
    }
}

struct PinControls: View {
    @Binding var options: PinOptions

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            LengthSlider(title: "Nombre de chiffres", value: $options.length, range: PinOptions.lengthRange, unit: "chiffres")
            OptionNote("Un code PIN se protège surtout par le nombre d'essais autorisés\u{A0}: réservez-le aux cartes et aux appareils.")
        }
    }
}

struct GibberishControls: View {
    @Binding var options: GibberishOptions
    /// L'entropie du secret affiché : le cœur connaît son alphabet.
    let bits: Double

    private var bitsPerCharacter: Double { bits / Double(max(options.length, 1)) }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            LengthSlider(title: "Longueur", value: $options.length, range: GibberishOptions.lengthRange, unit: "caractères")
            OptionLine()
            OptionToggle(title: "Unicode", detail: "Accents, grec et symboles\u{A0}: é ø ß λ Ω € § ¶ …", isOn: $options.unicode)
            OptionNote("Environ \(bitsPerCharacter.formatted(.number.precision(.fractionLength(1)))) bits par caractère. Certains sites refusent l'Unicode\u{A0}: coupez-le pour s'en tenir à l'ASCII.")
        }
    }
}

// MARK: Les éléments

struct OptionLine: View {
    var body: some View { Divider().overlay(Color.line) }
}

struct OptionNote: View {
    let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        Label(text, systemImage: "info.circle").font(.footnote).foregroundStyle(Color.textSecondary)
    }
}

struct SeparatorPicker: View {
    @Binding var selection: PassphraseSeparator

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Séparateur").font(.subheadline.weight(.medium))
            Picker("Séparateur", selection: $selection) {
                ForEach(PassphraseSeparator.allCases) { Text($0.label).tag($0) }
            }
            .pickerStyle(.segmented)
        }
    }
}

struct LengthSlider: View {
    let title: String
    @Binding var value: Int
    let range: ClosedRange<Int>
    let unit: String
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if typeSize.isAccessibilitySize {
                // Côte à côte, de grands mots se couperaient lettre par lettre.
                name
                amount
            } else {
                HStack(alignment: .firstTextBaseline) {
                    name
                    Spacer()
                    amount
                }
            }
            HStack(spacing: 12) {
                StepButton(symbol: "minus") { if value > range.lowerBound { value -= 1 } }
                ScrollSafeSlider(value: $value, range: range)
                    .accessibilityLabel(title)
                    .accessibilityValue("\(value) \(unit)")
                StepButton(symbol: "plus") { if value < range.upperBound { value += 1 } }
            }
        }
        .onChange(of: value) { _, _ in Haptics.selection() }
    }

    private var name: some View { Text(title).font(.subheadline.weight(.medium)) }

    /// « 20 caractères », que le curseur dit déjà à VoiceOver.
    private var amount: some View {
        HStack(alignment: .firstTextBaseline) {
            Text("\(value)")
                .font(.title2.monospacedDigit().weight(.heavy))
                .foregroundStyle(Theme.ember)
                .contentTransition(.numericText(value: Double(value)))
                .animation(.snappy, value: value)
            Text(unit).font(.caption).foregroundStyle(Color.textSecondary)
        }
        .lineLimit(1)
        .minimumScaleFactor(0.6)
        .accessibilityHidden(true)
    }
}

/// Un curseur qui ne bouge qu'avec un geste horizontal. Dans une page qui défile, le
/// `Slider` d'iOS prend le doigt dès qu'il le touche : un glissement vertical pour
/// faire défiler la page changeait la valeur au passage. Ici, la direction du geste est
/// décidée sur ses premiers points : franchement horizontale, le curseur suit le doigt ;
/// sinon la page défile et la valeur ne change pas. Un toucher place le curseur.
struct ScrollSafeSlider: View {
    @Binding var value: Int
    let range: ClosedRange<Int>

    /// La direction du geste en cours, décidée une fois pour toutes à son début.
    @State private var axis: Axis?
    /// Le point de départ du geste en cours : un nouveau point, c'est un nouveau geste
    /// (même si le précédent a été interrompu par le défilement sans se terminer).
    @State private var gestureStart: CGPoint?
    @GestureState private var touching = false

    private let thumb: CGFloat = 28

    var body: some View {
        GeometryReader { proxy in
            let usable = max(proxy.size.width - thumb, 1)
            let offset = usable * fraction
            ZStack(alignment: .leading) {
                Capsule()
                    .fill(Color.surfaceHigh)
                    .frame(height: 6)
                Capsule()
                    .fill(Theme.ember)
                    .frame(width: offset + thumb / 2, height: 6)
                Circle()
                    .fill(Color.knob)
                    .overlay(Circle().strokeBorder(Color.line))
                    .frame(width: thumb, height: thumb)
                    .shadow(color: .shadow, radius: 4, y: 2)
                    .scaleEffect(touching && axis == .horizontal ? 1.15 : 1)
                    .animation(.snappy(duration: 0.15), value: touching && axis == .horizontal)
                    .offset(x: offset)
            }
            .frame(maxHeight: .infinity)
            // 34 points de haut, 44 au toucher.
            .contentShape(Rectangle().inset(by: -5))
            // En même temps que le défilement, jamais à sa place : la page défile toujours.
            .simultaneousGesture(
                DragGesture(minimumDistance: 6)
                    .updating($touching) { _, state, _ in state = true }
                    .onChanged { drag in
                        if gestureStart != drag.startLocation {
                            gestureStart = drag.startLocation
                            axis = nil
                        }
                        if axis == nil {
                            let dx = abs(drag.translation.width)
                            let dy = abs(drag.translation.height)
                            guard max(dx, dy) >= 6 else { return }
                            axis = dx > dy * 1.4 ? .horizontal : .vertical
                        }
                        guard axis == .horizontal else { return }
                        set(x: drag.location.x, usable: usable)
                    }
                    .onEnded { _ in
                        axis = nil
                        gestureStart = nil
                    }
            )
            .onTapGesture(count: 1, coordinateSpace: .local) { location in
                set(x: location.x, usable: usable)
            }
        }
        .frame(height: 34)
        .accessibilityElement()
        .accessibilityAdjustableAction { direction in
            switch direction {
            case .increment: if value < range.upperBound { value += 1 }
            case .decrement: if value > range.lowerBound { value -= 1 }
            @unknown default: break
            }
        }
    }

    private var span: Int { max(range.upperBound - range.lowerBound, 1) }

    private var fraction: CGFloat {
        CGFloat(min(max(value, range.lowerBound), range.upperBound) - range.lowerBound) / CGFloat(span)
    }

    private func set(x: CGFloat, usable: CGFloat) {
        let ratio = min(max((x - thumb / 2) / usable, 0), 1)
        let new = range.lowerBound + Int((ratio * CGFloat(span)).rounded())
        if new != value { value = new }
    }
}

private struct StepButton: View {
    let symbol: String
    let action: () -> Void

    var body: some View {
        Button {
            Haptics.tap()
            action()
        } label: {
            Image(systemName: symbol)
                .font(.footnote.weight(.bold))
                .frame(width: 32, height: 32)
                .background(Circle().fill(Color.surfaceHigh))
                .tapTarget(margin: 6)
        }
        .buttonStyle(PressableStyle())
        .accessibilityLabel(symbol == "plus" ? "Augmenter" : "Diminuer")
    }
}

struct OptionToggle: View {
    let title: String
    let detail: String
    @Binding var isOn: Bool
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Group {
            if typeSize.isAccessibilitySize {
                // L'interrupteur sous le texte, à qui il laisse toute la largeur.
                VStack(alignment: .leading, spacing: 8) {
                    texts.accessibilityHidden(true)
                    Toggle(title, isOn: $isOn).labelsHidden().accessibilityHint(detail)
                }
            } else {
                Toggle(isOn: $isOn) { texts }
            }
        }
        .onChange(of: isOn) { _, _ in Haptics.selection() }
        .tint(.ember)
    }

    private var texts: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).font(.subheadline.weight(.medium))
            Text(detail).font(.caption).foregroundStyle(Color.textSecondary)
        }
    }
}
