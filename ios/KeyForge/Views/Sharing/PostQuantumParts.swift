import SwiftUI

// L'image du chiffrement post-quantique de KeyForge, par le protocole Brocolis v4 🥦 : X25519 + ML-KEM-768.
// Un secret reste protégé tant que l'un des deux tient, même face à un ordinateur quantique.

/// « Post-quantique · X25519 + ML-KEM-768 », avec une bordure en dégradé qui tourne.
struct PQBadge: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var angle = 0.0

    var body: some View {
        Label("Post-quantique · X25519 +\u{A0}ML\u{2011}KEM\u{2011}768", systemImage: "atom")
            .font(.caption.weight(.bold))
            .foregroundStyle(Color.textPrimary)
            .padding(.horizontal, 12)
            .padding(.vertical, 7)
            .background(Capsule().fill(Color.surfaceHigh))
            .overlay(
                Capsule().strokeBorder(
                    AngularGradient(colors: [.ember, .forgePink, .violet, .gold, .ember], center: .center, angle: .degrees(angle)),
                    lineWidth: 1.5
                )
            )
            .onAppear {
                guard !reduceMotion else { return }
                withAnimation(.linear(duration: 4).repeatForever(autoreverses: false)) { angle = 360 }
            }
            .accessibilityLabel("Chiffrement post-quantique, X25519 et ML-KEM-768")
    }
}
