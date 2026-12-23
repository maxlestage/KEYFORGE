import XCTest
@testable import KeyForge

/// Le fichier des licences que l'app embarque.
final class LicencesTests: XCTestCase {
    func testBundledLicences() throws {
        let licences = try Licences.bundled()
        XCTAssertGreaterThan(licences.components.count, 50)
        XCTAssertEqual(Set(licences.components.map(\.id)).count, licences.components.count)
        for component in licences.components {
            XCTAssertTrue(licences.texts.indices.contains(component.text), component.id)
            XCTAssertNotNil(URL(string: component.url), component.id)
        }
        let uniffi = try XCTUnwrap(licences.components.first { $0.name == "uniffi" })
        XCTAssertEqual(uniffi.licence, "MPL-2.0")
        XCTAssertTrue(licences.texts[uniffi.text].hasPrefix("Mozilla Public License"))
    }
}
