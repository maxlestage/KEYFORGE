import SwiftUI

struct GeneratorView: View {
    @Environment(GeneratorModel.self) private var model
    @Environment(AppSettings.self) private var settings
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @ScaledMetric(relativeTo: .largeTitle) private var pinSize: CGFloat = 40

    @Namespace private var modeNamespace
    @State private var spin = 0.0
    @State private var copied = 0
    @State private var saving: VaultItem?
    @State private var sharing: String?

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 20) {
                    header.entrance()
                    modePicker.entrance(delay: 0.05)
                    secretCard.entrance(delay: 0.1)
                    actions.entrance(delay: 0.15)
                    brocolisCard.entrance(delay: 0.18)
                    options.entrance(delay: 0.2)
                    history.entrance(delay: 0.25)
                }
                .padding(.horizontal, 20)
                .padding(.bottom, 32)
                .forgeColumn()
            }
            .scrollIndicators(.hidden)
            .background(ForgeBackground(intensity: 0.8))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    Text("Générateur").font(.headline)
                }
            }
            .sheet(item: $saving) { item in
                VaultEditView(item: item, isNew: true) { saved in
                    Task {
                        guard await vault.add(saved) else {
                            toasts.show("Non enregistré : le coffre est resté fermé", symbol: "lock.slash.fill")
                            Haptics.warning()
                            return
                        }
                        toasts.show("Enregistré dans le coffre", symbol: "lock.shield.fill")
                        Haptics.success()
                    }
                }
            }
            .sheet(isPresented: Binding(get: { sharing != nil }, set: { if !$0 { sharing = nil } })) {
                SendEncryptedView(secret: sharing ?? "")
                    .presentationDragIndicator(.visible)
            }
        }
    }

    // MARK: Header

    private var header: some View {
        HStack(spacing: 14) {
            BreathingLogo(size: 48)
            VStack(alignment: .leading, spacing: 2) {
                Text("Forgez une clé")
                    .font(.title2.weight(.heavy))
                    .foregroundStyle(Color.textPrimary)
                Text("Aléatoire, robuste, sur votre iPhone")
                    .font(.subheadline)
                    .foregroundStyle(Color.textSecondary)
            }
            Spacer()
        }
        .padding(.top, 8)
    }

    // MARK: Mode

    private var modePicker: some View {
        HStack(spacing: 4) {
            ForEach(GeneratorMode.allCases) { mode in
                Button {
                    Haptics.selection()
                    withAnimation(.spring(response: 0.4, dampingFraction: 0.78)) {
                        model.mode = mode
                    }
                } label: {
                    VStack(spacing: 3) {
                        Image(systemName: mode.symbol)
                        Text(mode.shortTitle).lineLimit(1).minimumScaleFactor(0.7)
                    }
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(model.mode == mode ? Color.onAccent : Color.textSecondary)
                    .padding(.vertical, 10)
                    .frame(maxWidth: .infinity)
                    .background {
                        if model.mode == mode {
                            Capsule()
                                .fill(Theme.ember)
                                .matchedGeometryEffect(id: "mode", in: modeNamespace)
                                .shadow(color: .ember.opacity(0.4), radius: 10)
                        }
                    }
                }
                .buttonStyle(.plain)
                .accessibilityLabel(mode.title)
                .accessibilityAddTraits(model.mode == mode ? .isSelected : [])
                .accessibilityShowsLargeContentViewer {
                    Label(mode.title, systemImage: mode.symbol)
                }
            }
        }
        // Quatre modes côte à côte : aux grandes tailles, un appui prolongé les agrandit,
        // comme sur une barre d'onglets.
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        .padding(4)
        .background(Capsule().fill(Color.surface))
        .overlay(Capsule().strokeBorder(Color.line))
    }

    // MARK: Secret

    private var secretCard: some View {
        VStack(spacing: 18) {
            SecretText(
                value: model.secret.value,
                font: model.secret.mode == .pin
                    ? .system(size: pinSize, weight: .bold, design: .monospaced)
                    : .system(.title2, design: .monospaced).weight(.semibold)
            )
            .frame(maxWidth: .infinity, minHeight: 90)
            .padding(.top, 6)
            .overlay { SparkBurst(trigger: copied) }

            StrengthBar(bits: model.secret.entropy)
            StrengthLabel(bits: model.secret.entropy)

            HStack(spacing: 6) {
                Image(systemName: "clock.arrow.circlepath")
                Text("Temps de craquage estimé : ")
                    + Text(CrackTime.describe(bits: model.secret.entropy)).bold()
            }
            .font(.footnote)
            .foregroundStyle(Color.textSecondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentTransition(.interpolate)
            .animation(.snappy, value: model.secret.entropy)

            Label("Hasard de Brocolis 🥦 : le générateur cryptographique de l'iPhone", systemImage: "dice.fill")
                .font(.caption)
                .foregroundStyle(Color.textSecondary)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .forgeCard(padding: 20)
        .overlay(
            RoundedRectangle(cornerRadius: Theme.corner, style: .continuous)
                .strokeBorder(
                    AngularGradient(
                        colors: [.ember, .forgePink, .violet, .gold, .ember],
                        center: .center,
                        angle: .degrees(spin * 2)
                    ),
                    lineWidth: 1.2
                )
                .opacity(0.7)
        )
    }

    // MARK: Actions

    private var actions: some View {
        AdaptiveRow(alignment: .top, spacing: nil) {
            RoundAction(title: "Copier", symbol: copied > 0 ? "checkmark" : "doc.on.doc", tint: .gold, bounce: copied) {
                Clipboard.copy(model.secret.value, expiry: settings.clipboardExpiry)
                copied += 1
                Haptics.success()
                let note = settings.clipboardExpiry == .never ? "" : " · effacé dans \(settings.clipboardExpiry.label)"
                toasts.show("Copié\(note)", symbol: "doc.on.doc.fill")
                Task {
                    try? await Task.sleep(for: .seconds(1.5))
                    copied = 0
                }
            }
            .frame(maxWidth: .infinity)

            Button {
                Haptics.tap(.medium)
                withAnimation(reduceMotion ? nil : .spring(response: 0.6, dampingFraction: 0.6)) {
                    spin += 360
                }
                model.regenerate()
            } label: {
                Image(systemName: "arrow.triangle.2.circlepath")
                    .font(.system(size: 30, weight: .bold))
                    .foregroundStyle(Color.onAccent)
                    .rotationEffect(.degrees(spin))
                    .frame(width: 84, height: 84)
                    .background(Circle().fill(Theme.ember))
                    .shadow(color: .ember.opacity(0.55), radius: 18, y: 6)
            }
            .buttonStyle(PressableStyle())
            .accessibilityLabel("Générer une nouvelle clé")
            .frame(maxWidth: .infinity)

            RoundAction(title: "Enregistrer", symbol: "tray.and.arrow.down.fill", tint: .violet) {
                Haptics.tap()
                saving = VaultItem(title: "", password: model.secret.value)
            }
            .frame(maxWidth: .infinity)

            RoundAction(title: "Envoyer", symbol: "paperplane.fill", tint: .forgePink) {
                Haptics.tap()
                sharing = model.secret.value
            }
            .frame(maxWidth: .infinity)
            .accessibilityHint("Chiffre ce secret en post-quantique pour un destinataire")
        }
    }

    // MARK: Brocolis

    /// L'envoi chiffré Brocolis, mis en avant sous la clé forgée.
    private var brocolisCard: some View {
        Button {
            Haptics.tap()
            sharing = model.secret.value
        } label: {
            HStack(spacing: 14) {
                Text("🥦")
                    .font(.system(size: 30))
                    .frame(width: 52, height: 52)
                    .background(Circle().fill(Color.success.opacity(0.18)))
                VStack(alignment: .leading, spacing: 3) {
                    Text("Envoyer avec Brocolis")
                        .font(.headline)
                        .foregroundStyle(Color.textPrimary)
                    Text("Chiffrée en post-quantique (X25519 + ML-KEM-768) : seul l'iPhone du destinataire pourra l'ouvrir.")
                        .font(.caption)
                        .foregroundStyle(Color.textSecondary)
                        .multilineTextAlignment(.leading)
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.right")
                    .font(.footnote.weight(.bold))
                    .foregroundStyle(Color.textSecondary)
            }
            .forgeCard(padding: 14)
            .overlay(
                RoundedRectangle(cornerRadius: Theme.corner, style: .continuous)
                    .strokeBorder(Color.success.opacity(0.35))
            )
        }
        .buttonStyle(PressableStyle())
        .accessibilityHint("Chiffre ce secret avec le protocole Brocolis v4 pour un destinataire")
    }

    // MARK: Options

    @ViewBuilder
    private var options: some View {
        @Bindable var model = model
        VStack(alignment: .leading, spacing: 16) {
            SectionTitle(title: "Options", symbol: "slider.horizontal.3")
            switch model.mode {
            case .password:
                LengthSlider(
                    title: "Longueur",
                    value: $model.password.length,
                    range: PasswordOptions.lengthRange,
                    unit: "caractères"
                )
                Divider().overlay(Color.line)
                OptionToggle(title: "Majuscules", detail: "A–Z", isOn: $model.password.uppercase)
                OptionToggle(title: "Minuscules", detail: "a–z", isOn: $model.password.lowercase)
                OptionToggle(title: "Chiffres", detail: "0–9", isOn: $model.password.digits)
                OptionToggle(title: "Symboles", detail: "!@#$%…", isOn: $model.password.symbols)
                OptionToggle(title: "Exclure les caractères ambigus", detail: "0 O o 1 l I |", isOn: $model.password.excludeAmbiguous)
            case .passphrase:
                LengthSlider(
                    title: "Nombre de mots",
                    value: $model.passphrase.wordCount,
                    range: PassphraseOptions.wordRange,
                    unit: "mots"
                )
                Divider().overlay(Color.line)
                VStack(alignment: .leading, spacing: 10) {
                    Text("Séparateur").font(.subheadline.weight(.medium))
                    Picker("Séparateur", selection: $model.passphrase.separator) {
                        ForEach(PassphraseSeparator.allCases) { separator in
                            Text(separator.label).tag(separator)
                        }
                    }
                    .pickerStyle(.segmented)
                }
                OptionToggle(title: "Capitaliser", detail: "Chaque mot commence par une majuscule", isOn: $model.passphrase.capitalize)
                OptionToggle(title: "Ajouter un chiffre", detail: "Un chiffre au hasard dans un mot", isOn: $model.passphrase.includeNumber)
                Label("Liste de \(model.words.words.count) mots français : \(Int(model.words.bitsPerWord)) bits par mot.", systemImage: "info.circle")
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
            case .gibberish:
                LengthSlider(
                    title: "Longueur",
                    value: $model.gibberish.length,
                    range: GibberishOptions.lengthRange,
                    unit: "caractères"
                )
                Divider().overlay(Color.line)
                OptionToggle(
                    title: "Unicode",
                    detail: "Accents, grec et symboles : é ø ß λ Ω € § ¶ …",
                    isOn: $model.gibberish.unicode
                )
                Label(
                    "\(model.gibberish.pool.count) caractères possibles : \(String(format: "%.1f", log2(Double(model.gibberish.pool.count)))) bits par caractère. Certains sites refusent l'Unicode : coupez-le pour s'en tenir à l'ASCII.",
                    systemImage: "info.circle"
                )
                .font(.footnote)
                .foregroundStyle(Color.textSecondary)
            case .pin:
                LengthSlider(
                    title: "Nombre de chiffres",
                    value: $model.pin.length,
                    range: PinOptions.lengthRange,
                    unit: "chiffres"
                )
                Label("Un code PIN se protège surtout par le nombre d'essais autorisés : réservez-le aux cartes et aux appareils.", systemImage: "info.circle")
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
            }
        }
        .forgeCard()
        .animation(.spring(response: 0.45, dampingFraction: 0.85), value: model.mode)
    }

    // MARK: History

    @ViewBuilder
    private var history: some View {
        if !model.history.isEmpty {
            VStack(alignment: .leading, spacing: 12) {
                SectionTitle(title: "Cette session", symbol: "clock")
                ForEach(Array(model.history.prefix(5).enumerated()), id: \.offset) { _, secret in
                    HStack {
                        Text(secret.value)
                            .font(.system(.footnote, design: .monospaced))
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .foregroundStyle(Color.textPrimary.opacity(0.85))
                        Spacer()
                        Circle()
                            .fill(secret.strength.color)
                            .frame(width: 8, height: 8)
                            .accessibilityElement()
                            .accessibilityLabel("Robustesse : \(secret.strength.title)")
                        Button {
                            Clipboard.copy(secret.value, expiry: settings.clipboardExpiry)
                            Haptics.success()
                            toasts.show("Copié", symbol: "doc.on.doc.fill")
                        } label: {
                            Image(systemName: "doc.on.doc").foregroundStyle(Color.gold).tapTarget()
                        }
                        .accessibilityLabel("Copier")
                    }
                    .transition(.asymmetric(insertion: .move(edge: .top).combined(with: .opacity), removal: .opacity))
                }
                Text("Effacé dès que l'app passe en arrière-plan.")
                    .font(.caption)
                    .foregroundStyle(Color.textSecondary)
            }
            .forgeCard()
            .animation(.spring(response: 0.45, dampingFraction: 0.8), value: model.generation)
        }
    }
}

// MARK: - Controls

struct LengthSlider: View {
    let title: String
    @Binding var value: Int
    let range: ClosedRange<Int>
    let unit: String

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                Text(title).font(.subheadline.weight(.medium))
                Spacer()
                Text("\(value)")
                    .font(.title2.monospacedDigit().weight(.heavy))
                    .foregroundStyle(Theme.ember)
                    .contentTransition(.numericText(value: Double(value)))
                    .animation(.snappy, value: value)
                Text(unit).font(.caption).foregroundStyle(Color.textSecondary)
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

    var body: some View {
        Toggle(isOn: $isOn) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.subheadline.weight(.medium))
                Text(detail).font(.caption).foregroundStyle(Color.textSecondary)
            }
        }
        .onChange(of: isOn) { _, _ in Haptics.selection() }
        .tint(.ember)
    }
}
