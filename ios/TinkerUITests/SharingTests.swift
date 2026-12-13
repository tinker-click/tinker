import XCTest

/// The Share menu: making an app public under a category, publishing it as a web
/// page and taking it down, sending an app and the inbox.
///
/// Besides StageTests' setup, the tester's inbox needs two apps from the sharer,
/// "Inbox Gift" and "Inbox Decline Me", and the tester a comment on "Shared Timer"
/// (`seed.py apps` sends and writes them).
final class SharingTests: TinkerTestCase {
    func testMakePublicNeedsACategory() throws {
        signInIfNeeded()
        openApp("Counter")
        share("Make public…")
        let go = app.buttons["make-public"].firstMatch
        XCTAssertTrue(go.waitForExistence(timeout: 10))
        XCTAssertFalse(go.isEnabled, "it can be made public without a category")
        shot("30 make public: pick a category")
        let tools = app.buttons["category-tools"].firstMatch
        for _ in 0..<6 where !tools.exists { app.swipeUp() }
        tools.tap()
        XCTAssertTrue(go.isEnabled)
        go.tap()
        XCTAssertTrue(text(containing: "is public").waitForExistence(timeout: 10))

        // And back: private again, after asking.
        share("Make private…")
        app.alerts.buttons["Make private"].firstMatch.tap()
        XCTAssertTrue(text(containing: "is private again").waitForExistence(timeout: 10))
    }

    func testPublishAsAWebPageAndUnpublish() throws {
        signInIfNeeded()
        openApp("Counter")
        share("Publish as a web page…")
        // The first time: the name the pages live under, suggested from the account's name.
        let handle = app.textFields["publish-handle"].firstMatch
        if handle.waitForExistence(timeout: 10) {
            shot("31 choose your name on the web")
            app.buttons["publish-handle-save"].firstMatch.tap()
        }
        let publish = app.buttons["publish-go"].firstMatch
        XCTAssertTrue(publish.waitForExistence(timeout: 10))
        shot("32 publish card")
        // Preview as a visitor: the page runs as the site runs it, and nothing is published yet.
        app.buttons["publish-preview"].firstMatch.tap()
        XCTAssertTrue(text(containing: "So far the page gives the app everything").waitForExistence(timeout: 15),
                      "the preview did not run the page")
        shot("32b preview as a visitor")
        app.navigationBars.buttons.element(boundBy: 0).tap() // Back to the card, as it was
        XCTAssertTrue(publish.waitForExistence(timeout: 10))
        publish.tap()
        let url = app.staticTexts["publish-url"].firstMatch
        XCTAssertTrue(url.waitForExistence(timeout: 20), "the page was not published")
        XCTAssertTrue(url.label.hasSuffix("/counter"), url.label)
        shot("33 published")
        app.buttons["Close"].firstMatch.tap()

        // It is in the list, and can be taken down.
        share("My published apps")
        let unpublish = app.buttons["Unpublish"].firstMatch
        XCTAssertTrue(unpublish.waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["In app"].firstMatch.isEnabled, "the page does not know its app")
        shot("34 my published apps")
        unpublish.tap()
        app.alerts.buttons["Unpublish"].firstMatch.tap() // the confirmation
        XCTAssertTrue(app.staticTexts["Nothing published yet"].waitForExistence(timeout: 10))
    }

    func testSendRefusesYourself() throws {
        signInIfNeeded()
        openApp("Counter")
        share("Send to…")
        let to = app.textFields["send-to"].firstMatch
        XCTAssertTrue(to.waitForExistence(timeout: 10))
        let go = app.buttons["send-go"].firstMatch
        XCTAssertFalse(go.isEnabled)
        to.tap()
        to.typeText(env["TINKER_EMAIL"] ?? "tester@example.test")
        XCTAssertTrue(go.isEnabled)
        go.tap()
        // The card stays open with the server's reason.
        XCTAssertTrue(app.staticTexts["send-error"].waitForExistence(timeout: 10))
        shot("35 send: the server's reason")
    }

    func testInboxAcceptAndDecline() throws {
        signInIfNeeded()
        openApp("Counter")
        share("View Inbox")
        let accept = app.buttons["inbox-accept"].firstMatch
        guard accept.waitForExistence(timeout: 10) else { throw XCTSkip("The inbox is empty: run seed.py apps again.") }
        shot("36 inbox")
        // Decline one (the other row stays), accept the first.
        let rows = app.buttons.matching(identifier: "inbox-decline")
        XCTAssertEqual(rows.count, 2)
        rows.element(boundBy: 1).tap()
        XCTAssertTrue(gone(app.buttons.matching(identifier: "inbox-decline").element(boundBy: 1)))
        accept.tap()
        XCTAssertTrue(text(containing: "is in your library now").waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["Open"].firstMatch.waitForExistence(timeout: 5))
        shot("37 accepted")
    }

    func testGalleryCommentsButton() throws {
        signInIfNeeded()
        showLibraryView("Discover")
        let comments = app.buttons["comments-Shared Timer"].firstMatch
        XCTAssertTrue(comments.waitForExistence(timeout: 15), "no comments button on the shared app")
        comments.tap()
        XCTAssertTrue(app.staticTexts["A handy little timer"].waitForExistence(timeout: 10))
        shot("38 comments of a shared app")
    }


    /// The test server sends no email, so the sheet is the one that opens the email app: its address is optional.
    func testSendByEmailWritesTheMessage() throws {
        signInIfNeeded()
        openApp("Counter")
        share("Send by email…")
        let subject = app.textFields["email-subject"].firstMatch
        XCTAssertTrue(subject.waitForExistence(timeout: 10), "no email sheet")
        XCTAssertEqual(subject.value as? String, "Counter")
        XCTAssertTrue(app.textViews["email-body"].firstMatch.exists || app.textFields["email-body"].firstMatch.exists)
        let go = app.buttons["email-go"].firstMatch
        XCTAssertTrue(go.isEnabled, "the address is optional when the email app opens")
        let to = app.textFields["email-to"].firstMatch
        to.tap()
        to.typeText("not an address")
        XCTAssertFalse(go.isEnabled, "a wrong address was accepted")
        shot("46 send by email")
    }

    // MARK: helpers

    /// An item of the Share menu: the iPad's bar has the menu; a phone has it under the app's menu.
    private func share(_ item: String) {
        let bar = app.buttons["Share this app"].firstMatch
        if bar.waitForExistence(timeout: 20) && bar.isHittable {
            bar.tap()
        } else {
            var menu = app.buttons["App actions"].firstMatch
            if !menu.waitForExistence(timeout: 20) { menu = app.buttons["Stage actions"].firstMatch }
            XCTAssertTrue(menu.waitForExistence(timeout: 5), "no app menu")
            menu.tap()
            let share = app.buttons["Share"].firstMatch
            XCTAssertTrue(share.waitForExistence(timeout: 5), "no Share in the app menu")
            share.tap()
        }
        let entry = app.buttons[item].firstMatch
        XCTAssertTrue(entry.waitForExistence(timeout: 5), "no \(item) in the Share menu")
        entry.tap()
    }
}
