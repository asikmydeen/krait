import XCTest

/// By itself XCTest waits for the thread of UIKit. A program of Saanru computes on another one, and on a busy Mac that shows
/// only later what a finger or a key has done. So nothing here is looked at just once.
@MainActor
final class BundleUI: XCTestCase {
    private let patience: TimeInterval = 60

    private func wait(_ e: XCUIElement, line: UInt = #line) -> XCUIElement {
        XCTAssertTrue(e.waitForExistence(timeout: patience), "there is no \(e)", line: line)
        return e
    }

    private func gone(_ e: XCUIElement, line: UInt = #line) {
        XCTAssertTrue(e.waitForNonExistence(timeout: patience), "there still is \(e)", line: line)
    }

    private func wait(_ e: XCUIElement, has what: String, _ value: NSObject, line: UInt = #line) {
        let it = XCTNSPredicateExpectation(predicate: NSPredicate(format: "%K == %@", what, value), object: e)
        XCTAssertEqual(XCTWaiter.wait(for: [it], timeout: patience), .completed, "\(what) is \(e.value(forKey: what) ?? "nothing")", line: line)
    }

    /// Taps a field, which then has the keyboard.
    private func focus(_ e: XCUIElement, line: UInt = #line) {
        e.tap()
        wait(e, has: "hasKeyboardFocus", true as NSNumber, line: line)
    }

    private func wait(_ e: XCUIElement, says text: String, line: UInt = #line) { wait(e, has: "value", text as NSString, line: line) }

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
        let editor = wait(app.textFields["New note"])
        focus(editor)
        editor.typeText("Red kite")
        let add = app.buttons["Add note"]
        wait(add, has: "isEnabled", true as NSNumber)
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
        let tap = wait(app.buttons["Tap me"])
        tap.tap()
        tap.tap()
        _ = wait(app.staticTexts["2 taps"])

        // The keyboard of the system, with what it corrects, and its key that ends a line.
        let name = app.textFields["Name"]
        focus(name)
        name.typeText("Ada")
        wait(name, says: "Ada")
        name.typeText(XCUIKeyboardKey.delete.rawValue + "é👋🏽")
        wait(name, says: "Adé👋🏽")
        name.typeText("\n")
        let notes = app.textViews["Notes"]
        focus(notes)
        notes.typeText("one\ntwo\nthree")
        wait(notes, says: "one\ntwo\nthree")
        _ = wait(app.staticTexts["13 bytes"])
        // Twice on a word selects it, and the menu of the system has what can be done with it.
        notes.coordinate(withNormalizedOffset: CGVector(dx: 0.06, dy: 0.2)).doubleTap()
        wait(app.menuItems["Cut"].firstMatch).tap()
        wait(notes, says: "\ntwo\nthree")

        // A finger that rests on a word of any text selects it, and what is copied there can be pasted.
        app.staticTexts["2 taps"].press(forDuration: 1)
        wait(app.menuItems["Select All"].firstMatch).tap()
        wait(app.menuItems["Copy"].firstMatch).tap()
        focus(name)
        name.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.5)).tap()
        wait(app.menuItems["Paste"].firstMatch).tap()
        wait(name, says: "Adé👋🏽2 taps")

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
        var row = "", top = CGFloat.nan, rests = 0
        for _ in 0..<160 where rests < 3 {
            usleep(250_000)
            let all = rows.buttons, middle = all.element(boundBy: all.count / 2)
            guard let now = try? middle.snapshot() else { continue }
            rests = now.label == row && now.frame.minY == top ? rests + 1 : 0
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
        gone(app.buttons["Again"])

        // Turned, in the dark, and after another program.
        XCTAssertFalse(app.staticTexts["Sideways"].exists)
        XCUIDevice.shared.orientation = .landscapeLeft
        _ = wait(app.staticTexts["Sideways"])
        XCUIDevice.shared.orientation = .portrait
        gone(app.staticTexts["Sideways"])
        XCUIDevice.shared.appearance = .dark
        _ = wait(app.staticTexts["Dark"])
        XCUIDevice.shared.appearance = .light
        gone(app.staticTexts["Dark"])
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
        let off = wait(app.buttons["Off"]), on = app.buttons["On"]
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
        focus(app.textFields["Name"])
        app.textFields["Name"].typeText("kite\tred")
        app.buttons["Send"].tap()

        // That was sent as it was then, also if the program is busy and hears of it while the next word is typed.
        // A word that is still being put together is there for the button that is tapped then.
        wait(app.buttons["Next keyboard"]).tap()
        for sign in ["k", "a", "t", "a"] { wait(app.keys[sign]).tap() }
        app.buttons["Send"].tap()
        _ = wait(app.staticTexts["2 sent"])
    }
}
