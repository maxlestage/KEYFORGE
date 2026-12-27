import SwiftUI

/// Une entrée dans une liste.
struct ItemRow: View {
    let item: ItemSummary
    var isWeak = false
    /// Le coffre de l'entrée, à dire quand la liste en mêle plusieurs.
    var home: String?
    @Environment(\.dynamicTypeSize) private var typeSize

    /// Une ligne par texte, davantage aux tailles d'accessibilité, où tout serait coupé.
    private var lines: Int { typeSize.isAccessibilitySize ? 3 : 1 }

    var body: some View {
        HStack(spacing: 14) {
            ItemBadge(kind: item.kind, title: item.title, side: 42)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    AddressText(item.title.isEmpty ? "Sans titre" : item.title)
                        .font(.body.weight(.semibold))
                        .foregroundStyle(Color.textPrimary)
                        .lineLimit(lines)
                    if item.favorite {
                        Image(systemName: "star.fill")
                            .font(.caption2)
                            .foregroundStyle(Color.gold)
                            .accessibilityLabel("Favori")
                    }
                }
                if !details.isEmpty {
                    AddressText(details, isValue: home == nil && !item.subtitle.isEmpty)
                        .font(.subheadline)
                        .foregroundStyle(Color.textSecondary)
                        .lineLimit(lines)
                }
                if let note {
                    // Pas un `Label` : dans une liste, l'icône y réserve une large colonne.
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Image(systemName: note.symbol).accessibilityHidden(true)
                        Text(note.text)
                    }
                    .font(.caption)
                    .foregroundStyle(note.color)
                    // Un avertissement coupé ne dirait plus rien.
                    .lineLimit(typeSize.isAccessibilitySize ? 3 : 2)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }

    private var details: String {
        let what = [item.subtitle, item.site ?? "", item.kind == .login ? "" : item.kind.label].first { !$0.isEmpty }
        return [what, home].compactMap { $0 }.joined(separator: " · ")
    }

    /// Une seule chose à remarquer, la plus pressante.
    private var note: (text: String, symbol: String, color: Color)? {
        if let trashedAt = item.trashedAt {
            let left = max(0, 30 - Int(Date().timeIntervalSince(trashedAt) / 86_400))
            return ("S'efface dans \(counted(left, "jour", "jours"))", "clock", .textSecondary)
        }
        if let expiresAt = item.expiresAt {
            if expiresAt < Date() { return ("Échéance passée", "exclamationmark.circle.fill", .danger) }
            if expiresAt.timeIntervalSinceNow < 30 * 86_400 {
                return ("Échéance le \(expiresAt.formatted(date: .abbreviated, time: .omitted))", "calendar.badge.exclamationmark", .warning)
            }
        }
        if isWeak { return ("Mot de passe facile à deviner", "exclamationmark.triangle.fill", .warning) }
        return nil
    }
}

/// La pastille d'une entrée : l'initiale d'un identifiant, le symbole des autres types.
struct ItemBadge: View {
    let kind: ItemKind
    let title: String
    let side: CGFloat

    var body: some View {
        Group {
            if kind == .login, let initial = title.first {
                Text(String(initial).uppercased())
            } else {
                Image(systemName: kind.symbol)
            }
        }
        .font((side > 60 ? Font.largeTitle : Font.headline).weight(.heavy))
        .lineLimit(1)
        // La pastille ne grandit pas avec le texte : son contenu non plus.
        .dynamicTypeSize(...DynamicTypeSize.xLarge)
        .foregroundStyle(Color.onAccent)
        .frame(width: side, height: side)
        .background(RoundedRectangle(cornerRadius: side * 0.28, style: .continuous).fill(Theme.ember))
        .accessibilityHidden(true)
    }
}

// MARK: - Apparence d'un coffre

/// Les couleurs qu'un coffre peut prendre. La base garde leur nom ; `Theme` en donne la teinte, claire ou
/// sombre.
enum VaultColor: String, CaseIterable, Identifiable {
    case ember, gold, pink, violet, green, teal

    var id: Self { self }

    var label: String {
        switch self {
        case .ember: "Braise"
        case .gold: "Or"
        case .pink: "Rose"
        case .violet: "Violet"
        case .green: "Vert"
        case .teal: "Turquoise"
        }
    }

    var color: Color {
        switch self {
        case .ember: .ember
        case .gold: .gold
        case .pink: .forgePink
        case .violet: .violet
        case .green: .success
        case .teal: .statusReady
        }
    }
}

extension VaultDetails {
    static let defaultSymbol = "lock.shield.fill"

    /// Les symboles à proposer, et leur nom pour VoiceOver.
    static let symbols: [(name: String, label: String)] = [
        (defaultSymbol, "Bouclier"), ("person.fill", "Personne"), ("person.2.fill", "Deux personnes"),
        ("house.fill", "Maison"), ("briefcase.fill", "Mallette"), ("building.2.fill", "Immeubles"),
        ("graduationcap.fill", "Études"), ("heart.fill", "Cœur"), ("creditcard.fill", "Carte"),
        ("cart.fill", "Achats"), ("airplane", "Avion"), ("car.fill", "Voiture"),
        ("gamecontroller.fill", "Jeux"), ("terminal.fill", "Terminal"), ("server.rack", "Serveur"),
        ("globe", "Globe"), ("book.fill", "Livre"), ("star.fill", "Étoile"),
    ]

    /// Son symbole. Une icône inconnue, d'une version plus récente, laisse place à celle par défaut.
    var symbol: String {
        Self.symbols.contains { $0.name == icon } ? icon : Self.defaultSymbol
    }

    var tint: Color { (VaultColor(rawValue: color) ?? .ember).color }
}

/// La pastille d'un coffre.
struct VaultBadge: View {
    let details: VaultDetails
    var side: CGFloat = 42

    var body: some View {
        Image(systemName: details.symbol)
            .font(side > 60 ? Font.title : Font.headline)
            .dynamicTypeSize(...DynamicTypeSize.xLarge)
            .foregroundStyle(details.tint)
            .frame(width: side, height: side)
            .background(RoundedRectangle(cornerRadius: side * 0.28, style: .continuous).fill(Color.surfaceHigh))
            .overlay(RoundedRectangle(cornerRadius: side * 0.28, style: .continuous).strokeBorder(details.tint, lineWidth: 1.5))
            .accessibilityHidden(true)
    }
}
