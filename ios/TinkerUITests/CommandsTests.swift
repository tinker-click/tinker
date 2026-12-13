import XCTest

/// Slash commands in the message box: the list as you type, commands with and
/// without words after them, and the flags a request can carry (/r, /w, /scholar).
///
/// Needs the saved "Counter" app, and a stand-in model that answers a request
/// offered `set_citations` (the Scholar guide) with a page titled "Rome" that
/// cites "Ab Urbe Condita", and one offered `render_openui` (`/open-ui`) with an
/// OpenUI app that says "Hello from OpenUI".
final class CommandsTests: TinkerTestCase {
    func testTheCommandList() throws {
        let composer = newStage()
        composer.tap()
        composer.typeText("/")
        // A bare "/": the grouped menu, Most useful first (as on the desktop).
        let menuList = app.descendants(matching: .any)["command-menu"].firstMatch
        XCTAssertTrue(menuList.waitForExistence(timeout: 10), "no command menu")
        XCTAssertTrue(command("/my-apps").exists && command("/new").exists, "Most useful is not first")
        XCTAssertLessThan(command("/my-apps").frame.minY, command("/new").frame.minY)
        shot("50 the command menu")
        // More letters: the flat list of the names that start with them.
        composer.typeText("sett")
        XCTAssertTrue(command("/settings").waitForExistence(timeout: 5))
        XCTAssertTrue(gone(command("/new")), "the list did not narrow")
        XCTAssertFalse(menuList.exists)
        command("/settings").tap()
        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 10), "/settings did not open Settings")
        app.navigationBars["Settings"].buttons["Done"].firstMatch.tap()

        // The menu button beside the message box shows the same list, and puts it away.
        let menu = app.buttons["Commands"].firstMatch
        XCTAssertTrue(menu.waitForExistence(timeout: 5), "no menu button")
        menu.tap()
        XCTAssertTrue(command("/new").waitForExistence(timeout: 5), "the menu button showed no list")
        shot("56 the menu button")
        menu.tap()
        XCTAssertTrue(gone(command("/new"), timeout: 5), "the list stayed")

        // A request being written stays in the box while a command runs from the menu.
        composer.tap()
        composer.typeText("a timer")
        menu.tap()
        XCTAssertTrue(command("/help").waitForExistence(timeout: 5))
        command("/help").tap()
        XCTAssertTrue(app.navigationBars["Commands"].waitForExistence(timeout: 10), "/help from the menu did not run")
        app.navigationBars["Commands"].buttons["Done"].firstMatch.tap()
        XCTAssertEqual(composer.value as? String, "a timer", "the request being written was lost")
        replaceText(in: composer, with: "")

        // Typed in full, with the words after it.
        send("/theme Nowhere", in: composer)
        XCTAssertTrue(text(containing: "There is no theme called Nowhere").waitForExistence(timeout: 10), "/theme did not answer")

        send("/help", in: composer)
        let help = app.navigationBars["Commands"].waitForExistence(timeout: 10)
        if !help { print("NO-HELP\n" + app.debugDescription) }
        XCTAssertTrue(help, "no /help")
        shot("51 help")
        app.navigationBars["Commands"].buttons["Done"].firstMatch.tap()

        send("/nonsense", in: composer)
        XCTAssertTrue(text(containing: "There is no command /nonsense").waitForExistence(timeout: 10))
    }

    /// The commands that came with the desktop's newer ones: each opens its screen, the old
    /// name of the HTML export still works, and the desktop widget is said to be desktop only.
    func testTheNewerCommands() throws {
        let composer = newStage()
        for (name, title) in [("/allowed-domains", "Allowed domains"), ("/classification-login", "Classification login"),
                              ("/security", "Security"), ("/privacy-log", "Privacy log"), ("/prompt-test", "Prompt test")] {
            send(name, in: composer)
            XCTAssertTrue(app.navigationBars[title].waitForExistence(timeout: 10), "\(name) did not open \(title)")
            shot("57 \(name)")
            // A page of Settings goes back to Settings first; then Done closes it (or the sheet).
            let back = app.navigationBars[title].buttons["Settings"].firstMatch
            if back.exists { back.tap() }
            let done = app.buttons["Done"].firstMatch
            XCTAssertTrue(done.waitForExistence(timeout: 5), "no Done after \(name)")
            done.tap()
            XCTAssertTrue(gone(app.navigationBars[title], timeout: 5), "\(title) stayed open")
        }
        // /status names the classification model in use, as the desktop's status card.
        send("/status", in: composer)
        XCTAssertTrue(app.navigationBars["Status"].waitForExistence(timeout: 10), "no /status")
        XCTAssertTrue(text(containing: "Classification model").waitForExistence(timeout: 5), "/status does not name the classification model")
        shot("58 status")
        app.buttons["Done"].firstMatch.tap()
        send("/export-as-widget", in: composer)
        XCTAssertTrue(text(containing: "is not available on iPhone and iPad").waitForExistence(timeout: 10), "the desktop widget was offered")
        send("/art", in: composer)
        XCTAssertTrue(app.navigationBars["Theme"].waitForExistence(timeout: 10), "/art did not open the theme")
        app.navigationBars["Theme"].buttons["Settings"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Done"].firstMatch.waitForExistence(timeout: 5))
        app.buttons["Done"].firstMatch.tap()
    }

    func testScholarCitesItsSources() throws {
        let composer = newStage()
        send("history of Rome /scholar", in: composer)
        XCTAssertTrue(pageText("Founded in 753 BC").waitForExistence(timeout: 30), "no Scholar answer")
        waitUntilIdle()
        send("/citations", in: composer)
        XCTAssertTrue(text(containing: "Ab Urbe Condita").waitForExistence(timeout: 15), "the source was not kept with the app")
        shot("52 citations")
        app.buttons["Done"].firstMatch.tap()
        send("/app-delete", in: composer)
        XCTAssertTrue(text(containing: "Deleted").waitForExistence(timeout: 10))
    }

    func testOfficeBuildsAnOpenUIApp() throws {
        let composer = newStage()
        send("a board for my notes /open-ui", in: composer)
        // The page carries an openui-lang program; the renderer in the web view draws it.
        XCTAssertTrue(pageText("Hello from OpenUI").waitForExistence(timeout: 30), "the OpenUI app was not drawn")
        shot("54 an OpenUI app")
        waitUntilIdle()
        send("/app-delete", in: composer)
        XCTAssertTrue(text(containing: "Deleted").waitForExistence(timeout: 10))
    }

    func testAWindowBesideFromARequest() throws {
        let composer = newStage()
        send("a tally /r", in: composer)
        XCTAssertTrue(app.webViews.buttons["+1"].firstMatch.waitForExistence(timeout: 30), "/r did not build the app")
        waitUntilIdle()
        send("counter /w", in: composer)
        let window = isPad ? app.buttons["window-close-1"].firstMatch : app.buttons["window-tab-1"].firstMatch
        XCTAssertTrue(window.waitForExistence(timeout: 30), "/w did not open the saved app beside")
        shot("53 a window from /w")
        send("/cw", in: composer)
        XCTAssertTrue(gone(window, timeout: 10), "/cw did not close the window")
        send("/app-delete", in: composer)
        XCTAssertTrue(text(containing: "Deleted").waitForExistence(timeout: 10))
    }

    // MARK: helpers

    private func newStage() -> XCUIElement {
        signInIfNeeded()
        revealLibrary()
        openNewApp()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        return composer
    }

    private func command(_ name: String) -> XCUIElement { app.descendants(matching: .any)["command-\(name)"].firstMatch }
}
