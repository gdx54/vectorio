import Foundation
import XCTest

final class LocalizationTests: XCTestCase {
    private let resources = Bundle(for: LocalizationTests.self)

    func testSpanishAndEnglishUseTheShippedCatalog() {
        let spanish = AppLocalization.Selection(language: "es", resources: resources)
        let english = AppLocalization.Selection(language: "en", resources: resources)
        XCTAssertEqual(spanish.text("Añadir al lienzo"), "Añadir al lienzo")
        XCTAssertEqual(english.text("Añadir al lienzo"), "Add to Canvas")
        XCTAssertEqual(spanish.text("Escala personalizada"), "Escala personalizada")
        XCTAssertEqual(english.text("Guardar plan con esperas (JSON)…"), "Save Plan with Waits (JSON)…")
    }

    func testExplicitLanguageFormatsAndParsesItsDecimalSeparator() throws {
        for (code, text) in [("es", "1,25"), ("en", "1.25")] {
            let selection = AppLocalization.Selection(language: code, resources: resources)
            let format = FloatingPointFormatStyle<Double>.number.locale(selection.locale)
            XCTAssertEqual(1.25.formatted(format), text)
            XCTAssertEqual(try Double(text, format: format), 1.25)
        }
    }

    func testSystemNumberFormatFollowsTheMacRegion() {
        let selection = AppLocalization.Selection(language: nil, resources: resources)
        XCTAssertEqual(selection.locale, .autoupdatingCurrent)
    }
}
