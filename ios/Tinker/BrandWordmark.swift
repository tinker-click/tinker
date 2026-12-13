import SwiftUI

/// The tinker.click wordmark: TINKER in ink and a smaller CLICK in blue, cream and light
/// blue in dark mode (the desktop's colours, ui/css/layout.css). The two words are vector
/// images made by scripts/brand-wordmark.py --ios.
struct BrandWordmark: View {
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let dark = scheme == .dark
        ZStack {
            Image("WordmarkTinker").resizable().scaledToFit()
                .foregroundStyle(dark ? Color(red: 0xEE / 255, green: 0xE9 / 255, blue: 0xE2 / 255)
                                      : Color(red: 0x12 / 255, green: 0x12 / 255, blue: 0x12 / 255))
            Image("WordmarkClick").resizable().scaledToFit()
                .foregroundStyle(dark ? Color(red: 0x75 / 255, green: 0x90 / 255, blue: 0xFF / 255)
                                      : Color(red: 0x2B / 255, green: 0x4D / 255, blue: 0xFF / 255))
        }
        .aspectRatio(6783.0 / 1766.0, contentMode: .fit)
        .accessibilityElement()
        .accessibilityLabel("Tinker")
    }
}
