import XCTest

/// Windows beside the app, and the other open apps (multitasking).
///
/// Needs a stand-in model that answers "two windows" with a "Listener" app and,
/// beside it (split_ui, 40%), a "Sender" window whose "Send hello" button sends
/// window 0 a message; and saved apps titled "Theme check" and "Bridge check".
final class WindowsTests: TinkerTestCase {
    /// Every run builds a new "Listener"; earlier ones would match the request.
    override var reuseApps: Bool { false }

    func testModelOpensWindowsThatTalk() throws {
        signInIfNeeded()
        revealLibrary()
        openNewApp()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        send("two windows \(Int(Date().timeIntervalSince1970))", in: composer)
        XCTAssertTrue(pageText("Listener").waitForExistence(timeout: 20), "no app")

        // A phone shows one window at a time.
        if !isPad { tab(1).tap() }
        let hello = app.webViews.buttons["Send hello"].firstMatch
        XCTAssertTrue(hello.waitForExistence(timeout: 15), "no second window")
        XCTAssertTrue(pageText("window 1 of 2").waitForExistence(timeout: 10), "the window does not know its place")
        hello.tap()
        if !isPad { tab(0).tap() }
        XCTAssertTrue(pageText("got hello from 1").waitForExistence(timeout: 10), "the message did not arrive")
        shot("31 two windows")

        // The model reads what another window shows (read_window).
        waitUntilIdle()
        send("read window 1", in: composer)
        XCTAssertTrue(text(containing: "Read it: Window 1 (\"Sender\")").waitForExistence(timeout: 30), "read_window did not answer with the window's page")

        var size = ""
        if isPad {
            // split_ui gave the second window 40%; drag the divider to the right.
            let divider = app.descendants(matching: .any)["divider-/0"].firstMatch
            XCTAssertTrue(divider.waitForExistence(timeout: 5))
            XCTAssertEqual(divider.value as? String, "60 percent")
            let from = divider.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
            from.press(forDuration: 0.2, thenDragTo: from.withOffset(CGVector(dx: 90, dy: 0)))
            XCTAssertTrue(wait(for: divider, notValue: "60 percent"), "the divider did not move")
            size = divider.value as? String ?? ""
        }
        waitUntilIdle()

        // The windows are saved with the app.
        openApp("Listener")
        XCTAssertTrue(wait(gone: text(containing: "Here it is")), "the saved app did not open")
        XCTAssertTrue(pageText("Sender").waitForExistence(timeout: 20) || tab(1).waitForExistence(timeout: 5),
                      "the window was not saved with the app")
        if isPad {
            let divider = app.descendants(matching: .any)["divider-/0"].firstMatch
            XCTAssertTrue(wait(for: divider, value: size), "the size was not saved (\(size))")
            let close = app.buttons["window-close-1"].firstMatch
            XCTAssertTrue(close.waitForExistence(timeout: 5))
            close.tap()
            shot("34 closed")
            XCTAssertTrue(wait(gone: app.webViews.buttons["Send hello"].firstMatch), "the window did not close")
        }

        // Leave the library as it was, so other tests find their apps.
        deleteApp("Listener")
    }

    func testOpenBesideAndTheRail() throws {
        guard UIDevice.current.userInterfaceIdiom == .pad else { throw XCTSkip("The iPad's workspace.") }
        signInIfNeeded()
        openApp("Theme check")
        XCTAssertTrue(pageText("accent #").waitForExistence(timeout: 15))

        // A saved app beside the one on screen, from the library's menu.
        revealLibrary()
        let row = libraryRow("Bridge check")
        XCTAssertTrue(row.waitForExistence(timeout: 10))
        row.press(forDuration: 1.2)
        let beside = app.buttons["Open Beside"].firstMatch
        XCTAssertTrue(beside.waitForExistence(timeout: 5), "no Open Beside")
        beside.tap()
        XCTAssertTrue(app.buttons["window-close-1"].firstMatch.waitForExistence(timeout: 15), "not opened beside")
        XCTAssertTrue(app.webViews.buttons["Storage"].firstMatch.waitForExistence(timeout: 10))
        shot("32 open beside")

        // Another stage parks this one in the rail; a tap brings it back.
        revealLibrary()
        openNewApp()
        let parked = app.buttons["rail-item"].firstMatch
        XCTAssertTrue(parked.waitForExistence(timeout: 10), "nothing in the rail")
        XCTAssertEqual(parked.label, "Theme check")
        shot("33 the rail")
        parked.tap()
        XCTAssertTrue(pageText("accent #").waitForExistence(timeout: 15), "the parked app did not come back")
        XCTAssertTrue(app.buttons["window-close-1"].firstMatch.waitForExistence(timeout: 10), "its window is gone")
    }

    /// The model's app library tools: it finds a saved app (apps_list) and opens
    /// it beside the one on screen (apps_open).
    func testModelOpensASavedAppBeside() throws {
        signInIfNeeded()
        revealLibrary()
        openNewApp()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        send("a tally", in: composer)
        XCTAssertTrue(app.webViews.buttons["+1"].firstMatch.waitForExistence(timeout: 20), "no app")
        waitUntilIdle()
        send("put the saved counter beside it", in: composer)
        let opened = isPad ? app.buttons["window-close-1"].firstMatch : tab(1)
        XCTAssertTrue(opened.waitForExistence(timeout: 30), "the saved app did not open beside")
        waitUntilIdle()
        shot("35 a saved app beside")
        deleteApp("Tally")
    }

    func testSaveAndOpenALayout() throws {
        guard UIDevice.current.userInterfaceIdiom == .pad else { throw XCTSkip("Saving layouts is in the iPad's stage bar.") }
        signInIfNeeded()
        revealLibrary()
        openNewApp()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        send("two windows \(Int(Date().timeIntervalSince1970))", in: composer)
        XCTAssertTrue(app.buttons["window-close-1"].firstMatch.waitForExistence(timeout: 20), "no second window")
        waitUntilIdle()

        app.buttons["Layouts"].firstMatch.tap()
        app.buttons["Save Layout…"].firstMatch.tap()
        let field = app.alerts.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        replaceText(in: field, with: "UI test layout")
        app.alerts.buttons["Save"].firstMatch.tap()
        // Saved before (an earlier run): replace it.
        let replace = app.alerts.buttons["Replace"].firstMatch
        if replace.waitForExistence(timeout: 2) { replace.tap() }

        // Open it from the list, on a new stage.
        app.buttons["Layouts"].firstMatch.tap()
        app.buttons["Layouts…"].firstMatch.tap()
        let row = app.buttons.containing(NSPredicate(format: "label CONTAINS %@", "UI test layout")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 5), "the layout is not in the list")
        shot("36 layouts")
        row.tap()
        XCTAssertTrue(pageText("Listener").waitForExistence(timeout: 15), "the layout did not open")
        XCTAssertTrue(app.buttons["window-close-1"].firstMatch.waitForExistence(timeout: 10), "its window did not open")

        // Delete it again.
        app.buttons["Layouts"].firstMatch.tap()
        app.buttons["Layouts…"].firstMatch.tap()
        XCTAssertTrue(row.waitForExistence(timeout: 5))
        row.swipeLeft()
        app.buttons["Delete"].firstMatch.tap()
        XCTAssertTrue(wait(gone: row), "the layout was not deleted")
        app.buttons["Done"].firstMatch.tap()
        deleteApp("Listener")
    }

    // MARK: helpers

    /// Delete an app this test made, so the library stays as it was.
    private func deleteApp(_ title: String) {
        revealLibrary()
        let row = libraryRow(title)
        if row.waitForExistence(timeout: 5) {
            row.press(forDuration: 1.2)
            // Only tidying up: a menu that did not open is not a failure.
            let delete = app.buttons["Delete"].firstMatch
            if delete.waitForExistence(timeout: 3) { delete.tap() }
        }
    }

    private func tab(_ n: Int) -> XCUIElement { app.buttons["window-tab-\(n)"].firstMatch }

    private func wait(for el: XCUIElement, value: String, timeout: TimeInterval = 10) -> Bool {
        let e = expectation(for: NSPredicate(format: "value == %@", value), evaluatedWith: el)
        return XCTWaiter.wait(for: [e], timeout: timeout) == .completed
    }

    private func wait(for el: XCUIElement, notValue: String, timeout: TimeInterval = 10) -> Bool {
        let e = expectation(for: NSPredicate(format: "value != %@", notValue), evaluatedWith: el)
        return XCTWaiter.wait(for: [e], timeout: timeout) == .completed
    }

    private func wait(gone el: XCUIElement, timeout: TimeInterval = 10) -> Bool {
        let e = expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: el)
        return XCTWaiter.wait(for: [e], timeout: timeout) == .completed
    }
}
