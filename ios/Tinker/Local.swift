import Foundation
import UIKit

// Tinker without a server (the desktop's `/app-mode local`): the library is a
// SQLite file on the device, the same one a server keeps for each person, and
// the engine answers each call the way the server would (`LocalLibrary`). So
// the client sends the same requests either way, and the rest of the app does
// not need to know. What only a server has (Discover, sharing apps with other
// people, ratings, a model chosen by an administrator) is not offered.

extension APIClient {
    /// A client for the library on this device.
    static func onDevice() throws -> APIClient {
        let folder = URL.applicationSupportDirectory.appending(path: "Library", directoryHint: .isDirectory)
        let file = folder.appending(path: "library.sqlite")
        var client = APIClient(base: URL(string: "tinker-device://library")!)
        client.local = try LocalLibrary.open(path: file.path(percentEncoded: false))
        return client
    }

    var isOnDevice: Bool { local != nil }

    /// A request answered by the library on this device, as the server would.
    func localResponse(_ local: LocalLibrary, _ path: String, method: String, body: Data?,
                       allowMissing: Bool) throws -> (Data, Int) {
        let parts = path.split(separator: "/").map(String.init)
        func json(_ object: Any) throws -> (Data, Int) { (try JSONSerialization.data(withJSONObject: object), 200) }
        do {
            if parts.count == 3, parts[1] == "rpc" {
                let args = body.map { String(decoding: $0, as: UTF8.self) } ?? ""
                return (Data(try local.rpc(method: parts[2], args: args).utf8), 200)
            }
            if parts.count == 4, parts[1] == "files", parts[3] == "data" {
                guard let id = Int64(parts[2]), let data = local.fileData(id: id) else {
                    if allowMissing { return (Data(), 404) }
                    throw APIError.server("The file's data is missing.")
                }
                return (data, 200)
            }
            switch path {
            case "v1/export":
                return (try local.export(), 200)
            case "v1/merge":
                return (Data(local.merge(data: body ?? Data()).utf8), 200)
            case "v1/health":
                return try json(["name": "tenkts-server", "version": "", "protocol": APIError.supportedProtocol,
                                 "auth": [String](), "ratings": false])
            case "v1/auth/me":
                return (try JSONEncoder().encode(AuthUser.onDevice), 200)
            // No account here, so no picture: the initials are shown.
            case "v1/model-login", "v1/clarifier-login", "v1/auth/logout", "v1/errors", "v1/account/avatar":
                return (Data(), 204)
            default:
                throw APIError.server(String(localized: "This needs a Tinker server; the library is on this device."))
            }
        } catch let error as CoreError {
            throw APIError.server(error.message)
        }
    }
}

extension AuthUser {
    /// Whoever uses the library on this device: it is theirs, so they may do everything.
    static let onDevice = AuthUser(id: "device", email: "", name: "", role: .administrator)
}

extension AppModel {
    private static let onDeviceKey = "libraryOnDevice"

    /// The library is on this device, not on a server.
    var onDevice: Bool { client?.isOnDevice ?? false }

    static var choseDevice: Bool { UserDefaults.standard.bool(forKey: onDeviceKey) }

    /// Use Tinker without a server, from the sign-in screen.
    func useOnDevice() async throws {
        let client = try APIClient.onDevice()
        UserDefaults.standard.set(true, forKey: Self.onDeviceKey)
        await opened(client, user: .onDevice)
    }

    /// Back to the sign-in screen, to use a server. The library stays on the
    /// device for when it is chosen again.
    func leaveDevice() {
        UserDefaults.standard.set(false, forKey: Self.onDeviceKey)
    }
}
