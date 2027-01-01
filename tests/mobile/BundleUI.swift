import XCTest

@MainActor
final class BundleUI: XCTestCase {
    private func wait(_ e: XCUIElement, _ seconds: TimeInterval = 10, line: UInt = #line) -> XCUIElement {
        XCTAssertTrue(e.waitForExistence(timeout: seconds), "there is no \(e)", line: line)
        return e
    }

    /// Signs of the keyboard without a name are not those of the program.
    private func audit(_ app: XCUIApplication) throws {
        let keys = app.keyboards.firstMatch
        let above = keys.exists ? keys.frame.minY - 60 : .infinity
        try app.performAccessibilityAudit { issue in (issue.element?.frame.minY ?? 0) >= above }
    }

    /// The app of `saanru new --ui`, installed as a user has it.
    func testNotebook() throws {
        let app = XCUIApplication(bundleIdentifier: "com.example.notebook")
        app.launch()
        let editor = wait(app.textFields["New note"], 25)
        editor.tap()
        editor.typeText("Red kite")
        let add = app.buttons["Add note"]
        XCTAssertTrue(add.isEnabled)
        add.tap()
        _ = wait(app.staticTexts["Red kite"])
        XCUIDevice.shared.press(.home)
        app.activate()
        _ = wait(app.staticTexts["Red kite"])
        try audit(app)
    }

    /// `touch/main.snru`, which `simulator.py` has started and whose output it reads.
    func testTouch() throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "org.saanrulang.tests.touch")
        app.activate()
        let tap = wait(app.buttons["Tap me"], 25)
        tap.tap()
        tap.tap()
        _ = wait(app.staticTexts["2 taps"])

        // The keyboard of the system, with what it corrects, and its key that ends a line.
        let name = app.textFields["Name"]
        name.tap()
        name.typeText("Ada")
        XCTAssertEqual(name.value as? String, "Ada")
        name.typeText(XCUIKeyboardKey.delete.rawValue + "é👋🏽")
        XCTAssertEqual(name.value as? String, "Adé👋🏽")
        name.typeText("\n")
        let notes = app.textViews["Notes"]
        notes.tap()
        notes.typeText("one\ntwo\nthree")
        XCTAssertEqual(notes.value as? String, "one\ntwo\nthree")
        // Twice on a word selects it, and the menu of the system has what can be done with it.
        notes.coordinate(withNormalizedOffset: CGVector(dx: 0.06, dy: 0.2)).doubleTap()
        wait(app.menuItems["Cut"].firstMatch).tap()
        XCTAssertEqual(notes.value as? String, "\ntwo\nthree")

        // A finger that rests on a word of any text selects it, and what is copied there can be pasted.
        app.staticTexts["2 taps"].press(forDuration: 1)
        wait(app.menuItems["Select All"].firstMatch).tap()
        wait(app.menuItems["Copy"].firstMatch).tap()
        name.tap()
        name.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.5)).tap()
        wait(app.menuItems["Paste"].firstMatch).tap()
        XCTAssertEqual(name.value as? String, "Adé👋🏽2 taps")

        // A dropdown, a question and a menu are those of the system.
        app.descendants(matching: .any)["Size"].firstMatch.tap()
        wait(app.buttons["Large"]).tap()
        app.buttons["Ask"].tap()
        wait(app.alerts.buttons["Keep"]).tap()
        app.buttons["Ask"].tap()
        wait(app.alerts.buttons["Delete"]).tap()
        wait(app.staticTexts["Hold me"]).press(forDuration: 1)
        wait(app.buttons["Delete card"]).tap()

        // A list goes on by itself after a swipe. Once it rests, the row under the finger is the one that hears of it.
        let rows = app.descendants(matching: .any)["Rows"].firstMatch
        rows.swipeUp(velocity: .fast)
        rows.swipeUp(velocity: .fast)
        var row = "", top = CGFloat.nan
        for _ in 0..<40 {
            usleep(250_000)
            let all = rows.buttons, middle = all.element(boundBy: all.count / 2)
            guard let now = try? middle.snapshot() else { continue }
            if now.label == row && now.frame.minY == top { break }
            (row, top) = (now.label, now.frame.minY)
        }
        XCTAssertGreaterThan(Int(row.dropFirst(4)) ?? 0, 20, row)
        app.buttons[row].tap()
        _ = wait(app.staticTexts["\(row) pressed"])

        // Another window comes up as a sheet, and goes when it is pulled down.
        app.buttons["More"].tap()
        wait(app.buttons["Again"]).tap()
        let sheet = wait(app.staticTexts["In a sheet"])
        sheet.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).press(forDuration: 0.1, thenDragTo: sheet.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 30)))
        XCTAssertTrue(app.buttons["Again"].waitForNonExistence(timeout: 10))

        // Turned, in the dark, and after another program.
        XCTAssertFalse(app.staticTexts["Sideways"].exists)
        XCUIDevice.shared.orientation = .landscapeLeft
        _ = wait(app.staticTexts["Sideways"])
        XCUIDevice.shared.orientation = .portrait
        XCTAssertTrue(app.staticTexts["Sideways"].waitForNonExistence(timeout: 10))
        XCUIDevice.shared.appearance = .dark
        _ = wait(app.staticTexts["Dark"])
        XCUIDevice.shared.appearance = .light
        XCTAssertTrue(app.staticTexts["Dark"].waitForNonExistence(timeout: 10))
        XCUIDevice.shared.press(.home)
        app.activate()
        _ = wait(app.staticTexts["2 taps"])
        try audit(app)
    }

    /// `touch/hard.snru`, in the same way.
    func testHard() throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "org.saanrulang.tests.touch")
        app.activate()
        // Who misses a button that is off does not mean the one beside it.
        let off = wait(app.buttons["Off"], 25), on = app.buttons["On"]
        off.coordinate(withNormalizedOffset: CGVector(dx: 1, dy: 0.5)).withOffset(CGVector(dx: -2, dy: 0)).tap()
        on.tap()
        _ = wait(app.staticTexts["1 on, 0 slow"])
        // Fingers count that come while the program is busy.
        app.buttons["Slow"].tap(withNumberOfTaps: 3, numberOfTouches: 1)
        _ = wait(app.staticTexts["1 on, 3 slow"])
        // Two taps choose a word of any text, and the next one is for what is under it.
        app.staticTexts["Words to choose from"].coordinate(withNormalizedOffset: CGVector(dx: 0.1, dy: 0.5)).doubleTap()
        wait(app.menuItems["Copy"].firstMatch).tap()
        on.tap()

        // Two questions come one after the other, and one that is asked when a sheet goes comes after that.
        app.buttons["Twice"].tap()
        wait(app.alerts["First?"].buttons["Yes"]).tap()
        wait(app.alerts["Second?"].buttons["No"]).tap()
        app.buttons["Sheet"].tap()
        wait(app.buttons["Leave"]).tap()
        wait(app.alerts["Left?"].buttons["Yes"]).tap()

        // A finger in a dialog does not move the page behind it.
        let place = on.frame
        app.buttons["Dialog"].tap()
        let words = wait(app.staticTexts["In a dialog"])
        let middle = words.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        middle.press(forDuration: 0.05, thenDragTo: middle.withOffset(CGVector(dx: 0, dy: -200)))
        app.buttons["Fine"].tap()
        _ = wait(on)
        XCTAssertEqual(on.frame, place)

        // Who goes on to the next field goes on typing at once.
        app.textFields["Name"].tap()
        app.textFields["Name"].typeText("kite\tred")
        app.buttons["Send"].tap()

        // A word that is still being put together is there for the button that is tapped then.
        wait(app.buttons["Next keyboard"]).tap()
        for sign in ["k", "a", "t", "a"] { wait(app.keys[sign]).tap() }
        app.buttons["Send"].tap()
    }
}
