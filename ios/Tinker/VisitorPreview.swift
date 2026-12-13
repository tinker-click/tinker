import SwiftUI

/// Publish's Preview as a visitor (the desktop's, ui/js/publish.js): the page as Publish would
/// send it, with the pictures ticked now, running the way the tinker.click site runs a published
/// page: its saved data starts empty, `files` and `folder` see only the page's pictures, and
/// everything else is refused with the site's words. Under it, what the app asked for that the
/// page cannot give, and the errors it reported. Nothing is published; Back returns to the card.
struct VisitorPreviewView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.colorScheme) private var scheme
    let publisher: PublishModel
    @State private var page: (html: String, pictures: String)?
    @State private var error: String?
    @State private var missed: [String: Int] = [:]
    @State private var errors: [String] = []

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                Text("The page as it would be published, with the pictures you ticked. It answers the app as the web page does: saved data starts empty, and what only Tinker can do is refused. Nothing is published.")
                    .font(.subheadline).foregroundStyle(.secondary)
                Group {
                    if let page {
                        let dark = scheme == .dark
                        WidgetWebView(appID: nil, html: page.html,
                                      onError: { errors.append(String($0.prefix(200))) },
                                      theme: model.themes.current?.tokens(dark: dark) ?? [:],
                                      dark: dark,
                                      visitor: .init(pictures: page.pictures, shares: publisher.sharesAnswers,
                                                     onMissed: { missed = $0 }))
                            .accessibilityLabel(Text("The page as a visitor sees it"))
                    } else if let error {
                        ContentUnavailableView("Could not preview the page", systemImage: "exclamationmark.triangle", description: Text(error))
                    } else {
                        ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                }
                .frame(height: 460)
                .clipShape(RoundedRectangle(cornerRadius: 12))
                .overlay(RoundedRectangle(cornerRadius: 12).stroke(.separator))
                if page != nil { report }
            }
            .padding()
        }
        .navigationTitle("As a visitor sees it")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            do { page = try await publisher.visitorPage() } catch { self.error = describe(error) }
        }
    }

    /// The kinds of refused calls, in the desktop's order.
    private static let kinds = ["folders", "fetch", "ask", "files", "computer", "connectors", "devices", "shared", "other"]

    @ViewBuilder private var report: some View {
        VStack(alignment: .leading, spacing: 8) {
            let refused = Self.kinds.filter { (missed[$0] ?? 0) > 0 }
            if refused.isEmpty && errors.isEmpty {
                Text("So far the page gives the app everything it asks for. Try what a visitor would do.")
            }
            if !refused.isEmpty {
                Text("On the web the page cannot give the app:")
                ForEach(refused, id: \.self) { kind in
                    let n = missed[kind] ?? 0
                    HStack(alignment: .firstTextBaseline, spacing: 4) {
                        Text(verbatim: "•")
                        Text(Self.label(kind)).bold()
                        Text(verbatim: "·")
                        if n == 1 { Text("asked once") } else { Text("asked \(n) times") }
                    }
                }
            }
            if let first = errors.first {
                Group {
                    if errors.count == 1 { Text("The app reported an error: \(first)") }
                    else { Text("The app reported \(errors.count) errors. The first: \(first)") }
                }
                .foregroundStyle(.red)
            }
            if publisher.sharesAnswers {
                Text("Answers from visitors are not shown here; on the published page they work as usual.")
                    .foregroundStyle(.secondary)
            }
        }
        .font(.subheadline)
    }

    private static func label(_ kind: String) -> LocalizedStringKey {
        switch kind {
        case "folders": "Files and pictures in shared folders"
        case "fetch": "Web requests (tinker.fetch)"
        case "ask": "The language model (tinker.ask)"
        case "files": "Stored files beyond the pictures the page carries"
        case "computer": "Files and commands on this device"
        case "connectors": "Connectors"
        case "devices": "MIDI, speech, the camera and the microphone"
        case "shared": "Shared data (the app has no tinker-shared block)"
        default: "Other Tinker features"
        }
    }
}
