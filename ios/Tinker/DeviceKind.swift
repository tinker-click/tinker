import UIKit

/// What kind of screen Tinker is on, for the few things that depend on it rather than on the
/// window's size class (the layout itself follows the size class, MainView.swift).
///
/// A foldable iPhone (iPhone Duo) is a phone when closed and has an almost square screen about
/// the size of a small iPad when opened, so "iPad or iPhone" is not enough: it counts as a large
/// screen while it is open, and the model is told so.
@MainActor
enum DeviceKind {
    static var isPad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    /// An iPad, or an iPhone open on an iPad-sized screen. Every other iPhone is narrower than
    /// 600 points on its short side, even the largest.
    static var largeScreen: Bool {
        if isPad { return true }
        return UIApplication.shared.connectedScenes.contains { scene in
            guard let screen = (scene as? UIWindowScene)?.screen,
                  scene.activationState != .unattached else { return false }
            return min(screen.bounds.width, screen.bounds.height) >= 600
        }
    }

    /// The device as the model's prompt names it (`# Environment`).
    static var promptName: String {
        if isPad { return "iPad" }
        if largeScreen { return "iPhone, unfolded (an almost square screen about the size of a small iPad; folded, it is a narrow phone screen, so the layout must adapt to both)" }
        return "iPhone"
    }
}
