import XCTest

/// Connectors (/connectors): adding an MCP server by its address and token, its tools, the model
/// calling one (after asking), and /databases.
///
/// Needs the stand-in model's small MCP server (POST /mcp on the model's port, token "mcp-test"),
/// and a stand-in model that calls `notes_search` when asked to "search the notes".
final class ConnectorsTests: TinkerTestCase {
    func testAnMcpServerIsAddedAndTheModelUsesIt() throws {
        let composer = newStage()
        send("/connectors", in: composer)
        XCTAssertTrue(app.navigationBars["Connectors"].waitForExistence(timeout: 10), "no /connectors")
        XCTAssertTrue(app.staticTexts["App library"].exists)
        removeNotesServers() // one a run that stopped half way left behind
        app.buttons["add-mcp"].firstMatch.tap()

        // A wrong token is refused, with the server's words.
        let name = app.textFields["mcp-name"].firstMatch
        XCTAssertTrue(name.waitForExistence(timeout: 10))
        name.tap()
        name.typeText("Notes")
        let url = app.textFields["mcp-url"].firstMatch
        url.tap()
        url.typeText(serverURL)
        let token = app.secureTextFields["mcp-token"].firstMatch
        token.tap()
        token.typeText("wrong")
        app.buttons["mcp-add"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["mcp-error"].waitForExistence(timeout: 15), "a wrong token was accepted")
        shot("60 an MCP server refused")

        // The right one: it connects and lists its tools.
        token.tap()
        token.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 5) + "mcp-test")
        app.buttons["mcp-add"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["Notes"].waitForExistence(timeout: 15), "the server was not added")
        XCTAssertTrue(text(containing: "Connected, 2 tools").waitForExistence(timeout: 10))
        shot("61 an MCP server added")
        app.navigationBars["Connectors"].buttons["Done"].firstMatch.tap()

        // The model uses one of its tools, after asking.
        send("search the notes for milk", in: composer)
        XCTAssertTrue(app.staticTexts["Search the notes"].firstMatch.waitForExistence(timeout: 30), "no question before the tool ran")
        shot("62 asking before a connector tool")
        app.buttons["Allow once"].firstMatch.tap()
        XCTAssertTrue(text(containing: "Here it is").waitForExistence(timeout: 30), "the model's answer did not come")

        // Its tools are listed on its page, and it can be taken away again.
        send("/connectors", in: composer)
        let row = app.staticTexts["Notes"].firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 10))
        row.tap()
        XCTAssertTrue(app.staticTexts["Search the notes"].waitForExistence(timeout: 10), "the server's tools are not listed")
        app.buttons["Remove this server"].firstMatch.tap()
        XCTAssertTrue(gone(app.staticTexts["Notes"].firstMatch, timeout: 10), "the server is still listed")
        shot("64 an MCP server removed")
    }

    func testDatabasesIsAScreenOfItsOwn() throws {
        let composer = newStage()
        send("/databases", in: composer)
        XCTAssertTrue(app.navigationBars["Databases"].waitForExistence(timeout: 10), "no /databases")
        XCTAssertTrue(app.staticTexts["No databases yet"].waitForExistence(timeout: 10))
        shot("63 databases")
    }

    /// The model makes a database from a stored CSV file (`convert_datafile_to_db`, which asks
    /// every time) and `database_exists` then finds it; /databases lists it, and it is deleted.
    /// (The stand-in model does this when asked to "make a database from <name>".)
    func testTheModelMakesADatabaseFromAStoredFile() throws {
        let word = "stock\(Int(Date().timeIntervalSince1970) % 100_000)"
        let composer = newStage()
        send("make a database from \(word)", in: composer)
        XCTAssertTrue(app.staticTexts["Create a database"].firstMatch.waitForExistence(timeout: 30), "no question before making the database")
        shot("65 asking before making a database")
        app.buttons["Allow once"].firstMatch.tap()
        XCTAssertTrue(text(containing: "Database \(word) exists: true").waitForExistence(timeout: 30), "database_exists did not find the new database")

        send("/databases", in: composer)
        let row = app.staticTexts[word].firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 10), "/databases does not list the new database")
        XCTAssertTrue(text(containing: "\(word): 2 rows").exists, "the table was not made from the file")
        shot("66 the model's database")
        row.swipeLeft()
        app.buttons["Delete"].firstMatch.tap()
        // The confirmation: an action sheet on a phone, a popover on an iPad.
        XCTAssertTrue(app.staticTexts["Delete the database “\(word)”?"].firstMatch.waitForExistence(timeout: 10), "no confirmation")
        let deletes = app.buttons.matching(identifier: "Delete")
        deletes.element(boundBy: deletes.count - 1).tap()
        XCTAssertTrue(gone(row, timeout: 10), "the database is still listed")
    }

    /// The SQLite connector set up with a file of its own, then the vault given a password and
    /// back to the keychain: the connector stays readable all along.
    func testASqliteConnectorAndTheVault() throws {
        let composer = newStage()
        send("/connectors", in: composer)
        XCTAssertTrue(app.navigationBars["Connectors"].waitForExistence(timeout: 10), "no /connectors")
        let row = app.buttons["connector-sqlite"].firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 10), "no SQLite connector")
        row.tap()
        let paths = app.textFields["connector-field-paths"].firstMatch
        XCTAssertTrue(paths.waitForExistence(timeout: 10))
        replaceText(in: paths, with: "uitest.sqlite")
        app.switches["Create missing files"].firstMatch.tap()
        app.buttons["connector-save"].firstMatch.tap()
        XCTAssertTrue(text(containing: "Saved").waitForExistence(timeout: 15), "the settings were not saved")
        shot("65 the SQLite connector")
        app.buttons["Test the connection"].firstMatch.tap()
        XCTAssertTrue(text(containing: "uitest.sqlite").waitForExistence(timeout: 15), "the test did not open the file")
        app.navigationBars.buttons["Connectors"].firstMatch.tap()
        XCTAssertTrue(text(containing: "On").waitForExistence(timeout: 10))
        app.buttons["Done"].firstMatch.tap()

        // A password, then back to the keychain.
        send("/security", in: composer)
        let new = app.secureTextFields["vault-new-password"].firstMatch
        XCTAssertTrue(new.waitForExistence(timeout: 10), "no /security")
        new.tap()
        new.typeText("correct horse")
        let again = app.secureTextFields["vault-new-password-again"].firstMatch
        again.tap()
        again.typeText("correct horse")
        app.buttons["vault-set-password"].firstMatch.tap()
        XCTAssertTrue(text(containing: "A password").waitForExistence(timeout: 20), "the password was not set")
        shot("66 the vault with a password")
        let current = app.secureTextFields["Current password"].firstMatch
        current.tap()
        current.typeText("correct horse")
        app.buttons["Remove the password"].firstMatch.tap()
        XCTAssertTrue(text(containing: "This device's keychain").waitForExistence(timeout: 20), "the password was not removed")
        app.buttons["Done"].firstMatch.tap()

        // The connector still opens, and is forgotten again.
        send("/connectors", in: composer)
        app.buttons["connector-sqlite"].firstMatch.tap()
        XCTAssertTrue(app.textFields["connector-field-paths"].firstMatch.waitForExistence(timeout: 10))
        XCTAssertEqual(app.textFields["connector-field-paths"].firstMatch.value as? String, "uitest.sqlite", "the settings were lost")
        app.buttons["Forget these settings"].firstMatch.tap()
        XCTAssertTrue(text(containing: "Not set up").waitForExistence(timeout: 10))
    }

    // MARK: helpers

    /// The stand-in model's address without `/v1`, with the MCP server's path.
    private var serverURL: String {
        (env["TINKER_MODEL_URL"] ?? "http://127.0.0.1:8799/v1").replacingOccurrences(of: "/v1", with: "") + "/mcp"
    }

    /// Remove the servers named Notes (what an earlier run left).
    private func removeNotesServers() {
        while app.staticTexts["Notes"].firstMatch.waitForExistence(timeout: 2) {
            app.staticTexts["Notes"].firstMatch.tap()
            app.buttons["Remove this server"].firstMatch.tap()
            sleep(1)
        }
    }

    private func newStage() -> XCUIElement {
        signInIfNeeded()
        openNewApp()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10), "no message box")
        return composer
    }
}
