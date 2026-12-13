import SwiftUI

// "Send feedback…" (the desktop's Help menu): a few stars and some words about
// the app, sent to the server (`POST /v1/feedback`, which also takes it from
// someone signed out). Settings opens it; it needs a server.

extension APIClient {
    /// `stars` is 1 to 5, or 0 when none were picked.
    func sendFeedback(stars: Int, message: String, version: String, os: String) async throws {
        let body = try json(["stars": stars, "message": message, "app_version": version, "os": os])
        _ = try await request("v1/feedback", method: "POST", body: body, auth: !token.isEmpty)
    }
}

struct FeedbackView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var stars = 0
    @State private var message = ""
    @State private var sending = false
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                Group {
                    Section {
                        HStack(spacing: 6) {
                            ForEach(1...5, id: \.self) { n in
                                Button { stars = n } label: {
                                    Image(systemName: n <= stars ? "star.fill" : "star")
                                        .font(.title2)
                                        .foregroundStyle(.orange)
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel("\(n) stars")
                                .accessibilityAddTraits(n == stars ? .isSelected : [])
                            }
                        }
                        .frame(maxWidth: .infinity)
                    } header: {
                        Text("How would you rate this app?")
                    }
                    Section {
                        TextEditor(text: $message)
                            .frame(minHeight: 160)
                            .accessibilityIdentifier("feedback-text")
                    } footer: {
                        Text("Let us know what you think of this app, the good points the bad points and any suggestions you can think of. Thanks!")
                    }
                    if let error {
                        Section { Text(error).foregroundStyle(.red) }
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .navigationTitle("Send feedback")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() }.disabled(sending) }
                ToolbarItem(placement: .confirmationAction) {
                    Button(sending ? "Sending…" : "Send") { send() }
                        .disabled(sending || (stars == 0 && message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty))
                }
            }
        }
    }

    private func send() {
        sending = true
        error = nil
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
        let os = "\(UIDevice.current.systemName) \(UIDevice.current.systemVersion) (\(UIDevice.current.model))"
        Task {
            do {
                try await app.call { try await $0.sendFeedback(stars: stars, message: message, version: version, os: os) }
                app.show(String(localized: "Thank you for your feedback!"))
                dismiss()
            } catch {
                self.error = describe(error)
                sending = false
            }
        }
    }
}
