import SwiftUI

/// Les réglages du mode choisi : son curseur d'abord, le reste ensuite.
struct GeneratorOptionsCard: View {
    @Environment(GeneratorModel.self) private var model

    private static let words = passphraseWords().count

    /// D'après le secret affiché : le cœur connaît son alphabet.
    private var bitsPerCharacter: Double {
        model.secret.strength.bits / Double(max(model.secret.value.value.count, 1))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            SectionTitle(title: "Options", symbol: "slider.horizontal.3")
            switch model.mode {
            case .password: password
            case .passphrase: passphrase
            case .pin: pin
            case .gibberish: gibberish
            case .apiKey: apiKey
            case .token: token
            case .recoveryCodes: recoveryCodes
            case .uuid: uuid
            case .template: template
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
        .animation(.spring(response: 0.45, dampingFraction: 0.85), value: model.mode)
    }

    private var line: some View { Divider().overlay(Color.line) }

    private func note(_ text: String) -> some View {
        Label(text, systemImage: "info.circle").font(.footnote).foregroundStyle(Color.textSecondary)
    }

    // MARK: Les quatre modes d'origine

    @ViewBuilder
    private var password: some View {
        @Bindable var model = model
        LengthSlider(title: "Longueur", value: $model.password.length, range: PasswordOptions.lengthRange, unit: "caractères")
        line
        OptionToggle(title: "Majuscules", detail: "A–Z", isOn: $model.password.uppercase)
        OptionToggle(title: "Minuscules", detail: "a–z", isOn: $model.password.lowercase)
        OptionToggle(title: "Chiffres", detail: "0–9", isOn: $model.password.digits)
        OptionToggle(title: "Symboles", detail: "!@#$%…", isOn: $model.password.symbols)
        OptionToggle(title: "Exclure les caractères ambigus", detail: "0 O o 1 l I |", isOn: $model.password.excludeAmbiguous)
    }

    @ViewBuilder
    private var passphrase: some View {
        @Bindable var model = model
        LengthSlider(title: "Nombre de mots", value: $model.passphrase.wordCount, range: PassphraseOptions.wordRange, unit: "mots")
        line
        separator($model.passphrase.separator)
        OptionToggle(title: "Capitaliser", detail: "Chaque mot commence par une majuscule", isOn: $model.passphrase.capitalize)
        OptionToggle(title: "Ajouter un chiffre", detail: "Un chiffre au hasard dans un mot", isOn: $model.passphrase.includeNumber)
        note("Liste de \(Self.words) mots français\u{A0}: \(Int(log2(Double(Self.words)))) bits par mot.")
    }

    @ViewBuilder
    private var pin: some View {
        @Bindable var model = model
        LengthSlider(title: "Nombre de chiffres", value: $model.pin.length, range: PinOptions.lengthRange, unit: "chiffres")
        note("Un code PIN se protège surtout par le nombre d'essais autorisés\u{A0}: réservez-le aux cartes et aux appareils.")
    }

    @ViewBuilder
    private var gibberish: some View {
        @Bindable var model = model
        LengthSlider(title: "Longueur", value: $model.gibberish.length, range: GibberishOptions.lengthRange, unit: "caractères")
        line
        OptionToggle(title: "Unicode", detail: "Accents, grec et symboles\u{A0}: é ø ß λ Ω € § ¶ …", isOn: $model.gibberish.unicode)
        note("Environ \(bitsPerCharacter.formatted(.number.precision(.fractionLength(1)))) bits par caractère. Certains sites refusent l'Unicode\u{A0}: coupez-le pour s'en tenir à l'ASCII.")
    }

    // MARK: Les modes techniques

    @ViewBuilder
    private var apiKey: some View {
        @Bindable var model = model
        LengthSlider(title: "Partie aléatoire", value: $model.apiKey.length, range: ApiKeyOptions.lengthRange, unit: "caractères")
        line
        choice("Alphabet", $model.apiKey.alphabet)
        TextOption(title: "Préfixe", text: $model.apiKey.prefix, hint: "key_")
        note("Le préfixe dit à quoi sert la clé. Il est public, et ne compte pas dans la robustesse.")
    }

    @ViewBuilder
    private var token: some View {
        @Bindable var model = model
        LengthSlider(title: "Octets aléatoires", value: $model.token.bytes, range: TokenOptions.bytesRange, unit: "octets")
        line
        choice("Écriture", $model.token.encoding)
        note("Pour une session, un webhook, une clé de signature\u{A0}: 32 octets suffisent partout.")
    }

    @ViewBuilder
    private var recoveryCodes: some View {
        @Bindable var model = model
        LengthSlider(title: "Nombre de codes", value: $model.recoveryCodes.count, range: RecoveryCodesOptions.countRange, unit: "codes")
        LengthSlider(title: "Groupes par code", value: $model.recoveryCodes.groups, range: RecoveryCodesOptions.groupsRange, unit: "groupes")
        LengthSlider(
            title: "Taille d'un groupe", value: $model.recoveryCodes.groupLength,
            range: RecoveryCodesOptions.groupLengthRange, unit: "caractères"
        )
        line
        choice("Alphabet", $model.recoveryCodes.alphabet)
        note("Un code par ligne, chacun utilisable une fois. La robustesse affichée est celle d'un seul code.")
    }

    @ViewBuilder
    private var uuid: some View {
        @Bindable var model = model
        LengthSlider(title: "Nombre d'UUID", value: $model.uuid.count, range: UuidOptions.countRange, unit: "UUID")
        line
        choice("Version", $model.uuid.version)
        OptionToggle(title: "Majuscules", detail: "A–F au lieu de a–f", isOn: $model.uuid.uppercase)
        OptionToggle(title: "Tirets", detail: "En cinq groupes\u{A0}: 8-4-4-4-12", isOn: $model.uuid.hyphens)
        if model.uuid.count > 1 { note("Un UUID par ligne. La robustesse affichée est celle d'un seul.") }
        note(model.uuid.version == .v4
            ? "Entièrement aléatoire. Un UUID sert à nommer sans doublon, plutôt qu'à protéger."
            : "Commence par la date du tirage, que tout le monde peut lire\u{A0}: pratique pour trier, à éviter comme secret.")
    }

    @ViewBuilder
    private var template: some View {
        @Bindable var model = model
        if model.template.isWritten {
            TextOption(title: "Modèle", text: $model.template.written, hint: "XXXXX-XXXXX")
            legend
        } else {
            LengthSlider(title: "Nombre de groupes", value: $model.template.groups.count, range: TemplateGroups.countRange, unit: "groupes")
            LengthSlider(title: "Taille d'un groupe", value: $model.template.groups.length, range: TemplateGroups.lengthRange, unit: "caractères")
            line
            choice("Caractères", $model.template.groups.draw)
            if model.template.groups.count > 1 { separator($model.template.groups.separator) }
        }
        OptionToggle(title: "Exclure les caractères ambigus", detail: "0 O o 1 l I |", isOn: $model.template.excludeAmbiguous)
        OptionToggle(title: "Écrire le modèle", detail: "Un format à vous, comme AAA-999-xxxx", isOn: $model.template.isWritten)
    }

    private var legend: some View {
        DisclosureGroup {
            VStack(alignment: .leading, spacing: 10) {
                ForEach(TemplateOptions.legend, id: \.symbol) { entry in
                    AdaptiveRow {
                        CodeName(name: entry.symbol).frame(minWidth: 44)
                        Text(entry.meaning)
                            .font(.subheadline)
                            .foregroundStyle(Color.textSecondary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .accessibilityElement(children: .combine)
                }
                note("La ponctuation et l'espace s'écrivent telles quelles.")
            }
            .padding(.top, 10)
        } label: {
            Text("Ce que chaque caractère tire").font(.subheadline.weight(.medium)).frame(minHeight: 44)
        }
    }

    private func separator(_ selection: Binding<PassphraseSeparator>) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Séparateur").font(.subheadline.weight(.medium))
            Picker("Séparateur", selection: selection) {
                ForEach(PassphraseSeparator.allCases) { Text($0.label).tag($0) }
            }
            .pickerStyle(.segmented)
        }
    }

    private func choice<Value: NamedChoice>(_ title: String, _ selection: Binding<Value>) -> some View {
        AdaptiveRow {
            Text(title).font(.subheadline.weight(.medium))
            Picker(title, selection: selection) {
                ForEach(Array(Value.allCases), id: \.self) { Text($0.label).tag($0) }
            }
            .pickerStyle(.menu)
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .trailing)
        }
    }
}

/// Un texte technique à écrire : un préfixe, un modèle.
private struct TextOption: View {
    let title: String
    @Binding var text: String
    let hint: String

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.subheadline.weight(.medium)).accessibilityHidden(true)
            TextField(title, text: $text, prompt: .hint(hint))
                .font(.system(.body, design: .monospaced))
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .keyboardType(.asciiCapable)
                .padding(14)
                .background(Color.well, in: RoundedRectangle(cornerRadius: 14))
                .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(Color.line))
        }
    }
}
