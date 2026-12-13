import XCTest

/// Speech recognition: the /speech screen in Settings lists the catalog of speech models (none
/// ships with the app), and a download starts and can be stopped. Runs without a server.
final class SpeechTests: TinkerTestCase {
    func testTheSpeechScreenOnDevice() throws {
        signOutIfNeeded()
        let local = app.buttons["Use Tinker without a server"].firstMatch
        XCTAssertTrue(local.waitForExistence(timeout: 10))
        local.tap()
        XCTAssertTrue(app.descendants(matching: .any)["New app"].firstMatch.waitForExistence(timeout: 20), "the library did not open")
        revealAccount()
        let account = app.buttons["Account"].firstMatch
        XCTAssertTrue(account.waitForExistence(timeout: 10))
        account.tap()
        app.buttons["Model and settings"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 10))
        let link = app.staticTexts["Speech recognition"].firstMatch
        let form = app.collectionViews.firstMatch
        for _ in 0..<8 where !(link.exists && link.isHittable) { form.swipeUp(velocity: .slow) }
        link.tap()
        let small = app.descendants(matching: .any)["speech-whisper-small"].firstMatch
        XCTAssertTrue(small.waitForExistence(timeout: 10), "no catalog models")
        XCTAssertTrue(app.descendants(matching: .any)["speech-whisper-base-en"].firstMatch.exists)
        shot("47 speech")

        // A download starts, then stops; what was fetched is kept to resume.
        let download = small.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Download'")).firstMatch
        XCTAssertTrue(download.exists, "no Download button")
        download.tap()
        let cancel = small.buttons["Cancel"].firstMatch
        XCTAssertTrue(cancel.waitForExistence(timeout: 10), "the download did not start")
        sleep(3)
        shot("48 speech downloading")
        cancel.tap()
        let resume = small.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Resume'")).firstMatch
        XCTAssertTrue(resume.waitForExistence(timeout: 10), "no way to go on after stopping")
        shot("49 speech stopped")
    }
}
