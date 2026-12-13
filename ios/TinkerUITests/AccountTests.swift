import XCTest

/// Creating an account on the sign-in screen, and the debug log.
///
/// Needs a server that lets newcomer@example.test register (scripts/ios-ui-tests.sh
/// starts one); without it the account test is skipped.
final class AccountTests: TinkerTestCase {
    func testCreateAnAccount() throws {
        guard env["TINKER_SERVER"] != nil else {
            throw XCTSkip("Needs a fresh server that allows newcomer@example.test (scripts/ios-ui-tests.sh).")
        }
        signOutIfNeeded()
        let create = app.buttons["Create an account"].firstMatch
        XCTAssertTrue(create.waitForExistence(timeout: 10))
        replaceText(in: app.textFields.element(boundBy: 0), with: env["TINKER_SERVER"] ?? "http://127.0.0.1:8787")
        create.tap()
        // The fields: the server, the invite code, the name, the email. The test server has no such code.
        replaceText(in: app.textFields["invite-code"].firstMatch, with: "WELCOME")
        replaceText(in: app.textFields.element(boundBy: 2), with: "Newcomer")
        replaceText(in: app.textFields.element(boundBy: 3), with: "newcomer@example.test")
        let password = "newcomer-\(UUID().uuidString.prefix(8))"
        // Plain fields under UI tests (see LoginView.secret): server, invite, name, email, password, again.
        replaceText(in: app.textFields.element(boundBy: 4), with: password)
        replaceText(in: app.textFields.element(boundBy: 5), with: password)
        XCTAssertTrue(app.staticTexts["Help us squash the bugs in Tinker.click."].exists, "the short error-reports line is missing")
        shot("41 create an account")
        app.buttons["Create account"].firstMatch.tap()
        // The code is sent, and refused: the reason shows and the cursor goes back to its box.
        XCTAssertTrue(app.staticTexts["That invite code does not exist. Check it for typos."].waitForExistence(timeout: 15),
                      "the refused invite code was not explained")
        let code = app.textFields["invite-code"].firstMatch
        XCTAssertEqual(code.value(forKey: "hasKeyboardFocus") as? Bool, true, "the cursor did not go to the invite code")
        shot("41b invite code refused")
        // Without a code the account is made.
        replaceText(in: code, with: "")
        app.buttons["Create account"].firstMatch.tap()
        // The workspace (iPad) or the tabs (phone).
        let signedIn = app.navigationBars.buttons["My apps"].firstMatch.waitForExistence(timeout: 20) || app.tabBars.firstMatch.exists
        if !signedIn { print("NOT-REGISTERED\n" + app.debugDescription) }
        XCTAssertTrue(signedIn, "not signed in with the new account")
        // Back to the test account for the other tests.
        signOutIfNeeded()
    }

    func testDebugLog() throws {
        signInIfNeeded()
        openDebugLog()
        let record = app.switches["Record model requests"].firstMatch
        XCTAssertTrue(record.waitForExistence(timeout: 5))
        if (record.value as? String) != "1" {
            // The switch itself (a tap on the row's label does not flip it).
            let knob = record.switches.firstMatch
            (knob.exists ? knob : record).tap()
        }
        XCTAssertEqual(record.value as? String, "1", "recording is not on")
        app.navigationBars["Debug log"].buttons["Settings"].firstMatch.tap()
        app.navigationBars["Settings"].buttons["Done"].firstMatch.tap()
        sleep(1)

        revealLibrary()
        openNewApp()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        send("a debug log check", in: composer)
        waitUntilIdle(timeout: 40)

        openDebugLog()
        let request = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", "request")).firstMatch
        XCTAssertTrue(request.waitForExistence(timeout: 10), "no model request in the log")
        shot("42 debug log")
    }

    private func openDebugLog() {
        revealAccount()
        let settings = app.buttons["Model and settings"].firstMatch
        for _ in 0..<3 where !settings.exists {
            app.buttons["Account"].firstMatch.tap()
            _ = settings.waitForExistence(timeout: 3)
        }
        settings.tap()
        let link = app.buttons["Debug log"].firstMatch
        for _ in 0..<8 where !(link.exists && link.isHittable) { app.collectionViews.firstMatch.swipeUp(velocity: .slow) }
        link.tap()
    }
}
