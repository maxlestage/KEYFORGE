import SwiftUI

/// Les réglages du mode choisi : son curseur d'abord, le reste ensuite.
struct GeneratorOptionsCard: View {
    @Environment(GeneratorModel.self) private var model

    var body: some View {
        @Bindable var model = model
        VStack(alignment: .leading, spacing: 16) {
            SectionTitle(title: "Options", symbol: "slider.horizontal.3")
            switch model.mode {
            case .password: PasswordControls(options: $model.password)
            case .passphrase: PassphraseControls(options: $model.passphrase)
            case .pin: PinControls(options: $model.pin)
            case .gibberish: GibberishControls(options: $model.gibberish, bits: model.secret.strength.bits)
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

    // MARK: Les modes techniques

    @ViewBuilder
    private var apiKey: some View {
        @Bindable var model = model
        LengthSlider(title: "Partie aléatoire", value: $model.apiKey.length, range: ApiKeyOptions.lengthRange, unit: "caractères")
        OptionLine()
        choice("Alphabet", $model.apiKey.alphabet)
        TextOption(title: "Préfixe", text: $model.apiKey.prefix, hint: "key_")
        OptionNote("Le préfixe dit à quoi sert la clé. Il est public, et ne compte pas dans la robustesse.")
    }

    @ViewBuilder
    private var token: some View {
        @Bindable var model = model
        LengthSlider(title: "Octets aléatoires", value: $model.token.bytes, range: TokenOptions.bytesRange, unit: "octets")
        OptionLine()
        choice("Écriture", $model.token.encoding)
        OptionNote("Pour une session, un webhook, une clé de signature\u{A0}: 32 octets suffisent partout.")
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
        OptionLine()
        choice("Alphabet", $model.recoveryCodes.alphabet)
        OptionNote("Un code par ligne, chacun utilisable une fois. La robustesse affichée est celle d'un seul code.")
    }

    @ViewBuilder
    private var uuid: some View {
        @Bindable var model = model
        LengthSlider(title: "Nombre d'UUID", value: $model.uuid.count, range: UuidOptions.countRange, unit: "UUID")
        OptionLine()
        choice("Version", $model.uuid.version)
        OptionToggle(title: "Majuscules", detail: "A–F au lieu de a–f", isOn: $model.uuid.uppercase)
        OptionToggle(title: "Tirets", detail: "En cinq groupes\u{A0}: 8-4-4-4-12", isOn: $model.uuid.hyphens)
        if model.uuid.count > 1 { OptionNote("Un UUID par ligne. La robustesse affichée est celle d'un seul.") }
        OptionNote(model.uuid.version == .v4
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
            OptionLine()
            choice("Caractères", $model.template.groups.draw)
            if model.template.groups.count > 1 { SeparatorPicker(selection: $model.template.groups.separator) }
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
                OptionNote("La ponctuation et l'espace s'écrivent telles quelles.")
            }
            .padding(.top, 10)
        } label: {
            Text("Ce que chaque caractère tire").font(.subheadline.weight(.medium)).frame(minHeight: 44)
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
struct TextOption: View {
    let title: String
    @Binding var text: String
    let hint: String
    var keyboard = UIKeyboardType.asciiCapable

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.subheadline.weight(.medium)).accessibilityHidden(true)
            TextField(title, text: $text, prompt: .hint(hint))
                .font(.system(.body, design: .monospaced))
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .keyboardType(keyboard)
                .padding(14)
                .background(Color.well, in: RoundedRectangle(cornerRadius: 14))
                .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(Color.line))
        }
    }
}
