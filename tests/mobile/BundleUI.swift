import XCTest

final class BundleUI: XCTestCase {
    @MainActor
    func testNotebook() throws {
        let app = XCUIApplication(bundleIdentifier: "com.example.notebook")
        app.launch()
        let editor = app.webViews.textFields.firstMatch
        XCTAssertTrue(editor.waitForExistence(timeout: 25), app.debugDescription)
        editor.tap()
        editor.typeText("Red kite")
        let add = app.buttons["Add note"]
        XCTAssertTrue(add.isEnabled)
        add.tap()
        XCTAssertTrue(app.staticTexts["Red kite"].waitForExistence(timeout: 5), app.debugDescription)
        XCUIDevice.shared.press(.home)
        app.activate()
        XCTAssertTrue(app.staticTexts["Red kite"].waitForExistence(timeout: 5))
    }
}
