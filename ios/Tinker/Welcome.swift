import SwiftUI

/// The welcome tour (the desktop's /welcome, ui/js/onboarding.js): sample apps
/// made earlier and shipped with Tinker (src-tauri/samples, copied to Samples/),
/// which open on an empty stage even before a model is set up.
struct Sample: Identifiable, Hashable {
    let id: String
    let icon: String
    let title: String
    /// What the chip says.
    let chip: String
    /// The request it answers, as if typed.
    let prompt: String
    /// A change worth asking for next.
    let refine: String

    static let all = [
        Sample(id: "fireworks", icon: "🎆", title: "Fireworks", chip: String(localized: "Fireworks over a city"),
               prompt: "fireworks over a city at night", refine: String(localized: "make the fireworks heart-shaped")),
        Sample(id: "cat-catch", icon: "🐟", title: "Cat Catch", chip: String(localized: "A cat-and-fish game"),
               prompt: "a game where a cat catches falling fish", refine: String(localized: "add a power-up that slows time")),
        Sample(id: "loan", icon: "📈", title: "Loan Calculator", chip: String(localized: "Loan calculator"),
               prompt: "a loan calculator with a chart", refine: String(localized: "add extra monthly payments")),
        Sample(id: "split", icon: "🧾", title: "Dinner Bill Splitter", chip: String(localized: "Split a dinner bill"),
               prompt: "a dinner bill splitter with tip", refine: String(localized: "add a button to round up the tip")),
    ]

    var html: String? {
        Bundle.main.url(forResource: id, withExtension: "html").flatMap { try? String(contentsOf: $0, encoding: .utf8) }
    }
}

enum Welcome {
    /// Shown until the person sends a request of their own or skips it.
    static var done: Bool {
        get { UserDefaults.standard.bool(forKey: "welcomed") }
        set {
            UserDefaults.standard.set(newValue, forKey: "welcomed")
            if !newValue { IntroView.seen = false } // /welcome starts from the intro again
        }
    }
}

/// The samples as chips under the greeting on an empty stage.
struct SampleChips: View {
    let session: StageSession
    let skip: () -> Void
    /// The animated tutorial (Tutorial.swift), the desktop's "How it works" chip.
    @State private var tutorial = false
    /// The intro animation (Intro.swift): once, on the very first start, and again after /welcome.
    @State private var intro = !IntroView.seen

    var body: some View {
        VStack(spacing: 14) {
            Text("See what it makes:").font(.subheadline).foregroundStyle(.secondary)
            FlowChips(samples: Sample.all, tutorial: { tutorial = true }) { session.openSample($0) }
            Button("Skip intro", action: skip).font(.footnote).foregroundStyle(.secondary)
        }
        .fullScreenCover(isPresented: $tutorial) { TutorialView() }
        .fullScreenCover(isPresented: $intro) {
            IntroView { pick in
                IntroView.seen = true
                intro = false
                switch pick {
                case .tour: DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { tutorial = true }
                case .skip: skip()
                }
            }
        }
    }

    private struct FlowChips: View {
        let samples: [Sample]
        let tutorial: () -> Void
        let open: (Sample) -> Void

        var body: some View {
            ViewThatFits {
                HStack(spacing: 8) { chips }
                VStack(spacing: 8) { chips }
            }
        }

        @ViewBuilder private var chips: some View {
            Button(action: tutorial) {
                Text("🎓 \(String(localized: "How it works"))")
                    .font(.callout)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 9)
                    .themedSurface(Capsule())
            }
            .buttonStyle(.plain)
            .hoverEffect()
            .accessibilityIdentifier("sample-tutorial")
            ForEach(samples) { s in
                Button { open(s) } label: {
                    Text("\(s.icon) \(s.chip)")
                        .font(.callout)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 9)
                        .themedSurface(Capsule())
                }
                .buttonStyle(.plain)
                .hoverEffect()
                .accessibilityIdentifier("sample-\(s.id)")
            }
        }
    }
}
