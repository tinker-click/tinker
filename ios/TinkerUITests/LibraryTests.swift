import XCTest

/// Managing the library: pictures, sharing, versions, renaming, deleting with
/// Undo, Recently Deleted, and Discover (rating and copying someone's app).
///
/// Besides StageTests' setup, the server needs a second account that has made
/// an app titled "Shared Timer" public, and the library some apps titled
/// "Broken counter" (StageTests makes them).
final class LibraryTests: TinkerTestCase {
    func testPicturesSharingAndVersions() throws {
        signInIfNeeded()
        openApp("Counter")
        XCTAssertTrue(app.webViews.buttons["+1"].waitForExistence(timeout: 20))
        sleep(3) // the picture is taken once the app has settled
        shot("10 app with its picture taken")

        appActions("Share")
        app.buttons["Share as a file…"].firstMatch.tap()
        let sheet = app.otherElements["ActivityListView"]
        XCTAssertTrue(sheet.waitForExistence(timeout: 10), "no share sheet")
        shot("11 share sheet")
        sheet.buttons["Close"].firstMatch.tap()

        appActions("Versions…")
        XCTAssertTrue(app.navigationBars.staticTexts["Versions of Counter"].waitForExistence(timeout: 10))
        shot("12 versions")
        // An older version: what it changed, trying it, and making it current.
        // By its label: counting cells would count the library's too.
        let older = app.staticTexts["Version 1"].firstMatch
        XCTAssertTrue(older.waitForExistence(timeout: 5))
        older.tap()
        XCTAssertTrue(app.buttons["Try"].waitForExistence(timeout: 10))
        shot("13 a version's changes")
        app.buttons["Try"].tap()
        XCTAssertTrue(text(containing: "Your app has not changed").waitForExistence(timeout: 10))
        XCTAssertTrue(text(containing: "Every version stays in the list").exists)
        shot("13b trying a version")
        app.buttons["Make version 1 current"].tap()
        XCTAssertTrue(text(containing: "is now the current app").waitForExistence(timeout: 10))
    }

    func testRename() throws {
        signInIfNeeded()
        revealLibrary()
        rename("Counter", to: "Counter Renamed")
        XCTAssertTrue(app.staticTexts["Counter Renamed"].waitForExistence(timeout: 10))
        shot("14 renamed")
        rename("Counter Renamed", to: "Counter")
        XCTAssertTrue(app.staticTexts["Counter"].waitForExistence(timeout: 10))
    }

    func testDeleteUndoAndRestore() throws {
        signInIfNeeded()
        revealLibrary()
        contextMenu(on: "Broken counter")
        shot("15 context menu")
        app.buttons["Delete"].firstMatch.tap()
        XCTAssertTrue(text(containing: "Deleted").waitForExistence(timeout: 10))
        shot("16 deleted, with Undo")
        app.buttons["Undo"].firstMatch.tap()
        XCTAssertTrue(text(containing: "Restored").waitForExistence(timeout: 10))

        // Delete it again, and bring it back from Recently Deleted.
        sleep(3)
        contextMenu(on: "Broken counter")
        app.buttons["Delete"].firstMatch.tap()
        XCTAssertTrue(text(containing: "Deleted").waitForExistence(timeout: 10))
        showLibraryView("Recently Deleted")
        let item = app.staticTexts["Broken counter"].firstMatch
        XCTAssertTrue(item.waitForExistence(timeout: 10))
        shot("17 recently deleted")
        item.press(forDuration: 1.2)
        app.buttons["Restore"].firstMatch.tap()
        XCTAssertTrue(text(containing: "Restored").waitForExistence(timeout: 10))
    }

    func testDiscoverRateAndCopy() throws {
        signInIfNeeded()
        showLibraryView("Discover")
        // A row on a phone, a card in the iPad's Gallery.
        let shared = app.descendants(matching: .any).matching(NSPredicate(
            format: "label == %@ OR identifier == %@", "Shared Timer", "gallery-app-Shared Timer")).firstMatch
        XCTAssertTrue(shared.waitForExistence(timeout: 15), "the shared app is not listed")
        shot("18 discover")
        shared.tap()
        let open = app.buttons["Open a copy"].firstMatch
        XCTAssertTrue(open.waitForExistence(timeout: 10))

        // Rate it.
        let four = app.buttons["4 stars"].firstMatch
        if four.waitForExistence(timeout: 5) {
            four.tap()
            app.buttons["Save rating"].firstMatch.tap()
            XCTAssertTrue(text(containing: "Thanks for rating it").waitForExistence(timeout: 10))
        }
        shot("19 a shared app's page")

        // Open a copy: it joins the library and runs.
        open.tap()
        XCTAssertTrue(app.webViews.buttons["Start"].waitForExistence(timeout: 20))
        shot("20 the copy running")
    }

    // MARK: helpers

    /// A command from the app's menu on the stage (the bar on an iPad, the
    /// floating menu over a full-screen app on a phone).
    private func appActions(_ item: String) {
        var menu = app.buttons["App actions"].firstMatch
        if !menu.waitForExistence(timeout: 5) { menu = app.buttons["Stage actions"].firstMatch }
        XCTAssertTrue(menu.waitForExistence(timeout: 5), "no app menu")
        menu.tap()
        let entry = app.buttons[item].firstMatch
        XCTAssertTrue(entry.waitForExistence(timeout: 5), "no \(item) in the menu")
        entry.tap()
    }

    private func rename(_ title: String, to new: String) {
        contextMenu(on: title)
        app.buttons["Rename…"].firstMatch.tap()
        let field = app.alerts.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: title.count + 5) + new)
        app.alerts.buttons["Rename"].tap()
    }
}
