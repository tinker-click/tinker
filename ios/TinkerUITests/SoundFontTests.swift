import XCTest

/// SoundFonts: an app's `tk.synth` loads the synthesizer and the built-in font from the
/// app, and the SoundFonts screen in Settings lists the fonts.
///
/// Needs an app titled "Synth check" that shows "synth ready: <font>" once `tk.synth`
/// has loaded (ios/TestSupport/apps/synth-check.html).
final class SoundFontTests: TinkerTestCase {
    func testTheSynthesizerLoadsInAnApp() throws {
        signInIfNeeded()
        openApp("Synth check")
        XCTAssertTrue(pageText("synth ready: Super Small").waitForExistence(timeout: 30),
                      "tk.synth did not load: \(pageText("synth").label)")
        shot("44 tk.synth")
    }

    func testTheSoundFontsScreen() throws {
        signInIfNeeded()
        revealAccount()
        let account = app.buttons["Account"].firstMatch
        XCTAssertTrue(account.waitForExistence(timeout: 10))
        account.tap()
        app.buttons["Model and settings"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 10))
        let link = app.staticTexts["SoundFonts"].firstMatch
        let form = app.collectionViews.firstMatch
        for _ in 0..<6 where !(link.exists && link.isHittable) { form.swipeUp(velocity: .slow) }
        link.tap()
        let builtin = app.descendants(matching: .any)["soundfont-super-small"].firstMatch
        XCTAssertTrue(builtin.waitForExistence(timeout: 10), "no built-in font")
        XCTAssertTrue(app.staticTexts["In use"].firstMatch.exists, "the built-in font is not in use")
        XCTAssertTrue(app.descendants(matching: .any)["soundfont-sonifont"].firstMatch.exists, "no catalog fonts")
        XCTAssertTrue(app.buttons["Download"].firstMatch.exists, "no Download button")
        shot("45 soundfonts")
    }
}
