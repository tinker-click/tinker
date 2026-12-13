import XCTest

/// End to end on a simulator: sign in, open a saved app from a request, refine
/// it, build a new one whose error the model repairs, the model settings, and
/// reading and refining a saved app from the library.
///
/// Needs a `tenkts-server` with an account, and a model; a stand-in that
/// answers like an OpenAI-compatible API is enough. Set, for the test runner
/// (with `xcodebuild`, prefix each with `TEST_RUNNER_`):
///
///   TINKER_SERVER    the server address (default http://127.0.0.1:8787)
///   TINKER_EMAIL     the account
///   TINKER_PASSWORD  its password
///   TINKER_MODEL_URL an OpenAI-compatible endpoint ending in /v1 (default http://127.0.0.1:8799/v1)
///   TINKER_MODEL     the model id (default mock-builder)
///
/// The library should hold an app titled "Counter" (so "a counter" opens it).
final class StageTests: TinkerTestCase {
    func testBuildRefineAndRepair() throws {
        signInIfNeeded()
        shot("1 library")

        openNewApp()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        shot("2 new app")

        // A saved app matches: it opens without asking the model to build anything.
        // With more than one match (later runs), the app asks which one.
        send("a counter", in: composer)
        let opened = text(containing: "Opened from your library")
        let choices = app.navigationBars["Open a saved app?"]
        _ = opened.waitForExistence(timeout: 10) || choices.waitForExistence(timeout: 10)
        if choices.exists {
            shot("3a choices")
            app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "1, Counter,")).firstMatch.tap()
        }
        XCTAssertTrue(opened.waitForExistence(timeout: 20))
        let plus = app.webViews.buttons["+1"]
        XCTAssertTrue(plus.waitForExistence(timeout: 10))
        plus.tap()
        XCTAssertTrue(app.webViews.staticTexts["1"].waitForExistence(timeout: 5))
        shot("3 opened from the library")

        // A follow-up refines it: the model builds a new version.
        send("make it bigger", in: composer)
        XCTAssertTrue(text(containing: "Here it is.").waitForExistence(timeout: 30))
        waitUntilIdle()
        shot("4 refined")

        // A new app that throws: auto-fix asks the model to repair it.
        // A word no saved app has, so it is built afresh on every run.
        send("a broken thing with an error, take \(UUID().uuidString.prefix(6))", in: composer)
        XCTAssertTrue(app.webViews.buttons["+1"].waitForExistence(timeout: 30))
        // The error shows up 0.3 s in, auto-fix waits 1.5 s, then a second build.
        sleep(3)
        waitUntilIdle(timeout: 40)
        XCTAssertTrue(text(containing: "Here it is.").waitForExistence(timeout: 10))
        shot("5 repaired")

        // Model settings.
        revealAccount()
        let account = app.buttons["Account"].firstMatch
        XCTAssertTrue(account.waitForExistence(timeout: 10))
        account.tap()
        app.buttons["Model and settings"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 10))
        shot("6 model settings")
        app.buttons["Done"].firstMatch.tap()
    }

    /// Reading a saved app: on a phone it opens full screen and is refined
    /// through the sheet; on an iPad it is the stage in the last column.
    func testOpenAndRefineSavedApp() throws {
        signInIfNeeded()
        openApp("Counter")
        let plus = app.webViews.buttons["+1"]
        XCTAssertTrue(plus.waitForExistence(timeout: 20))
        shot("7 saved app")

        if app.buttons["Close"].firstMatch.exists {
            // Phone: the app fills the screen; the message box is a sheet.
            app.buttons["App actions"].firstMatch.tap()
            app.buttons["Refine…"].firstMatch.tap()
        }
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        send("make it bigger", in: composer)
        XCTAssertTrue(text(containing: "Here it is.").waitForExistence(timeout: 30))
        waitUntilIdle()
        shot("8 refined from the library")

        if UIDevice.current.userInterfaceIdiom == .pad {
            // Put the keyboard away (tap the title) and look at the stage in landscape:
            // its tools are in the bar (in a menu when narrow).
            app.navigationBars.firstMatch.tap()
            XCUIDevice.shared.orientation = .landscapeLeft
            sleep(3)
            shot("9 landscape")
            let tools = app.buttons["Stage actions"].firstMatch
            let rebuild = app.buttons["Rebuild from scratch"].firstMatch
            XCTAssertTrue((tools.exists && tools.isHittable) || (rebuild.exists && rebuild.isHittable))
            XCTAssertTrue(app.navigationBars.buttons["My apps"].firstMatch.isHittable, "no My apps in the bar")

            // Full screen: the app alone, without the bar or the message box.
            app.buttons["Full screen"].firstMatch.tap()
            sleep(1)
            shot("9c full screen")
            let composer = app.descendants(matching: .any)["composer"].firstMatch
            XCTAssertFalse(composer.exists && composer.isHittable, "the message box is still on screen")
            XCTAssertFalse(rebuild.exists && rebuild.isHittable, "the bar is still on screen")
            XCTAssertTrue(app.webViews.buttons["+1"].firstMatch.isHittable)
            // The status bar goes too: the app has the whole screen.
            let exit = app.buttons["Exit full screen"].firstMatch
            XCTAssertTrue(exit.isHittable)
            exit.tap()
            XCTAssertTrue(composer.waitForExistence(timeout: 5))
            XCTAssertTrue(app.buttons["Full screen"].firstMatch.waitForExistence(timeout: 5))
            XCUIDevice.shared.orientation = .portrait
        }
    }


    /// An app taller than the stage scrolls all the way to its end above the
    /// message box: nothing is left hidden under it, whether the page scrolls
    /// itself ("Tall layout") or is locked to the screen's height ("Locked
    /// layout": html and body clip; "Locked root": a 100vh box that clips).
    /// Each app's last element reads "BOTTOM OF THE APP".
    func testTallAppScrollsClearOfTheMessageBox() throws {
        try reachesTheEnd(of: "Tall layout")
    }

    /// The app opens with only the message box: an empty stage, no columns (iPad)
    /// or the New tab (phone).
    func testStartsWithOnlyTheMessageBox() throws {
        signInIfNeeded()
        app.terminate()
        app.launch()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 20), "no message box at launch")
        XCTAssertTrue(composer.isHittable)
        if isPad {
            XCTAssertFalse(app.descendants(matching: .any)["my-apps"].exists, "My apps shows at launch")
        } else {
            XCTAssertTrue(app.tabBars.buttons["New"].isSelected, "the phone does not start on New")
        }
        shot("55 launch")
    }

    /// iPad: the stage bar's New app and Close app, while an app is open.
    func testNewAndCloseFromTheBar() throws {
        guard isPad else { throw XCTSkip("The stage bar is the iPad's.") }
        signInIfNeeded()
        openApp("Counter")
        XCTAssertTrue(app.webViews.buttons["+1"].firstMatch.waitForExistence(timeout: 20))
        let close = app.navigationBars.buttons["Close app"].firstMatch
        XCTAssertTrue(close.waitForExistence(timeout: 5), "no Close app in the bar")
        XCTAssertTrue(app.navigationBars.buttons["New app"].firstMatch.exists, "no New app in the bar")
        shot("54 new and close in the bar")
        close.tap()
        XCTAssertTrue(gone(app.webViews.buttons["+1"].firstMatch, timeout: 10), "the app did not close")
        XCTAssertTrue(app.descendants(matching: .any)["composer"].firstMatch.waitForExistence(timeout: 5), "no empty stage")
        XCTAssertFalse(close.exists, "Close app stays without an app")
    }

    func testLockedLayoutScrollsClearOfTheMessageBox() throws {
        try reachesTheEnd(of: "Locked layout")
    }

    func testLockedRootScrollsClearOfTheMessageBox() throws {
        try reachesTheEnd(of: "Locked root")
    }

    private func reachesTheEnd(of title: String) throws {
        signInIfNeeded()
        revealLibrary()
        let row = libraryRow(title)
        try XCTSkipUnless(row.waitForExistence(timeout: 10), "no \(title) app")
        row.tap()
        let web = app.webViews.firstMatch
        XCTAssertTrue(web.waitForExistence(timeout: 20))
        sleep(2)
        shot("21 \(title)")
        for _ in 0..<6 { web.swipeUp(velocity: .fast) }
        sleep(1)
        shot("22 \(title) scrolled to its end")
        let end = app.webViews.staticTexts["BOTTOM OF THE APP"].firstMatch
        XCTAssertTrue(end.waitForExistence(timeout: 5))
        XCTAssertTrue(end.isHittable, "the app's end cannot be reached")
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        if composer.exists {
            XCTAssertLessThanOrEqual(end.frame.maxY, composer.frame.minY,
                                     "the app's end is under the message box: \(end.frame) vs \(composer.frame)")
        }
        XCTAssertLessThanOrEqual(end.frame.maxY, app.windows.firstMatch.frame.maxY)
    }

}
