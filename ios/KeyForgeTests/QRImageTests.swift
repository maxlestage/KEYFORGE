import UIKit
import XCTest
@testable import KeyForge

/// Lire un QR code dans une image. Vision et Core Image n'existent que sur les appareils d'Apple.
final class QRImageTests: XCTestCase {
    func testReadsTheCodeOfAnImage() throws {
        let link = "otpauth://totp/Banque:ada?secret=JBSWY3DPEHPK3PXP&issuer=Banque"
        let code = try XCTUnwrap(QRCodeImage.render(link))
        // Au milieu d'une capture d'écran, et non seul.
        let size = CGSize(width: 1_000, height: 1_600)
        let page = UIGraphicsImageRenderer(size: size).image { context in
            UIColor.white.setFill()
            context.fill(CGRect(origin: .zero, size: size))
            code.draw(in: CGRect(x: 250, y: 500, width: 500, height: 500))
        }
        XCTAssertEqual(try QRImage.text(in: XCTUnwrap(page.pngData())), link)
    }

    func testSaysWhatIsWrong() throws {
        let blank = UIGraphicsImageRenderer(size: CGSize(width: 200, height: 200)).image { context in
            UIColor.white.setFill()
            context.fill(CGRect(x: 0, y: 0, width: 200, height: 200))
        }
        XCTAssertThrowsError(try QRImage.text(in: XCTUnwrap(blank.pngData()))) { XCTAssertEqual($0 as? QRImage.Problem, .noCode) }
        XCTAssertThrowsError(try QRImage.text(in: Data("pas une image".utf8))) {
            XCTAssertEqual($0 as? QRImage.Problem, .unreadable)
        }
    }
}
