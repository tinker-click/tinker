import SwiftUI

// A comments button on each Discover app that shows everything people said about it
// (the desktop's, ui/js/commands/discover.js `comments`), without opening the app's page.

/// The speech bubble on a gallery tile or row; it opens the app's comments.
struct CommentsButton: View {
    @Environment(AppModel.self) private var model
    let app: PublicApp
    @State private var showing = false

    var body: some View {
        if model.ratingsOn {
            Button { showing = true } label: {
                Image(systemName: "bubble.left")
                    .font(.body)
                    .frame(width: 34, height: 34)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .accessibilityLabel("Show comments")
            .accessibilityIdentifier("comments-\(app.title)")
            .sheet(isPresented: $showing) { CommentsSheet(app: app).themedApp().environment(model) }
        }
    }
}

/// Every comment left on one app, with its average.
struct CommentsSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let app: PublicApp
    @State private var ratings: [AppRating]?
    @State private var error: String?

    /// The ratings that came with words.
    private var said: [AppRating] { (ratings ?? []).filter { !$0.comment.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty } }

    var body: some View {
        NavigationStack {
            List {
                Group {
                    if app.ratings > 0 {
                        Section {
                            HStack(spacing: 6) {
                                Stars(value: app.rating, size: 14)
                                Text("\(app.rating.formatted(.number.precision(.fractionLength(1)))) (\(app.ratings))")
                                    .font(.subheadline).foregroundStyle(.secondary)
                            }
                        }
                    }
                    ForEach(said, id: \.self) { r in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack {
                                Text(r.mine ? "You" : r.userName).font(.subheadline.weight(.semibold))
                                Stars(value: Double(r.stars), size: 11)
                                Spacer()
                                Text(Date(timeIntervalSince1970: TimeInterval(r.updated)).formatted(.relative(presentation: .named)))
                                    .font(.caption).foregroundStyle(.secondary)
                            }
                            Text(r.comment).font(.callout)
                        }
                        .padding(.vertical, 2)
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .overlay {
                if let error {
                    ContentUnavailableView("Could not load the comments", systemImage: "exclamationmark.triangle", description: Text(error))
                } else if ratings == nil {
                    ProgressView()
                } else if said.isEmpty {
                    ContentUnavailableView("No comments yet.", systemImage: "bubble.left")
                }
            }
            .navigationTitle(app.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
        .task {
            do { ratings = try await model.call { try await $0.ratings(owner: app.owner, id: app.appId) } }
            catch { self.error = describe(error) }
        }
    }
}
