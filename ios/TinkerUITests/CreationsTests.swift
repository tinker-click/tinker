import XCTest

/// What the model makes to keep: a theme of its own (create_theme) and a
/// PowerPoint file (create_presentation).
///
/// Needs a stand-in model that answers "a theme like …" with create_theme
/// ("Test Brand", accent #e61a27) and "a presentation …" with
/// create_presentation ("UI test deck.pptx"), and the "Theme check" app.
final class CreationsTests: TinkerTestCase {
    /// The requests are not apps; saved test apps could match their words.
    override var reuseApps: Bool { false }

    func testTheModelDesignsATheme() throws {
        signInIfNeeded()
        ask("a theme like a test brand")
        XCTAssertTrue(text(containing: "Switched to the theme").waitForExistence(timeout: 30), "the theme was not applied")
        openApp("Theme check")
        XCTAssertTrue(pageText("accent #e61a27").waitForExistence(timeout: 15), "apps did not get the theme")
        shot("39 a theme of its own")

        // It is in the list and can be deleted again.
        revealAccount()
        app.buttons["Account"].firstMatch.tap()
        app.buttons["Model and settings"].firstMatch.tap()
        app.staticTexts["Theme"].firstMatch.tap()
        let row = app.buttons["Test Brand"].firstMatch
        for _ in 0..<8 where !(row.exists && row.isHittable) { app.collectionViews.firstMatch.swipeUp(velocity: .slow) }
        XCTAssertTrue(row.exists, "the theme is not in the list")
        row.swipeLeft()
        app.buttons["Delete"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Test Brand"].waitForNonExistence(timeout: 5), "the theme was not deleted")
    }

    func testTheModelMakesAPresentation() throws {
        signInIfNeeded()
        ask("a presentation about tests")
        waitUntilIdle(timeout: 60)
        XCTAssertTrue(text(containing: "Here it is").waitForExistence(timeout: 10), "the model did not finish")

        // The deck is a stored file.
        // The Library tab's menu on a phone, My apps' menu on an iPad.
        showLibraryView("Stored Files")
        let search = app.searchFields["Search files"].firstMatch
        XCTAssertTrue(search.waitForExistence(timeout: 10))
        search.tap()
        search.typeText("UI test deck")
        let row = app.descendants(matching: .any)["file-UI test deck.pptx"].firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 10), "no deck among the stored files")
        shot("40 a presentation")
        row.swipeLeft()
        app.buttons["Delete"].firstMatch.tap()
        app.buttons["Delete"].firstMatch.tap() // the confirmation
    }

    /// The folder tools: the model adds a file to a shared folder and reads it back.
    func testSharedFolder() throws {
        signInIfNeeded()
        let word = "w\(Int(Date().timeIntervalSince1970))"
        ask("put a note in the folder \(word)")
        XCTAssertTrue(text(containing: "The note says: hello \(word)").waitForExistence(timeout: 30), "the note did not go through the folder")
        shot("43 a shared folder")
    }

    private func ask(_ request: String) {
        revealLibrary()
        openNewApp()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        send(request, in: composer)
    }
}
