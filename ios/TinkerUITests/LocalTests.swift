import XCTest

/// Tinker without a server (the desktop's `/app-mode local`): the library is on
/// the device, apps built there are kept there, and what needs a server is not
/// offered.
final class LocalTests: TinkerTestCase {
    func testTheLibraryOnDevice() throws {
        signOutIfNeeded()
        let local = app.buttons["Use Tinker without a server"].firstMatch
        XCTAssertTrue(local.waitForExistence(timeout: 10), "no choice to use Tinker without a server")
        shot("45 without a server")
        local.tap()
        XCTAssertTrue(app.descendants(matching: .any)["New app"].firstMatch.waitForExistence(timeout: 20), "the library did not open")

        // Build an app: it is kept in the library on the device.
        openNewApp()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        send("a tally kept on the device", in: composer)
        XCTAssertTrue(app.webViews.buttons["+1"].firstMatch.waitForExistence(timeout: 30), "the app was not built")
        waitUntilIdle()
        revealLibrary()
        XCTAssertTrue(libraryRow("Tally").waitForExistence(timeout: 10), "the app is not in the library")
        XCTAssertFalse(app.staticTexts["Discover"].exists || app.tabBars.buttons["Discover"].exists,
                       "Discover needs a server")
        shot("46 the library on the device")

        // Still there after starting again.
        app.terminate()
        app.launch()
        revealLibrary()
        XCTAssertTrue(libraryRow("Tally").waitForExistence(timeout: 15), "the library on the device was not kept")

        // Back to the sign-in screen for a server.
        signOutIfNeeded()
        signInIfNeeded()
    }
}
