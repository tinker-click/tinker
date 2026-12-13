import XCTest

/// The library kept on the device: with the server out of reach, the apps
/// opened before still open.
final class OfflineTests: TinkerTestCase {
    func testTheLibraryWithoutTheServer() throws {
        signInIfNeeded()
        openApp("Counter")
        XCTAssertTrue(app.webViews.buttons["+1"].firstMatch.waitForExistence(timeout: 20))

        // Again, with the server out of reach (nothing listens on port 9).
        app.terminate()
        app.launchArguments += ["-serverURL", "http://127.0.0.1:9"]
        app.launch()
        revealLibrary()
        XCTAssertTrue(app.descendants(matching: .any)["offline"].firstMatch.waitForExistence(timeout: 30), "no offline notice")
        shot("44 offline")
        openApp("Counter")
        XCTAssertTrue(app.webViews.buttons["+1"].firstMatch.waitForExistence(timeout: 20), "the kept app did not open")
    }
}
