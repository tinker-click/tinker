import XCTest

/// What a running app reaches through `window.tinker` on iOS: storage, the model,
/// the web (asking the user), stored files (Quick Look), web pages (the stage's browser), popups, and
/// a clear answer for what iOS does not have.
///
/// Needs an app titled "Bridge check" whose buttons call each of these and write
/// the result on the page (see the commit that added this test), a model, and the
/// stand-in model's server at http://127.0.0.1:8799 to fetch from.
final class BridgeTests: TinkerTestCase {
    func testAppCallsReachTheDevice() throws {
        signInIfNeeded()
        revealLibrary()
        let row = libraryRow("Bridge check")
        try XCTSkipUnless(row.waitForExistence(timeout: 10), "no Bridge check app")
        row.tap()
        XCTAssertTrue(page("Storage").waitForExistence(timeout: 20))

        page("Storage").tap()
        XCTAssertTrue(result("storage ok").waitForExistence(timeout: 15))

        page("Ask").tap()
        XCTAssertTrue(result("ask ok").waitForExistence(timeout: 30))

        // A web request asks first: allowed once, then refused.
        page("Fetch").tap()
        approve("Make a web request", with: "Allow once")
        XCTAssertTrue(result("fetch 200 ok").waitForExistence(timeout: 20))
        page("Fetch denied").tap()
        approve("Make a web request", with: "Deny")
        XCTAssertTrue(result("fetch denied").waitForExistence(timeout: 10))

        page("Save file").tap()
        XCTAssertTrue(result("files ok").waitForExistence(timeout: 20))

        // Opening a stored file asks, then shows it in Quick Look.
        page("Open file").tap()
        approve("Open a stored file", with: "Allow once")
        XCTAssertTrue(app.staticTexts["bridge-check.txt"].firstMatch.waitForExistence(timeout: 15)
                      || app.otherElements["QLPreviewControllerView"].waitForExistence(timeout: 5), "no Quick Look")
        shot("23 a stored file in Quick Look")
        dismissPresented()
        XCTAssertTrue(result("opened").waitForExistence(timeout: 10))

        // A web page asks, then opens on the stage, over the app, with an address bar.
        page("Browse").tap()
        approve("Open a web page", with: "Allow once")
        let address = app.textFields["browser-address"].firstMatch
        XCTAssertTrue(address.waitForExistence(timeout: 15), "no browser on the stage")
        XCTAssertTrue((address.value as? String ?? "").contains("127.0.0.1:8799/v1/models"), "the address bar shows \(address.value ?? "")")
        XCTAssertTrue(app.webViews.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "mock-builder")).firstMatch
            .waitForExistence(timeout: 15), "the page did not load")
        shot("24 a web page on the stage")
        app.buttons["Close the page"].firstMatch.tap()
        XCTAssertTrue(gone(address), "the page did not close")
        XCTAssertTrue(result("browsed").waitForExistence(timeout: 10))

        // A blank window the app fills itself: a popup, found again by its name.
        page("Popup").tap()
        XCTAssertTrue(app.navigationBars["Display"].waitForExistence(timeout: 10), "no popup")
        XCTAssertTrue(app.webViews.staticTexts["Second screen"].firstMatch.waitForExistence(timeout: 5))
        shot("24b a popup")
        app.navigationBars["Display"].buttons["Close"].tap()
        XCTAssertTrue(result("popup ok").waitForExistence(timeout: 10))

        page("Run").tap()
        XCTAssertTrue(result("not available on iPhone and iPad").waitForExistence(timeout: 10))
        shot("25 every call answered")
    }

    /// The model's own tools on iOS ask first too: its web request waits for
    /// the user, and its answer comes once allowed. (The stand-in model calls
    /// `http_request` when asked to "fetch the models".)
    func testModelToolsAskFirst() throws {
        signInIfNeeded()
        let tab = app.tabBars.buttons["New"]
        if tab.exists { tab.tap() } else {
            let new = app.buttons["New app"].firstMatch
            if new.exists && new.isHittable { new.tap() } else { app.staticTexts["New app"].firstMatch.tap() }
        }
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        composer.tap()
        composer.typeText("fetch the models")
        app.buttons["Send"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["The assistant wants to"].firstMatch.waitForExistence(timeout: 30), "no prompt from the assistant")
        approve("Make a web request", with: "Allow once")
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", "Here it is")).firstMatch
            .waitForExistence(timeout: 30))
        shot("26 the model's request answered")
    }

    // MARK: helpers

    private func page(_ button: String) -> XCUIElement {
        app.webViews.buttons[button].firstMatch
    }

    private func result(_ text: String) -> XCUIElement {
        app.webViews.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
    }

    /// Answer the approval prompt titled `title`.
    private func approve(_ title: String, with answer: String) {
        XCTAssertTrue(app.staticTexts[title].firstMatch.waitForExistence(timeout: 10), "no prompt: \(title)")
        shot("approval: \(title)")
        app.buttons[answer].firstMatch.tap()
    }

    /// Close Quick Look (its Done button, or a swipe down).
    private func dismissPresented() {
        let done = app.buttons["Done"].firstMatch
        if done.waitForExistence(timeout: 3) { done.tap() } else { app.swipeDown(velocity: .fast) }
        sleep(1)
    }
}
