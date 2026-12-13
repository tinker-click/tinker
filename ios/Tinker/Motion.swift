import SwiftUI

/// Settings > Reduce motion (the desktop's, ui/theme.js; Android's Motion.kt): System follows
/// iOS's Reduce Motion; On and Off force it. Kept on this device. With it on, the app's own
/// animations stop (the fire stands still, the tutorial skips its moves); apps keep theirs.
enum Motion: String, CaseIterable {
    case system, on, off

    static let key = "motion"

    var label: LocalizedStringKey {
        switch self {
        case .system: "System"
        case .on: "On"
        case .off: "Off"
        }
    }

    /// Motion is reduced now, given iOS's own setting.
    func reduced(system: Bool) -> Bool {
        switch self {
        case .system: system
        case .on: true
        case .off: false
        }
    }
}

extension EnvironmentValues {
    /// Reduce motion as Settings has it (`Motion`): read this, not `accessibilityReduceMotion`.
    @Entry var reduceMotion = false
}

/// Puts Settings' Reduce motion in the environment of a window and, while it is on, takes the
/// animations out of its changes.
private struct MotionSetting: ViewModifier {
    @AppStorage(Motion.key) private var motion = Motion.system
    @Environment(\.accessibilityReduceMotion) private var system

    func body(content: Content) -> some View {
        let reduced = motion.reduced(system: system)
        content
            .environment(\.reduceMotion, reduced)
            .transaction { if reduced { $0.disablesAnimations = true; $0.animation = nil } }
    }
}

extension View {
    /// Settings' Reduce motion for this window (and the sheets it shows, which inherit the environment).
    func motionSetting() -> some View { modifier(MotionSetting()) }
}
