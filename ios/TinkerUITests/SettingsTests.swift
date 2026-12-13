import XCTest

/// Settings: the theme apps get, the welcome tour's samples, the statistics
/// report, and the system prompt library.
///
/// Needs an app titled "Theme check" that shows the `--tk-accent` it got ("accent
/// #…"), and a stand-in model that answers "custom prompt in use" when the system
/// prompt contains "TEST-MARKER".
final class SettingsTests: TinkerTestCase {
    func testThemeReachesApps() throws {
        signInIfNeeded()
        chooseTheme("Bloom")
        openApp("Theme check")
        XCTAssertTrue(pageText("accent #d53d12").waitForExistence(timeout: 15), "the app did not get Bloom's accent")
        shot("27 Bloom")
        chooseTheme("Minimal")
        openApp("Theme check")
        XCTAssertTrue(pageText("accent #0071e3").waitForExistence(timeout: 15), "the app did not get Minimal's accent")
    }

    func testWelcomeTourOpensASample() throws {
        signInIfNeeded()
        openSettings()
        row(app.buttons["Welcome tour"]).tap()
        let chip = app.buttons["sample-fireworks"].firstMatch
        XCTAssertTrue(chip.waitForExistence(timeout: 10), "no samples on the empty stage")
        shot("28 welcome tour")
        chip.tap()
        XCTAssertTrue(app.webViews.firstMatch.waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "made earlier")).firstMatch
            .waitForExistence(timeout: 15))
        shot("29 a sample")
    }

    /// The first start: the intro animation (a web view), which can be skipped to its choice, and the choice
    /// "Skip for now" closes it.
    func testIntroSkipsToItsChoice() throws {
        signInIfNeeded()
        let skip = app.webViews.buttons["Skip intro"].firstMatch
        XCTAssertTrue(skip.waitForExistence(timeout: 20), "the intro did not play on the first start")
        skip.tap()
        let later = app.webViews.buttons["Skip for now"].firstMatch
        let ended = later.waitForExistence(timeout: 10)
        XCTAssertTrue(ended, "the intro did not end on its choice")
        XCTAssertTrue(app.webViews.buttons["Show me around"].firstMatch.exists)
        shot("28a intro choice")
        later.tap()
        XCTAssertTrue(later.waitForNonExistence(timeout: 10), "the intro stayed on screen")
    }

    /// Settings > Pictures (the desktop's Settings > Assistant): the largest web picture for the
    /// model, 10 to 150 KB in steps of 5, and leaving app pictures out of the context; both kept.
    func testPictureSettings() throws {
        signInIfNeeded()
        openSettings()
        let size = near(app.steppers["web-image-kb"].firstMatch)
        XCTAssertTrue(size.exists, "no web picture size")
        // 75 KB on a new install; an earlier run may have left another size.
        let first = Int(size.value as? String ?? "") ?? 0
        XCTAssertTrue((10...145).contains(first), "the size is not from 10 to 150 KB: \(first)")
        app.buttons["web-image-kb-Increment"].firstMatch.tap()
        XCTAssertEqual(size.value as? String, "\(first + 5)", "the size did not go up by 5 KB")
        let stub = near(app.switches["stub-app-images"].firstMatch)
        let was = stub.value as? String
        flip(stub)
        XCTAssertNotEqual(stub.value as? String, was, "the switch did not flip")
        shot("30a pictures")
        closeSettings()
        openSettings()
        let kept = near(app.steppers["web-image-kb"].firstMatch)
        XCTAssertEqual(kept.value as? String, "\(first + 5)", "the size was not kept")
        let again = near(app.switches["stub-app-images"].firstMatch)
        XCTAssertNotEqual(again.value as? String, was, "leaving app pictures out was not kept")
        // Back to how it was: off, 75 KB.
        if again.value as? String == "1" { flip(again) }
        let back = near(app.steppers["web-image-kb"].firstMatch)
        for _ in 0..<30 where Int(back.value as? String ?? "") ?? 75 > 75 { app.buttons["web-image-kb-Decrement"].firstMatch.tap() }
        for _ in 0..<30 where Int(back.value as? String ?? "") ?? 75 < 75 { app.buttons["web-image-kb-Increment"].firstMatch.tap() }
        XCTAssertEqual(back.value as? String, "75")
        closeSettings()
    }

    /// A row in the middle of the form, scrolled to from the top a third of a screen at a time
    /// (`row`'s swipes can carry it past; every check is an accessibility snapshot, and too many
    /// make iOS throttle the app's log, which crashes XCTest's own hook).
    @discardableResult
    private func near(_ el: XCUIElement) -> XCUIElement {
        let form = app.collectionViews.firstMatch
        let top = form.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.15))
        let lower = form.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        let bottom = form.frame.maxY - 80
        for _ in 0..<12 {
            if el.exists, el.frame.maxY < bottom, el.frame.minY > form.frame.minY + 40 { return el }
            lower.press(forDuration: 0.05, thenDragTo: top)
        }
        return el
    }

    /// A switch in a form row: its own control (a tap on the row's label does not flip it).
    private func flip(_ s: XCUIElement) {
        let control = s.switches.firstMatch
        (control.exists ? control : s).coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.5)).tap()
    }

    func testUsageStatistics() throws {
        signInIfNeeded()
        openSettings()
        row(app.buttons["Usage statistics"]).tap()
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "Here it is")).firstMatch
            .waitForExistence(timeout: 30), "no statistics report")
        shot("30 statistics")
    }

    func testOwnSystemPrompt() throws {
        signInIfNeeded()
        openPrompts()
        XCTAssertTrue(prompt("Compact").waitForExistence(timeout: 10))
        XCTAssertTrue(prompt("Original").exists)
        // Prompts an earlier run left behind.
        let leftover = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "prompt-Test prompt")).firstMatch
        for _ in 0..<5 where leftover.exists { delete(leftover) }
        shot("31 system prompts")
        let name = "Test prompt \(Int.random(in: 100...999))"

        // A new prompt, made the one in use.
        app.buttons["New prompt"].firstMatch.tap()
        let field = app.alerts.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText(name)
        app.alerts.buttons["Create"].tap()
        // It starts with the usual parts (blocks); add a part of its own to say the marker.
        XCTAssertTrue(app.buttons["part-intro"].waitForExistence(timeout: 10), "the new prompt did not open")
        shot("31b the parts of a prompt")
        let newPart = row(app.buttons["new-part"].firstMatch)
        newPart.tap()
        let editor = app.textViews["system-prompt"].firstMatch
        XCTAssertTrue(editor.waitForExistence(timeout: 10), "the new part did not open")
        editor.tap()
        editor.typeText(" TEST-MARKER ")
        XCTAssertTrue((editor.value as? String ?? "").contains("TEST-MARKER"), "typed text missing: \(String(describing: editor.value))")
        app.navigationBars.buttons[name].firstMatch.tap()
        XCTAssertTrue(app.buttons["part-own"].waitForExistence(timeout: 5), "the new part is not in the list")
        // The prompt as sent has it.
        row(app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "The prompt as sent")).firstMatch).tap()
        XCTAssertTrue(app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@ OR value CONTAINS %@", "TEST-MARKER", "TEST-MARKER")).firstMatch.waitForExistence(timeout: 5), "the part's text was not kept")
        app.navigationBars.buttons[name].firstMatch.tap()
        let use = app.navigationBars.buttons["Use this prompt"].firstMatch
        use.tap()
        XCTAssertTrue(gone(use), "the prompt was not put in use")
        shot("32 a prompt of your own")
        app.navigationBars.buttons["System prompts"].firstMatch.tap()
        app.navigationBars.buttons["Settings"].firstMatch.tap()
        closeSettings()

        openNewApp()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        send("hello", in: composer)
        XCTAssertTrue(text(containing: "custom prompt in use").waitForExistence(timeout: 30),
                      "the model did not get the system prompt")

        // Deleting it puts Compact back in use.
        openPrompts()
        let mine = prompt(name)
        XCTAssertTrue(mine.waitForExistence(timeout: 10))
        delete(mine)
        XCTAssertTrue(gone(mine), "the prompt was not deleted")
        XCTAssertEqual(prompt("Compact").value as? String, "In use")
        app.navigationBars.buttons["Settings"].firstMatch.tap()
        closeSettings()
    }

    func testPromptPartsAndMode() throws {
        signInIfNeeded()
        openPrompts()
        // The automatic prompt is off until it is turned on.
        let auto = app.switches["auto-prompt"].firstMatch
        XCTAssertTrue(auto.waitForExistence(timeout: 10), "no automatic prompt switch")
        XCTAssertEqual(auto.value as? String, "0")
        // A built-in prompt is made of its blocks.
        prompt("Compact").tap()
        XCTAssertTrue(app.buttons["part-intro"].waitForExistence(timeout: 10), "no parts")
        XCTAssertTrue(app.buttons["part-how-to-respond"].exists)
        XCTAssertFalse(app.buttons["part-how-to-respond-original"].exists, "an Original block is in Compact")
        // The blocks it lacks, among them the Original variants, can be added.
        row(app.buttons["add-block"].firstMatch).tap()
        XCTAssertTrue(app.buttons["block-how-to-respond-original"].waitForExistence(timeout: 10), "no Original variants to add")
        shot("34 blocks to add")
    }

    // MARK: helpers

    private func openSettings() {
        revealAccount()
        let account = app.buttons["Account"].firstMatch
        XCTAssertTrue(account.waitForExistence(timeout: 10))
        account.tap()
        app.buttons["Model and settings"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 10))
    }

    /// A row of the Settings form, scrolled into view (on a phone the form is
    /// longer than the screen, and rows below it are not there until scrolled to).
    private func row(_ el: XCUIElement) -> XCUIElement {
        let form = app.collectionViews.firstMatch
        for _ in 0..<6 where !(el.exists && el.isHittable) {
            form.swipeUp(velocity: .slow)
        }
        return el
    }

    private func closeSettings() {
        app.navigationBars["Settings"].buttons["Done"].firstMatch.tap()
        sleep(1)
    }

    private func chooseTheme(_ name: String) {
        openSettings()
        row(app.staticTexts["Theme"]).tap()
        // The list is long: scroll until the theme is on screen.
        let button = app.buttons[name].firstMatch
        for _ in 0..<6 where !button.isHittable { app.swipeUp() }
        button.tap()
        app.navigationBars.buttons["Settings"].firstMatch.tap()
        closeSettings()
    }

    private func prompt(_ name: String) -> XCUIElement { app.buttons["prompt-\(name)"].firstMatch }

    /// Delete a prompt of the list, from its context menu.
    private func delete(_ row: XCUIElement) {
        row.press(forDuration: 1.2)
        let delete = app.buttons["Delete"].firstMatch
        XCTAssertTrue(delete.waitForExistence(timeout: 5), "no Delete in the menu")
        delete.tap()
        sleep(1)
    }

    private func openPrompts() {
        openSettings()
        row(app.staticTexts["System prompt"]).tap()
        XCTAssertTrue(app.navigationBars["System prompts"].waitForExistence(timeout: 10))
    }

}
