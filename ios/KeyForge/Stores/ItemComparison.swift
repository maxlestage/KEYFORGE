import Foundation

/// Ce qui a changé dans une entrée d'une version à l'autre.
struct FieldChange: Equatable, Identifiable {
    var id = 0
    var label: String
    var symbol: String
    var kind: ItemField.Kind
    /// `nil` : le champ n'existait pas. Vide pour un code de validation, dont le secret ne se montre pas.
    var before: SecretString?
    /// `nil` : le champ n'existe plus.
    var after: SecretString?
}

extension Item {
    /// Les champs qui diffèrent entre cette version et une plus récente, dans l'ordre de la fiche.
    ///
    /// Le favori, le coffre et l'usage des codes de secours n'en sont pas : revenir à une version ne les
    /// change pas.
    func changes(to newer: Item) -> [FieldChange] {
        let old = comparedFields, new = newer.comparedFields
        var changes: [FieldChange] = []
        func add(_ field: ItemField, _ before: SecretString?, _ after: SecretString?) {
            changes.append(FieldChange(
                id: changes.count, label: field.label, symbol: field.symbol, kind: field.kind, before: before, after: after
            ))
        }
        var left = old
        for field in new {
            guard let index = left.firstIndex(where: { $0.label == field.label }) else {
                add(field, nil, field.value)
                continue
            }
            let previous = left.remove(at: index)
            if field.kind == .code {
                if otpText != newer.otpText { add(field, "", "") }
            } else if previous.value != field.value {
                // Secret dans l'une des deux versions, le champ reste masqué dans les deux.
                add(field.kind == .text ? previous : field, previous.value, field.value)
            }
        }
        for field in left { add(field, field.value, nil) }
        if case .document(let old) = payload, case .document(let new) = newer.payload, old.file != new.file, changes.isEmpty {
            changes.append(FieldChange(label: "Fichier", symbol: "doc.fill", kind: .text, before: "Autre contenu, même nom", after: "Contenu actuel"))
        }
        return changes
    }

    /// Les champs de la fiche, titre compris, sans ce qui change à l'usage.
    private var comparedFields: [ItemField] {
        var item = self
        if case .recovery(var codes) = payload {
            for index in codes.codes.indices { codes.codes[index].usedAt = nil }
            item.payload = .recovery(codes)
        }
        return [ItemField(label: "Titre", symbol: "textformat", value: SecretString(title))] + item.displayFields()
    }

    /// Le générateur de codes de l'entrée, s'il y en a un.
    var otpText: SecretString? {
        switch payload {
        case .login(let login): login.otp
        case .otp(let otp): otp.uri
        default: nil
        }
    }
}
