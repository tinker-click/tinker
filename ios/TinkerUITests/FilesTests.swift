import XCTest

/// Stored files and the whole library: finding a file, changing its
/// description, and exporting the library.
///
/// Needs a stored file named "notes.txt" (ios/TestSupport/seed.py adds it).
final class FilesTests: TinkerTestCase {
    func testStoredFiles() throws {
        signInIfNeeded()
        openStoredFiles()
        let search = app.searchFields["Search files"].firstMatch
        XCTAssertTrue(search.waitForExistence(timeout: 10))
        search.tap()
        search.typeText("notes")
        let row = app.descendants(matching: .any)["file-notes.txt"].firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 10), "no notes.txt")
        shot("37 stored files")

        row.press(forDuration: 1.2)
        app.buttons["Edit…"].firstMatch.tap()
        let description = app.descendants(matching: .any)["file-description"].firstMatch
        XCTAssertTrue(description.waitForExistence(timeout: 5))
        let note = "From the UI test \(Int(Date().timeIntervalSince1970))"
        replaceText(in: description, with: note)
        app.navigationBars["Edit File"].buttons["Save"].tap()
        XCTAssertTrue(text(containing: note).waitForExistence(timeout: 10), "the description was not saved")
        // Closing (a phone's active search can stand in for the bar's Done).
        let done = app.navigationBars["Stored Files"].buttons["Done"]
        if done.exists { done.tap() }
    }

    func testExportTheLibrary() throws {
        signInIfNeeded()
        revealAccount()
        app.buttons["Account"].firstMatch.tap()
        app.buttons["Model and settings"].firstMatch.tap()
        let export = app.buttons["Export the whole library…"].firstMatch
        for _ in 0..<6 where !(export.exists && export.isHittable) { app.collectionViews.firstMatch.swipeUp(velocity: .slow) }
        export.tap()
        // The share sheet offers the file.
        let saveToFiles = app.descendants(matching: .any)["Save to Files"].firstMatch
        XCTAssertTrue(saveToFiles.waitForExistence(timeout: 30), "no share sheet for the library")
        shot("38 export the library")
    }

    /// Folders: make one, move a file into it and back, rename it, delete it.
    func testFolders() throws {
        signInIfNeeded()
        openStoredFiles()
        let name = "Reports \(Int.random(in: 100...999))"
        let renamed = name + " old"
        let notes = app.descendants(matching: .any)["file-notes.txt"].firstMatch
        XCTAssertTrue(notes.waitForExistence(timeout: 10), "no notes.txt")

        app.buttons["files-add"].firstMatch.tap()
        app.buttons["New Folder…"].firstMatch.tap()
        let field = app.alerts.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText(name)
        app.alerts.buttons["Create"].firstMatch.tap()
        let folder = app.descendants(matching: .any)["folder-\(name)"].firstMatch
        XCTAssertTrue(folder.waitForExistence(timeout: 10), "the folder was not made")
        shot("46 a new folder")

        // Move notes.txt into it.
        notes.press(forDuration: 1.2)
        app.buttons["Move to…"].firstMatch.tap()
        let target = app.descendants(matching: .any)["tree-\(name)"].firstMatch
        XCTAssertTrue(target.waitForExistence(timeout: 5), "no folder in the tree")
        target.tap()
        app.buttons["move-here"].firstMatch.tap()
        XCTAssertTrue(gone(notes, timeout: 10), "notes.txt is still in the root")
        folder.tap()
        XCTAssertTrue(notes.waitForExistence(timeout: 10), "notes.txt is not in the folder")
        shot("47 a file in a folder")

        // Back to the root.
        notes.press(forDuration: 1.2)
        app.buttons["Move to…"].firstMatch.tap()
        let root = app.descendants(matching: .any)["tree-root"].firstMatch
        XCTAssertTrue(root.waitForExistence(timeout: 5))
        root.tap()
        app.buttons["move-here"].firstMatch.tap()
        XCTAssertTrue(gone(notes, timeout: 10), "notes.txt is still in the folder")
        app.buttons["files-up"].firstMatch.tap()
        XCTAssertTrue(notes.waitForExistence(timeout: 10), "notes.txt did not come back")

        // Rename, then delete.
        folder.press(forDuration: 1.2)
        app.buttons["Rename…"].firstMatch.tap()
        replaceText(in: app.alerts.textFields.firstMatch, with: renamed)
        app.alerts.buttons["Rename"].firstMatch.tap()
        let again = app.descendants(matching: .any)["folder-\(renamed)"].firstMatch
        XCTAssertTrue(again.waitForExistence(timeout: 10), "the folder was not renamed")
        again.press(forDuration: 1.2)
        app.buttons["Delete"].firstMatch.tap()
        XCTAssertTrue(text(containing: "and everything in it").waitForExistence(timeout: 5), "no confirmation")
        app.buttons["Delete"].firstMatch.tap()
        XCTAssertTrue(gone(again, timeout: 10), "the folder was not deleted")
        XCTAssertTrue(notes.exists, "deleting the folder took notes.txt with it")
    }

    /// A stored file goes with the next message as a chip, and the model reads it.
    func testAttachAStoredFile() throws {
        signInIfNeeded()
        // The message box of the stage in front: a new app.
        revealLibrary()
        openNewApp()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        openStoredFiles()
        let notes = app.descendants(matching: .any)["file-notes.txt"].firstMatch
        XCTAssertTrue(notes.waitForExistence(timeout: 10), "no notes.txt")
        notes.press(forDuration: 1.2)
        app.buttons["Attach to Message"].firstMatch.tap()
        let chip = app.descendants(matching: .any)["attachment-notes.txt"].firstMatch
        XCTAssertTrue(chip.waitForExistence(timeout: 10), "no chip for the attached file")
        shot("48 an attached file")
        composer.tap()
        _ = app.keyboards.firstMatch.waitForExistence(timeout: 5)
        send("what is in the attachment", in: composer)
        XCTAssertTrue(text(containing: "The document says: Remember the milk").waitForExistence(timeout: 30),
                      "the model did not get the document")
        XCTAssertTrue(gone(chip, timeout: 5), "the chip stayed after sending")
    }

    private func openStoredFiles() {
        // The Library tab's menu on a phone, My apps' menu on an iPad.
        showLibraryView("Stored Files")
    }
}
