import AVFoundation
import CoreImage
import PhotosUI
import SwiftUI
import Vision
import VisionKit

// Lire un QR code : avec l'appareil photo, ou dans une image déjà sur cet appareil.

/// L'appareil photo, à la recherche d'un QR code.
private struct QRScannerView: UIViewControllerRepresentable {
    let onCode: (String) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(onCode: onCode) }

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(
            recognizedDataTypes: [.barcode(symbologies: [.qr])],
            qualityLevel: .balanced,
            recognizesMultipleItems: false,
            isHighFrameRateTrackingEnabled: false,
            isHighlightingEnabled: true
        )
        scanner.delegate = context.coordinator
        return scanner
    }

    func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {
        if !scanner.isScanning { try? scanner.startScanning() }
    }

    static func dismantleUIViewController(_ scanner: DataScannerViewController, coordinator: Coordinator) {
        scanner.stopScanning()
    }

    final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        private let onCode: (String) -> Void
        private var done = false

        init(onCode: @escaping (String) -> Void) { self.onCode = onCode }

        func dataScanner(
            _ dataScanner: DataScannerViewController, didAdd addedItems: [RecognizedItem], allItems: [RecognizedItem]
        ) {
            for item in addedItems {
                guard !done, case .barcode(let barcode) = item, let text = barcode.payloadStringValue else { continue }
                done = true
                onCode(text)
            }
        }
    }
}

/// Ce que KeyForge peut faire de l'appareil photo.
enum CameraAccess: Hashable {
    case ready
    /// iOS pose la question.
    case asking
    case refused
    /// Bloqué par Temps d'écran ou par la gestion de l'appareil : l'utilisateur n'y peut rien ici.
    case restricted
    /// Cet appareil ne sait pas scanner.
    case unsupported

    @MainActor static var current: CameraAccess {
        guard DataScannerViewController.isSupported else { return .unsupported }
        return switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized: .ready
        case .notDetermined: .asking
        case .restricted: .restricted
        case .denied: .refused
        @unknown default: .refused
        }
    }
}

/// La feuille du scanner : le premier QR code lu est rendu, puis elle se ferme. Sans appareil photo, une
/// image ou un texte collé le remplace.
struct QRScannerSheet: View {
    var hint = "Visez le QR code affiché par le site."
    var unavailable = "Cet appareil ne peut pas scanner de QR code\u{A0}: collez la clé secrète affichée par le site."
    let onCode: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase
    @State private var access = CameraAccess.current
    @State private var isPickingPhoto = false
    @State private var isPickingFile = false
    @State private var photo: PhotosPickerItem?
    @State private var isReading = false
    @State private var problem: String?
    /// Un code est rendu : l'appareil photo et une image peuvent en lire un en même temps.
    @State private var isDone = false

    var body: some View {
        NavigationStack {
            Group {
                switch access {
                case .ready:
                    QRScannerView(onCode: take)
                        .ignoresSafeArea(edges: .bottom)
                        .overlay(alignment: .bottom) { caption }
                case .asking:
                    ProgressView()
                case .refused, .restricted, .unsupported:
                    NoCameraView(access: access, unsupported: unavailable, problem: problem, paste: paste) { imageMenu }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color.ink)
            .navigationTitle("Scanner le QR code")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Annuler") { dismiss() }
                }
            }
        }
        // Au retour des réglages aussi : l'autorisation a pu changer.
        .task(id: scenePhase) {
            guard scenePhase == .active else { return }
            access = .current
            guard access == .asking else { return }
            _ = await AVCaptureDevice.requestAccess(for: .video)
            access = .current
        }
        .photosPicker(isPresented: $isPickingPhoto, selection: $photo, matching: .images)
        .onChange(of: photo) { _, picked in
            guard let picked else { return }
            photo = nil
            read { try await picked.loadTransferable(type: Data.self) }
        }
        .fileImporter(isPresented: $isPickingFile, allowedContentTypes: [.image]) { result in
            read {
                let file = PickedFile(url: try result.get())
                return try await Task.detached { try file.data(limit: 64 << 20) }.value
            }
        }
    }

    private var caption: some View {
        VStack(spacing: 12) {
            // Au-dessus du bouton : ce qui apparaît ne le déplace pas.
            if let problem { ErrorLine(message: problem) }
            Text(hint)
                .font(.footnote)
                .foregroundStyle(Color.textPrimary)
                .multilineTextAlignment(.center)
            imageMenu
        }
        .padding(14)
        // Presque opaque : l'image de l'appareil photo peut être noire ou blanche.
        .background(Color.surface.opacity(0.92), in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .padding(20)
    }

    private var imageMenu: some View {
        Menu {
            Button { isPickingPhoto = true } label: { Label("Dans Photos", systemImage: "photo.on.rectangle") }
            Button { isPickingFile = true } label: { Label("Dans Fichiers", systemImage: "folder") }
        } label: {
            Label(isReading ? "Lecture de l'image…" : "Choisir une image", systemImage: "photo").wideLabel()
        }
        .buttonStyle(.bordered)
        .tint(.ember)
        .disabled(isReading)
        .accessibilityHint("Une capture d'écran ou une photo où se trouve le QR code")
    }

    private func paste() {
        do { take(try Picked.pasted()) } catch { problem = error.localizedDescription }
    }

    /// L'image n'est lue qu'en mémoire, hors du fil principal : celle d'un code porte sa clé secrète.
    private func read(_ load: @escaping @MainActor () async throws -> Data?) {
        (problem, isReading) = (nil, true)
        Task {
            defer { isReading = false }
            do {
                guard let data = try await load() else { throw QRImage.Problem.unreadable }
                take(try await Task.detached { try QRImage.text(in: data) }.value)
            } catch {
                Haptics.warning()
                problem = error.localizedDescription
            }
        }
    }

    private func take(_ text: String) {
        guard !isDone else { return }
        isDone = true
        Haptics.success()
        onCode(text)
        dismiss()
    }
}

/// Pas d'appareil photo : pourquoi, et comment lire le QR code autrement.
struct NoCameraView<ImageMenu: View>: View {
    let access: CameraAccess
    let unsupported: String
    var problem: String?
    let paste: () -> Void
    @ViewBuilder let imageMenu: ImageMenu
    @Environment(\.openURL) private var openURL

    var body: some View {
        ContentUnavailableView {
            Label(
                access == .unsupported ? "Scanner indisponible" : "Appareil photo bloqué",
                systemImage: access == .unsupported ? "qrcode.viewfinder" : "camera.fill"
            )
        } description: {
            Text(message).formNote()
        } actions: {
            VStack(spacing: 12) {
                if let problem { ErrorLine(message: problem) }
                if access == .refused, let settings = URL(string: UIApplication.openSettingsURLString) {
                    Button { openURL(settings) } label: {
                        Label("Ouvrir les réglages", systemImage: "gearshape.fill").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(EmberButtonStyle())
                }
                imageMenu
                Button(action: paste) { Label("Coller le texte", systemImage: "doc.on.clipboard").wideLabel() }
                    .buttonStyle(.bordered)
                    .tint(.ember)
            }
            .forgeColumn()
        }
        .scrollsWhenTooTall()
    }

    private var message: String {
        switch access {
        case .refused:
            "KeyForge n'a pas le droit de s'en servir. Autorisez-le dans les réglages, ou lisez le QR code dans une image."
        case .restricted:
            "Les restrictions de cet appareil l'interdisent à KeyForge. Lisez le QR code dans une image, ou collez son texte."
        case .unsupported, .ready, .asking:
            unsupported
        }
    }
}

// MARK: - Dans une image

/// Le QR code d'une image : une capture d'écran, une photo reçue.
enum QRImage {
    enum Problem: LocalizedError {
        case unreadable, noCode

        var errorDescription: String? {
            switch self {
            case .unreadable: "Cette image ne se lit pas."
            case .noCode: "Aucun QR code dans cette image. Choisissez-en une où il se voit en entier, et net."
            }
        }
    }

    /// Le texte du premier QR code trouvé. Long : hors du fil principal.
    static func text(in data: Data) throws -> String {
        guard let image = CIImage(data: data) else { throw Problem.unreadable }
        let request = VNDetectBarcodesRequest()
        request.symbologies = [.qr]
        try? VNImageRequestHandler(ciImage: image).perform([request])
        if let text = request.results?.compactMap(\.payloadStringValue).first { return text }
        // Vision ne tourne pas partout (le simulateur) : Core Image lit aussi un QR code, à sa façon.
        let detector = CIDetector(
            ofType: CIDetectorTypeQRCode, context: nil, options: [CIDetectorAccuracy: CIDetectorAccuracyHigh]
        )
        let found = detector?.features(in: image).compactMap { ($0 as? CIQRCodeFeature)?.messageString }.first
        guard let found else { throw Problem.noCode }
        return found
    }
}
