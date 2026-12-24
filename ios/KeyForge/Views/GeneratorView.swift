import SwiftUI

struct GeneratorView: View {
    @Environment(GeneratorModel.self) private var model
    @Environment(AppSettings.self) private var settings
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(AppNavigation.self) private var navigation
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @ScaledMetric(relativeTo: .largeTitle) private var pinSize: CGFloat = 40
    @ScaledMetric(relativeTo: .title3) private var listHeight: CGFloat = 150

    @State private var spin = 0.0
    @State private var copied = 0
    @State private var saving: NewLogin?
    @State private var storing: SecretToStore?
    @State private var sharing: SecretToSend?
    @State private var showsProfiles = false
    @State private var showsWholeHistory = false

    var body: some View {
        NavigationStack {
            ScrollView {
                // Sur un grand écran, les réglages d'un côté, le secret de l'autre.
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .top, spacing: 24) {
                        VStack(spacing: 20) { settingsColumn }.frame(maxWidth: .infinity)
                        VStack(spacing: 20) { secretColumn }.frame(maxWidth: .infinity)
                    }
                    .padding(.horizontal, 28)
                    .padding(.top, 12)
                    .frame(minWidth: 860, idealWidth: 860, maxWidth: 1160)
                    VStack(spacing: 20) {
                        header.entrance()
                        ModePicker().entrance(delay: 0.05)
                        secretCard.entrance(delay: 0.1)
                        actions.entrance(delay: 0.15)
                        // Près du mode et du secret : chaque mode se règle, et cela se voit sans chercher.
                        GeneratorOptionsCard().entrance(delay: 0.17)
                        brocolisCard.entrance(delay: 0.19)
                        shortcuts.entrance(delay: 0.21)
                        history.entrance(delay: 0.25)
                    }
                    .padding(.horizontal, 20)
                    .forgeColumn()
                }
                .padding(.bottom, 32)
                .frame(maxWidth: .infinity)
            }
            .scrollIndicators(.hidden)
            .scrollDismissesKeyboard(.interactively)
            .background(ForgeBackground(intensity: 0.8))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    Text("Générateur").font(.headline)
                }
            }
            .sidebarButton()
            .sheet(item: $saving) { new in
                LoginEditView(new: new.draft, onSaved: saved)
            }
            .sheet(item: $storing) { new in
                StoreSecretView(secret: new.secret, onSaved: saved)
            }
            .sheet(item: $sharing) { secret in
                SendEncryptedView(secret: secret.value)
            }
            .sheet(isPresented: $showsProfiles) { ProfileListView() }
        }
    }

    @ViewBuilder
    private var settingsColumn: some View {
        header.entrance()
        ModePicker().entrance(delay: 0.05)
        shortcuts.entrance(delay: 0.08)
        GeneratorOptionsCard().entrance(delay: 0.12)
    }

    @ViewBuilder
    private var secretColumn: some View {
        secretCard.entrance(delay: 0.08)
        actions.entrance(delay: 0.12)
        brocolisCard.entrance(delay: 0.16)
        history.entrance(delay: 0.2)
    }

    private func saved(_ ids: [UUID]) {
        toasts.show("Enregistré dans le coffre", symbol: "lock.shield.fill")
        // Fermé, le coffre le reste.
        if vault.isOpen { navigation.showAdded(ids) }
    }

    // MARK: Header

    private var header: some View {
        HStack(spacing: 14) {
            BreathingLogo(size: 48)
            VStack(alignment: .leading, spacing: 2) {
                Text("Forgez une clé")
                    .font(.title2.weight(.heavy))
                    .foregroundStyle(Color.textPrimary)
                Text("Aléatoire, robuste, sur votre appareil")
                    .font(.subheadline)
                    .foregroundStyle(Color.textSecondary)
            }
            Spacer()
        }
        .padding(.top, 8)
    }

    // MARK: Profils et analyse

    private var shortcuts: some View {
        VStack(spacing: 10) {
            Button { showsProfiles = true } label: {
                Label("Profils prêts à l'emploi", systemImage: "wand.and.stars").wideLabel()
            }
            .accessibilityHint("Site, administrateur, développeur, code temporaire…")
            NavigationLink { AnalyzerView() } label: {
                Label("Analyser un mot de passe", systemImage: "gauge.with.needle.fill").wideLabel()
            }
            .accessibilityHint("Sa robustesse, le temps pour le casser et des conseils")
        }
        .buttonStyle(.bordered)
        .tint(.ember)
    }

    // MARK: Secret

    private var secretCard: some View {
        VStack(spacing: 18) {
            if let problem = model.problem {
                // Un modèle ou un préfixe refusé : rien à copier tant qu'il n'est pas corrigé.
                ErrorLine(message: problem).frame(minHeight: 90)
            } else {
                secretContents
            }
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

    /// Un PIN en grand ; des codes ou un long jeton plus serrés.
    private var secretFont: Font {
        switch model.secret.mode {
        case .pin: .system(size: pinSize, weight: .bold, design: .monospaced)
        // Plusieurs : assez petits pour tenir chacun sur sa ligne.
        case .uuid where model.uuid.count > 1: .system(.footnote, design: .monospaced).weight(.semibold)
        case .apiKey, .token, .recoveryCodes, .uuid: .system(.title3, design: .monospaced).weight(.semibold)
        default: .system(.title2, design: .monospaced).weight(.semibold)
        }
    }

    /// Une liste défile dans une hauteur fixe : en ajouter un ne pousse pas le curseur sous le doigt.
    @ViewBuilder
    private var secretText: some View {
        switch model.secret.mode {
        case .recoveryCodes, .uuid:
            let lines = model.secret.value.value.components(separatedBy: "\n")
            ScrollView {
                // Un texte par ligne : replié sur deux, chacun se distingue encore du suivant.
                VStack(spacing: 10) {
                    ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                        SecretText(value: line, font: secretFont, isAnimated: lines.count <= 4)
                    }
                }
                .frame(maxWidth: .infinity, minHeight: listHeight)
            }
            .scrollIndicators(.visible)
            .scrollBounceBehavior(.basedOnSize)
            .frame(height: listHeight)
            // La liste peut en cacher : leur nombre se lit toujours, sa place aussi est réservée.
            Text("\(lines.count) en tout\u{A0}: la liste défile")
                .font(.caption)
                .foregroundStyle(Color.textSecondary)
                .opacity(lines.count > 4 ? 1 : 0)
                .accessibilityHidden(lines.count <= 4)
        default:
            SecretText(value: model.secret.value.value, font: secretFont)
                .frame(maxWidth: .infinity, minHeight: 90)
        }
    }

    private var secretContents: some View {
        VStack(spacing: 18) {
            secretText
                .padding(.top, 6)
                .overlay { SparkBurst(trigger: copied) }

            StrengthBar(strength: model.secret.strength)
            StrengthLabel(strength: model.secret.strength)

            HStack(spacing: 6) {
                Image(systemName: "clock.arrow.circlepath").accessibilityHidden(true)
                Text("Temps de craquage estimé\u{A0}: ")
                    + Text(model.secret.strength.crackTime).bold()
            }
            .font(.footnote)
            .foregroundStyle(Color.textSecondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentTransition(.interpolate)
            .animation(.snappy, value: model.secret.strength)

            Label("Hasard de Brocolis 🥦\u{A0}: le générateur cryptographique de l'appareil", systemImage: "dice.fill")
                .font(.caption)
                .foregroundStyle(Color.textSecondary)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    // MARK: Actions

    private var actions: some View {
        AdaptiveRow(alignment: .top, spacing: nil) {
            RoundAction(title: "Copier", symbol: copied > 0 ? "checkmark" : "doc.on.doc", tint: .gold, bounce: copied) {
                copy(model.secret.value)
                copied += 1
                Task {
                    try? await Task.sleep(for: .seconds(1.5))
                    copied = 0
                }
            }
            .frame(maxWidth: .infinity)
            .disabled(model.problem != nil)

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
                if model.secret.isForLogin {
                    saving = NewLogin(draft: LoginDraft(password: model.secret.value))
                } else {
                    storing = SecretToStore(secret: model.secret)
                }
            }
            .frame(maxWidth: .infinity)
            .disabled(model.problem != nil)

            RoundAction(title: "Envoyer", symbol: "paperplane.fill", tint: .forgePink) {
                Haptics.tap()
                sharing = SecretToSend(value: model.secret.value)
            }
            .frame(maxWidth: .infinity)
            .disabled(model.problem != nil)
            .accessibilityHint("Chiffre ce secret en post-quantique pour un destinataire")
        }
    }

    private func copy(_ secret: SecretString) {
        Clipboard.copy(secret, policy: settings.policy)
        Haptics.success()
        toasts.show("Copié · effacé dans \(durationLabel(settings.policy.clipboardClear))", symbol: "doc.on.doc.fill")
    }

    // MARK: Brocolis

    /// L'envoi chiffré Brocolis, mis en avant sous la clé forgée.
    private var brocolisCard: some View {
        Button {
            Haptics.tap()
            sharing = SecretToSend(value: model.secret.value)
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
                    Text("Chiffrée en post-quantique (X25519 + ML-KEM-768)\u{A0}: seul l'appareil du destinataire pourra l'ouvrir.")
                        .font(.caption)
                        .foregroundStyle(Color.textSecondary)
                        .multilineTextAlignment(.leading)
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.right")
                    .font(.footnote.weight(.bold))
                    .foregroundStyle(Color.textSecondary)
                    .accessibilityHidden(true)
            }
            .forgeCard(padding: 14)
            .overlay(
                RoundedRectangle(cornerRadius: Theme.corner, style: .continuous)
                    .strokeBorder(Color.success.opacity(0.35))
            )
        }
        .buttonStyle(PressableStyle())
        .disabled(model.problem != nil)
        .accessibilityHint("Chiffre ce secret avec le protocole Brocolis v4 pour un destinataire")
    }

    // MARK: History

    @ViewBuilder
    private var history: some View {
        if !model.history.isEmpty {
            VStack(alignment: .leading, spacing: 12) {
                SectionTitle(title: "Cette session", symbol: "clock")
                ForEach(Array(model.history.prefix(showsWholeHistory ? .max : 5).enumerated()), id: \.offset) { _, secret in
                    HStack {
                        Text(secret.value.value)
                            .font(.system(.footnote, design: .monospaced))
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .foregroundStyle(Color.textPrimary.opacity(0.85))
                        Spacer()
                        Circle()
                            .fill(secret.strength.level.color)
                            .frame(width: 8, height: 8)
                            .accessibilityElement()
                            .accessibilityLabel("Robustesse\u{A0}: \(secret.strength.title)")
                        Button {
                            copy(secret.value)
                        } label: {
                            Image(systemName: "doc.on.doc").foregroundStyle(Color.gold).tapTarget()
                        }
                        .accessibilityLabel("Copier")
                    }
                    .transition(.asymmetric(insertion: .move(edge: .top).combined(with: .opacity), removal: .opacity))
                }
                AdaptiveRow {
                    if model.history.count > 5 {
                        Button {
                            withAnimation(.snappy) { showsWholeHistory.toggle() }
                        } label: {
                            Text(showsWholeHistory ? "Réduire" : "Tout voir (\(model.history.count))").linkLabel()
                        }
                    }
                    Spacer(minLength: 0)
                    Button(role: .destructive) { model.clearHistory() } label: { Text("Effacer l'historique").linkLabel() }
                        .tint(.danger)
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
