import XCTest

/// What every UI test needs: the app launched against a test server and model
/// (see the environment in StageTests.swift), and ways around both layouts.
class TinkerTestCase: XCTestCase {
    var app: XCUIApplication!
    let env = ProcessInfo.processInfo.environment

    /// Look in the library before building (the app's setting).
    var reuseApps: Bool { true }

    override func setUpWithError() throws {
        continueAfterFailure = false
        guard env["TINKER_EMAIL"] != nil, env["TINKER_PASSWORD"] != nil else {
            throw XCTSkip("Set TINKER_EMAIL and TINKER_PASSWORD (see StageTests.swift).")
        }
        app = XCUIApplication()
        // The UserDefaults argument domain: the model settings for this run only.
        app.launchArguments += [
            "-model.provider", "custom",
            "-model.custom.baseURL", env["TINKER_MODEL_URL"] ?? "http://127.0.0.1:8799/v1",
            "-model.custom.model", env["TINKER_MODEL"] ?? "mock-builder",
            "-reuseApps", reuseApps ? "YES" : "NO",
            "-autoFix", "YES",
        ]
        // The library on the server, except where the one on the device is under
        // test (a run that stopped half way must not leave the others there).
        if !name.contains("OnDevice") { app.launchArguments += ["-libraryOnDevice", "NO"] }
        // The welcome tour only where it is under test.
        if !name.contains("Welcome") && !name.contains("Intro") { app.launchArguments += ["-welcomed", "YES"] }
        // The intro animation only where it is under test (there from the start, whatever an earlier run left).
        app.launchArguments += ["-introSeen", name.contains("Intro") ? "NO" : "YES"]
        if name.contains("Intro") { app.launchArguments += ["-welcomed", "NO"] }
        // The prompt coach asks before sending only where that is under test.
        if name.contains("CoachAsks") { app.launchArguments += ["-coachAsks", "YES"] }
        // Test runs send no error reports.
        app.launchEnvironment["TENKTS_NO_ERROR_REPORTS"] = "1"
        // A shared folder of the app's own (the Files picker is out of reach).
        app.launchEnvironment["TINKER_TEST_SHARED_FOLDER"] = "1"
        app.launchEnvironment["TINKER_UI_TEST"] = "1"
        XCUIDevice.shared.orientation = .portrait
        app.launch()
    }


    // MARK: helpers

    /// Bring the list of apps on screen: the Library tab on a phone; on an
    /// iPad in portrait the columns float, so show them.
    /// My apps: the phone's Library tab, or the iPad's overlay over the stage.
    func revealLibrary() {
        let close = app.buttons["Close"].firstMatch
        if close.exists && close.isHittable { close.tap() } // a full-screen app on a phone
        let tab = app.tabBars.buttons["Library"]
        if tab.exists {
            tab.tap()
            return
        }
        let myApps = app.descendants(matching: .any)["my-apps"].firstMatch
        if myApps.exists { return }
        closeOverlay() // the Gallery
        let button = app.navigationBars.buttons["My apps"].firstMatch
        if button.waitForExistence(timeout: 10) { button.tap() }
        _ = myApps.waitForExistence(timeout: 5)
    }

    /// Where the Account menu is: the phone's Library tab, or the iPad's stage bar
    /// (with nothing over the stage).
    func revealAccount() {
        if app.tabBars.buttons["Library"].exists { return revealLibrary() }
        closeOverlay()
    }

    /// iPad: put away My apps or the Gallery.
    func closeOverlay() {
        let close = app.buttons["overlay-close"].firstMatch
        if close.exists && close.isHittable {
            close.tap()
            _ = gone(close, timeout: 3)
        }
    }

    /// Type into a field that may already hold something (the last server, the last email).
    func replaceText(in field: XCUIElement, with text: String) {
        field.tap()
        // A field in a sheet that is still settling can miss the first tap.
        for _ in 0..<3 where !((field.value(forKey: "hasKeyboardFocus") as? Bool) ?? true) {
            usleep(500_000)
            field.tap()
        }
        let old = (field.value as? String) ?? ""
        if !old.isEmpty, old != field.placeholderValue {
            // Deletes go before the cursor: put it after the text (a tap can land in the middle).
            field.coordinate(withNormalizedOffset: CGVector(dx: 0.98, dy: 0.5)).tap()
            field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: old.count + 2))
        }
        field.typeText(text)
    }

    func signInIfNeeded() {
        let signIn = app.buttons["Sign in"]
        let ready = app.descendants(matching: .any)["New app"].firstMatch
        // A saved session the server no longer knows ends on the sign-in screen after a moment.
        for _ in 0..<20 where !signIn.exists && !ready.exists { usleep(500_000) }
        if !signIn.exists && ready.exists { sleep(2) }
        if signIn.waitForExistence(timeout: 1) {
            let server = app.textFields.element(boundBy: 0)
            replaceText(in: server, with: env["TINKER_SERVER"] ?? "http://127.0.0.1:8787")
            let email = app.textFields.element(boundBy: 1)
            replaceText(in: email, with: env["TINKER_EMAIL"] ?? "")
            let password = app.secureTextFields.firstMatch
            password.tap()
            password.typeText(env["TINKER_PASSWORD"] ?? "")
            signIn.tap()
        }
        let signedIn = app.descendants(matching: .any)["New app"].firstMatch.waitForExistence(timeout: 20)
        if !signedIn { print("NOT-SIGNED-IN\n" + app.debugDescription) } // for CI logs
        XCTAssertTrue(signedIn, "not signed in")
    }

    /// The New tab on a phone; on an iPad "New app" is in the sidebar, or a
    /// button on the empty stage while the columns are put away.
    func openNewApp() {
        let tab = app.tabBars.buttons["New"]
        if tab.exists {
            tab.tap()
            return
        }
        closeOverlay()
        let bar = app.navigationBars.buttons["New app"].firstMatch
        if bar.waitForExistence(timeout: 5) && bar.isHittable {
            bar.tap()
            return
        }
        let button = app.buttons["New app"].firstMatch
        if button.exists && button.isHittable {
            button.tap()
        } else {
            app.staticTexts["New app"].firstMatch.tap()
        }
    }

    func send(_ text: String, in composer: XCUIElement) {
        composer.tap()
        composer.typeText(text)
        app.buttons["Send"].firstMatch.tap()
    }

    /// Waits until the stage is no longer working (the Stop button is gone).
    func waitUntilIdle(timeout: TimeInterval = 30) {
        let stop = app.buttons["Stop"].firstMatch
        let gone = expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: stop)
        wait(for: [gone], timeout: timeout)
    }

    /// Open a saved app from the library.
    func openApp(_ title: String) {
        revealLibrary()
        let row = libraryRow(title)
        XCTAssertTrue(row.waitForExistence(timeout: 10), "no \(title) app")
        row.tap()
    }

    /// Text inside a running app.
    func pageText(_ s: String) -> XCUIElement {
        app.webViews.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", s)).firstMatch
    }

    var isPad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    /// Back to the sign-in screen.
    func signOutIfNeeded() {
        if app.buttons["Sign in"].waitForExistence(timeout: 5) { return }
        revealAccount()
        let account = app.buttons["Account"].firstMatch
        guard account.waitForExistence(timeout: 10) else { return }
        account.tap()
        // The library on the device has no account: leave it for the sign-in screen.
        let leave = app.buttons["Use a Tinker server…"].firstMatch
        if leave.waitForExistence(timeout: 2) {
            leave.tap()
            app.buttons["Go to sign-in"].firstMatch.tap()
        } else {
            app.buttons["Sign out"].firstMatch.tap()
            let confirm = app.buttons["Sign out"].firstMatch
            if confirm.waitForExistence(timeout: 5) { confirm.tap() }
        }
        let out = app.buttons["Sign in"].waitForExistence(timeout: 10)
        if !out { print("NOT-SIGNED-OUT\n" + app.debugDescription) }
        XCTAssertTrue(out, "not signed out")
    }

    /// Whether `el` is gone (or goes within `timeout`).
    func gone(_ el: XCUIElement, timeout: TimeInterval = 5) -> Bool {
        let wait = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"), object: el)
        return XCTWaiter.wait(for: [wait], timeout: timeout) == .completed
    }

    func text(containing s: String) -> XCUIElement {
        app.staticTexts.containing(NSPredicate(format: "label CONTAINS %@", s)).firstMatch
    }

    func shot(_ name: String) {
        let a = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        a.name = name
        a.lifetime = .keepAlways
        add(a)
    }

    /// Show one of the library's views: on an iPad the sidebar's entry, on a phone
    /// its tab (Discover) or the Library tab's menu (Recently Deleted).
    func showLibraryView(_ name: String) {
        revealLibrary()
        let tab = app.tabBars.buttons[name]
        if tab.exists {
            tab.tap()
            return
        }
        if app.tabBars.firstMatch.exists {
            app.tabBars.buttons["Library"].tap()
            // A search in progress hides the bar's buttons.
            let cancel = app.buttons["Cancel"].firstMatch
            if cancel.exists && cancel.isHittable { cancel.tap() }
            app.navigationBars.buttons["Library options"].firstMatch.tap()
            app.buttons[name].firstMatch.tap()
            return
        }
        // iPad: the Gallery from the stage bar; Recently Deleted from My apps' menu.
        if name == "Discover" {
            closeOverlay()
            app.navigationBars.buttons["Gallery"].firstMatch.tap()
            _ = app.descendants(matching: .any)["gallery"].firstMatch.waitForExistence(timeout: 10)
        } else {
            revealLibrary()
            app.buttons["Library options"].firstMatch.tap()
            app.buttons[name].firstMatch.tap()
        }
    }

    /// Open the context menu of a row or card by its title.
    func contextMenu(on title: String) {
        var row = app.staticTexts[title].firstMatch
        // Below the fold of a long list: search for it.
        if !(row.waitForExistence(timeout: 5) && row.isHittable) { row = libraryRow(title) }
        XCTAssertTrue(row.waitForExistence(timeout: 10), "no \(title)")
        row.press(forDuration: 1.2)
    }

    /// A saved app's row in the library, found with the search field when it is
    /// not in view (a long library only shows the rows on screen).
    func libraryRow(_ title: String) -> XCUIElement {
        // iPad: a card in My apps, found with its filter.
        if !app.tabBars.buttons["Library"].exists {
            revealLibrary()
            let card = app.descendants(matching: .any)["library-app-\(title)"].firstMatch
            if card.waitForExistence(timeout: 3) && card.isHittable { return card }
            let filter = app.textFields["library-filter"].firstMatch
            if filter.waitForExistence(timeout: 5) {
                replaceText(in: filter, with: title)
                _ = card.waitForExistence(timeout: 5)
            }
            return card
        }
        // In a row: the stage's title can be the same.
        let row = app.cells.staticTexts[title].firstMatch
        if row.waitForExistence(timeout: 3) && row.isHittable { return row }
        let search = app.searchFields.firstMatch
        if search.waitForExistence(timeout: 5) {
            search.tap()
            search.typeText(title)
            _ = row.waitForExistence(timeout: 5)
        }
        return row
    }

}
