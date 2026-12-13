import XCTest

/// The empty stage's message box, for the tests below.
extension TinkerTestCase {
    fileprivate func freshStage() -> XCUIElement {
        signInIfNeeded()
        revealLibrary()
        openNewApp()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        // The design system question appears once the library has loaded and moves the message box:
        // let it settle before anything is tapped.
        _ = app.descendants(matching: .any)["design-ask"].firstMatch.waitForExistence(timeout: 4)
        return composer
    }

    fileprivate func element(_ id: String) -> XCUIElement { app.descendants(matching: .any)[id].firstMatch }
}

/// The prompt coach: questions that make a short first request better.
final class CoachTests: TinkerTestCase {
    func testQuestionsAreSuggestedWhileTyping() throws {
        let composer = freshStage()
        composer.tap()
        composer.typeText("a timer")
        let row = text(containing: "Make this request better")
        XCTAssertTrue(row.waitForExistence(timeout: 10), "no coach suggestion")
        row.tap()
        let strip = element("coach")
        XCTAssertTrue(strip.waitForExistence(timeout: 5), "no questions")
        shot("61 the coach's questions")
        // A choice adds its sentence to the request in the box.
        let before = composer.value as? String ?? ""
        let chip = strip.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'coach-'")).firstMatch
        XCTAssertTrue(chip.waitForExistence(timeout: 5))
        chip.tap()
        let after = composer.value as? String ?? ""
        XCTAssertNotEqual(before, after, "a choice added nothing to the request")
        XCTAssertTrue(after.hasPrefix("a timer"))
        // Typing takes over: the questions go.
        composer.typeText(" now")
        XCTAssertTrue(gone(strip, timeout: 5), "the questions stayed")
    }

    func testCoachAsksBeforeSending() throws {
        let composer = freshStage()
        send("a timer", in: composer)
        let strip = element("coach")
        XCTAssertTrue(strip.waitForExistence(timeout: 10), "sending a short first request did not ask")
        XCTAssertFalse(app.buttons["Stop"].exists, "the request went before the questions were answered")
        shot("62 the coach asks")
        // Send waits for every single-choice question.
        element("coach-send").tap()
        XCTAssertTrue(strip.exists, "Send went with unanswered questions")
        element("coach-anyway").tap()
        XCTAssertTrue(gone(strip, timeout: 10), "the questions stayed after Do it anyway")
        XCTAssertTrue(pageText("0").waitForExistence(timeout: 30) || app.webViews.firstMatch.waitForExistence(timeout: 30),
                      "the request was not sent")
    }
}

/// Design systems: the library, the one new apps use, the model writing one, and the
/// composer's question.
///
/// Needs a stand-in model that calls `create_design_system` for "a design system like".
final class DesignSystemTests: TinkerTestCase {
    func testPickingTheDesignSystemForNewApps() throws {
        let composer = freshStage()
        send("/design-systems", in: composer)
        XCTAssertTrue(app.navigationBars["Design systems"].waitForExistence(timeout: 10), "no design systems list")
        let first = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'design-ds-'")).firstMatch
        XCTAssertTrue(first.waitForExistence(timeout: 10), "no design systems listed")
        shot("63 design systems")
        first.tap()
        let use = app.buttons["Use it for new apps"].firstMatch
        for _ in 0..<4 where !use.exists { app.swipeUp() }
        XCTAssertTrue(use.waitForExistence(timeout: 5), "no way to select it")
        use.tap()
        XCTAssertTrue(app.buttons["Stop using it for new apps"].waitForExistence(timeout: 10), "it was not selected")
        app.buttons["Stop using it for new apps"].tap()
        XCTAssertTrue(app.buttons["Use it for new apps"].waitForExistence(timeout: 10), "it stayed selected")
    }

    func testTheModelWritesADesignSystem() throws {
        let composer = freshStage()
        send("a design system like a teal poster", in: composer)
        waitUntilIdle(timeout: 60)
        send("/design-systems", in: composer)
        XCTAssertTrue(app.navigationBars["Design systems"].waitForExistence(timeout: 10))
        let made = element("design-ds-test-palette")
        XCTAssertTrue(made.waitForExistence(timeout: 10), "the design system the model wrote is not listed")
        made.tap()
        // Its own can be deleted; undo the test's work.
        let delete = app.buttons["Delete"].firstMatch
        for _ in 0..<6 where !delete.exists { app.swipeUp() }
        XCTAssertTrue(delete.waitForExistence(timeout: 5), "no Delete for its own design system")
        delete.tap()
        XCTAssertTrue(gone(element("design-ds-test-palette"), timeout: 10), "it was not deleted")
    }

    func testTheComposerAsksWhichOneNewAppsUse() throws {
        let composer = freshStage()
        let ask = element("design-ask")
        guard ask.waitForExistence(timeout: 10) else { throw XCTSkip("the account already answered the question") }
        shot("64 the design system question")
        app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'design-ask-ds-'")).firstMatch.tap()
        XCTAssertTrue(gone(ask, timeout: 10), "the question stayed after an answer")
        // Put it back for the next run.
        send("/design-systems", in: composer)
        app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'design-ds-'")).firstMatch.tap()
        let stop = app.buttons["Stop using it for new apps"].firstMatch
        for _ in 0..<4 where !stop.exists { app.swipeUp() }
        stop.tap()
    }
}
