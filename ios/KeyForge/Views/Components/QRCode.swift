import CoreImage.CIFilterBuiltins
import SwiftUI

/// Un QR code (correction L : un paquet post-quantique fait 1 892 caractères). Dessiné hors du fil
/// principal, une fois.
struct QRCodeImage: View {
    let text: String
    /// Ce qu'il contient, pour VoiceOver.
    var label = "QR code du paquet de clés"
    @State private var image: UIImage?
    @State private var isTooLong = false

    var body: some View {
        Group {
            if let image {
                Image(uiImage: image)
                    .interpolation(.none)
                    .resizable()
                    .scaledToFit()
                    .accessibilityLabel(label)
            } else if isTooLong {
                Text("Trop long pour un QR code\u{A0}: partagez le texte.")
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
            } else {
                Rectangle().fill(Color.clear).accessibilityHidden(true)
            }
        }
        .aspectRatio(isTooLong ? nil : 1, contentMode: .fit)
        .task(id: text) {
            let text = text
            let drawn = await Task.detached { Self.render(text) }.value
            guard !Task.isCancelled else { return }
            (image, isTooLong) = (drawn, drawn == nil)
        }
    }

    nonisolated static func render(_ text: String) -> UIImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        filter.correctionLevel = "L"
        guard let output = filter.outputImage else { return nil }
        let scaled = output.transformed(by: CGAffineTransform(scaleX: 6, y: 6))
        guard let cgImage = CIContext().createCGImage(scaled, from: scaled.extent) else { return nil }
        return UIImage(cgImage: cgImage)
    }
}

/// Un QR code dans une fiche. Un appui l'agrandit : celui d'un paquet est dense, un autre appareil le lit
/// mieux en grand.
struct QRCodeCard: View {
    let text: String
    let title: String
    @State private var isEnlarged = false

    var body: some View {
        Button {
            isEnlarged = true
        } label: {
            QRCodeImage(text: text, label: "QR code\u{A0}: \(title)")
                .frame(maxWidth: 260)
                .padding(12)
                .background(Color.paper, in: RoundedRectangle(cornerRadius: 18))
        }
        .buttonStyle(PressableStyle())
        .accessibilityHint("Agrandit le QR code")
        .sheet(isPresented: $isEnlarged) {
            QRCodeSheet(text: text, title: title)
        }
    }
}

private struct QRCodeSheet: View {
    let text: String
    let title: String
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            QRCodeImage(text: text, label: "QR code\u{A0}: \(title)")
                .padding(12)
                .background(Color.paper, in: RoundedRectangle(cornerRadius: 18))
                .padding(16)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Color.ink)
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Fermer") { dismiss() }
                    }
                }
        }
        .presentationDragIndicator(.visible)
    }
}
