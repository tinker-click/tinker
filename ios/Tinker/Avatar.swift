import CoreText
import PhotosUI
import SwiftUI
import UIKit

// The person's picture: the one they chose (`/v1/account/avatar`), or else the first two letters of
// their name drawn like the wordmark (Anton, the first letter in ink, the second in blue), in a circle.
// It sits in the bottom-left corner of the main screen; a tap opens My account.

extension APIClient {
    /// The person's picture; nil when they have none (204, or 404 from an older server).
    func avatar() async throws -> Data? {
        let (data, status) = try await response("v1/account/avatar", auth: true, allowMissing: true)
        return status == 200 && !data.isEmpty ? data : nil
    }

    /// Keep `data` (a JPEG, PNG or WebP of at most 256 KiB) as the person's picture.
    func setAvatar(_ data: Data, type: String = "image/jpeg") async throws {
        do {
            _ = try await response("v1/account/avatar", method: "PUT", body: data, auth: true, contentType: type)
        } catch APIError.server(let text) {
            // The server says why in `{"error": "..."}`.
            let said = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any]
            throw APIError.server(said?["error"] as? String ?? text)
        }
    }

    /// Forget the person's picture: their initials are shown again.
    func deleteAvatar() async throws {
        _ = try await request("v1/account/avatar", method: "DELETE", auth: true)
    }
}

extension AppModel {
    /// Ask for the person's picture; a failure keeps what is shown.
    func loadAvatar() async {
        guard let client else { return avatar = nil }
        do {
            avatar = try await client.avatar().flatMap { UIImage(data: $0) }
        } catch {
            // Not reachable now: the initials (or the picture already here) stay.
        }
    }

    /// Make `image` the person's picture (a 256-pixel square), then show what the server keeps.
    func setAvatar(_ image: UIImage) async throws {
        guard let data = Avatar.jpeg(image) else {
            throw APIError.server(String(localized: "Could not read the picture."))
        }
        try await call { try await $0.setAvatar(data) }
        await loadAvatar()
    }

    /// Back to the initials.
    func removeAvatar() async throws {
        try await call { try await $0.deleteAvatar() }
        avatar = nil
    }
}

enum Avatar {
    /// The picture sent is a square this many pixels wide.
    static let side: CGFloat = 256
    /// The most bytes the server takes.
    static let maxBytes = 256 * 1024

    /// The first two letters or digits of the name (spaces and punctuation skipped), else of the
    /// email before the @, in capitals; one when there is only one, none when there is nothing.
    static func initials(name: String, email: String) -> String {
        func two(_ text: Substring) -> String { String(text.filter { $0.isLetter || $0.isNumber }.prefix(2)).uppercased() }
        let fromName = two(Substring(name))
        if !fromName.isEmpty { return fromName }
        return two(email.split(separator: "@", maxSplits: 1, omittingEmptySubsequences: false).first ?? "")
    }

    /// The middle square of `image`, 256 by 256 pixels, as a JPEG the server takes (≤ 256 KiB).
    static func jpeg(_ image: UIImage) -> Data? {
        let size = image.size
        guard size.width > 0, size.height > 0 else { return nil }
        let scale = side / min(size.width, size.height)
        let drawn = CGSize(width: size.width * scale, height: size.height * scale)
        let format = UIGraphicsImageRendererFormat.default()
        format.scale = 1
        format.opaque = true
        let square = UIGraphicsImageRenderer(size: CGSize(width: side, height: side), format: format).image { context in
            // A see-through picture on white, not black.
            UIColor.white.setFill()
            context.fill(CGRect(x: 0, y: 0, width: side, height: side))
            image.draw(in: CGRect(x: (side - drawn.width) / 2, y: (side - drawn.height) / 2,
                                  width: drawn.width, height: drawn.height))
        }
        for quality: CGFloat in [0.85, 0.7, 0.55, 0.4] {
            if let data = square.jpegData(compressionQuality: quality), data.count <= maxBytes { return data }
        }
        return nil
    }

    /// Anton, the wordmark's typeface (`Runtime/Anton-Regular.ttf`, which the intro page uses too),
    /// registered the first time it is needed; nil when it cannot be loaded.
    static let anton: String? = {
        let name = "Anton-Regular"
        if UIFont(name: name, size: 12) == nil, let url = Bundle.main.url(forResource: name, withExtension: "ttf") {
            CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
        }
        return UIFont(name: name, size: 12) != nil ? name : nil
    }()

    /// The letters' font: Anton, or a heavy condensed system font without it.
    static func font(_ size: CGFloat) -> Font {
        if let anton { return .custom(anton, fixedSize: size) }
        return .system(size: size, weight: .heavy).width(.condensed)
    }

    static func color(_ hex: UInt32) -> Color {
        Color(red: Double((hex >> 16) & 0xFF) / 255, green: Double((hex >> 8) & 0xFF) / 255, blue: Double(hex & 0xFF) / 255)
    }
}

/// The picture in a circle, or the initials in the wordmark's colours (cream and light blue in dark mode).
struct AvatarView: View {
    let name: String
    let email: String
    var image: UIImage?
    var size: CGFloat = 48
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let dark = scheme == .dark
        let letters = Array(Avatar.initials(name: name, email: email))
        ZStack {
            Circle().fill(Avatar.color(dark ? 0x1A1A20 : 0xF3EFE7))
            if let image {
                Image(uiImage: image).resizable().scaledToFill()
            } else {
                HStack(spacing: 0) {
                    if let first = letters.first {
                        Text(String(first)).foregroundStyle(Avatar.color(dark ? 0xEEE9E2 : 0x121212))
                    }
                    if letters.count > 1 {
                        Text(String(letters[1])).foregroundStyle(Avatar.color(dark ? 0x7590FF : 0x2B4DFF))
                    }
                }
                .font(Avatar.font(size * 0.46))
                .lineLimit(1)
            }
        }
        .frame(width: size, height: size)
        .clipShape(Circle())
        .overlay(Circle().strokeBorder(Color.primary.opacity(0.15), lineWidth: 0.5))
    }
}

/// The signed-in person's avatar in the bottom-left corner of the main screen; a tap opens My account.
/// Out of the way while the keyboard is up. `margin`: the room around it, taken only while it shows;
/// `size`: 48, or 40 on a phone (as on a narrow window of the desktop, `ui/css/avatar.css`).
struct AvatarCorner: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    var margin = EdgeInsets()
    var size: CGFloat = 48
    @State private var keyboard = false

    var body: some View {
        ZStack {
            if let user = model.user, !keyboard,
               model.avatar != nil || !Avatar.initials(name: user.name, email: user.email).isEmpty {
                Button { workbench.commandSheet = .myAccount } label: {
                    AvatarView(name: user.name, email: user.email, image: model.avatar, size: size)
                        .contentShape(Circle())
                }
                .buttonStyle(.plain)
                .hoverEffect(.lift)
                .accessibilityLabel("My account")
                .accessibilityIdentifier("avatar")
                // What waits in the inbox, counted over the circle's top-right edge.
                .overlay(alignment: .topTrailing) { InboxBadge() }
                .padding(margin)
                .transition(.opacity)
            }
        }
        .animation(.easeInOut(duration: 0.2), value: keyboard)
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in keyboard = true }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in keyboard = false }
    }
}

/// The picture on the create-account card and in My account: the round preview, and Add / Change / Remove.
struct AvatarPicker: View {
    let name: String
    let email: String
    let image: UIImage?
    var size: CGFloat = 56
    let picked: (UIImage?) -> Void
    @State private var item: PhotosPickerItem?
    @State private var unreadable = false

    var body: some View {
        HStack(spacing: 14) {
            AvatarView(name: name, email: email, image: image, size: size)
            VStack(alignment: .leading, spacing: 4) {
                PhotosPicker(selection: $item, matching: .images) {
                    Text(image == nil ? "Add picture" : "Change picture")
                }
                .accessibilityIdentifier("avatar-pick")
                if image != nil {
                    Button("Remove picture", role: .destructive) { picked(nil) }
                        .accessibilityIdentifier("avatar-remove")
                }
                if unreadable {
                    Text("Could not read the picture.").font(.caption).foregroundStyle(.red)
                }
            }
            .font(.callout)
            // Each its own button, also in a List row.
            .buttonStyle(.borderless)
            Spacer(minLength: 0)
        }
        .onChange(of: item) { _, chosen in
            guard let chosen else { return }
            item = nil
            Task {
                if let data = try? await chosen.loadTransferable(type: Data.self), let image = UIImage(data: data) {
                    unreadable = false
                    picked(image)
                } else {
                    unreadable = true
                }
            }
        }
    }
}
