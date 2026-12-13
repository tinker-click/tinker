import SwiftUI

// The second menu the ☰ button opens, beside the commands (the desktop's `#panelmenu`,
// ui/js/composer/menu.js): the latest files (with "more…" opening the folders), your first apps
// and a few public ones, each with its picture. A tap attaches the file or opens the app.

struct PanelMenu: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    let session: StageSession
    /// Called after a pick or a "more" link, to close the menus; `command` is a slash command to run.
    let done: (_ command: String?) -> Void

    @State private var files: [StoredFile] = []
    @State private var folders: [StoredFolder] = []
    @State private var browsing = false
    @State private var folder: Int?
    @State private var inFolder: [StoredFile] = []
    @State private var gallery: [PublicApp] = []
    @State private var loaded = false

    private static let columns = [GridItem(.adaptive(minimum: 96), spacing: 10, alignment: .top)]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 4) {
                if !model.onDevice || !model.apps.isEmpty { filesSection }
                appsSection
                if !model.onDevice { gallerySection }
            }
            .padding(.vertical, 6)
        }
        .frame(maxHeight: 420)
        .themedSurface(RoundedRectangle(cornerRadius: 14))
        .accessibilityIdentifier("panel-menu")
        .task { await load() }
    }

    private func header(_ title: LocalizedStringKey) -> some View {
        Text(title)
            .font(.caption.weight(.semibold))
            .textCase(.uppercase)
            .foregroundStyle(.secondary)
            .padding(.horizontal, 14)
            .padding(.top, 10)
            .padding(.bottom, 2)
    }

    private func note(_ text: LocalizedStringKey) -> some View {
        Text(text).font(.callout).foregroundStyle(.secondary).padding(.horizontal, 14).padding(.vertical, 6)
    }

    private func more(_ title: LocalizedStringKey, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.callout).foregroundStyle(Color.accentColor)
                .padding(.horizontal, 14).padding(.vertical, 6)
        }
        .buttonStyle(.plain)
    }

    // MARK: files

    @ViewBuilder private var filesSection: some View {
        header("Files")
        if !loaded {
            note("Loading…")
        } else if browsing {
            if folder != nil {
                fileRow(icon: "arrow.turn.left.up", title: String(localized: "Up")) { up() }
            }
            ForEach(folders.filter { $0.parent == folder }) { f in
                fileRow(icon: "folder", title: f.name) { open(f.id) }
            }
            ForEach(inFolder) { f in
                fileRow(icon: f.detail, title: f.name) { attach(f) }
            }
            more("Open files…") { done("files") }
        } else if files.isEmpty {
            note("No files yet.")
            more("more…") { browse() }
        } else {
            ForEach(files) { f in
                fileRow(icon: f.detail, title: f.name) { attach(f) }
            }
            more("more…") { browse() }
        }
    }

    private func fileRow(icon: String, title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Label { Text(title).lineLimit(1) } icon: { Image(systemName: icon).foregroundStyle(.secondary) }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 14)
                .padding(.vertical, 6)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    private func attach(_ f: StoredFile) {
        done(nil)
        Task { await session.attachStored(f) }
    }

    private func browse() {
        browsing = true
        open(nil)
    }

    private func open(_ id: Int?) {
        folder = id
        Task {
            let here = id
            let list = (try? await model.call { try await $0.files(in: here) }) ?? []
            if folder == here { inFolder = list.compactMap(StoredFile.init) }
        }
    }

    private func up() {
        open(folders.first { $0.id == folder }?.parent)
    }

    // MARK: apps

    @ViewBuilder private var appsSection: some View {
        header("My apps")
        let apps = Array(model.apps.prefix(4))
        if apps.isEmpty {
            note("No apps yet.")
        } else {
            LazyVGrid(columns: Self.columns, spacing: 10) {
                ForEach(apps) { app in
                    Button {
                        done(nil)
                        workbench.open(app)
                    } label: {
                        VStack(spacing: 4) {
                            AppPicture(title: app.title, image: model.thumbs[app.id], cornerRadius: 8)
                            Text(app.title).font(.caption).lineLimit(1)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 14)
        }
        more("Open My apps…") { done("my-apps") }
    }

    // MARK: gallery

    @ViewBuilder private var gallerySection: some View {
        header("Gallery")
        if !loaded {
            note("Loading…")
        } else if gallery.isEmpty {
            note("Nothing public yet.")
        } else {
            LazyVGrid(columns: Self.columns, spacing: 10) {
                ForEach(gallery) { app in
                    Button {
                        done(nil)
                        workbench.open(app)
                    } label: {
                        PanelGalleryTile(app: app)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 14)
        }
        more("Open Gallery…") { done("discover") }
    }

    private func load() async {
        if !model.onDevice {
            files = ((try? await model.call { try await $0.fileList(query: "", mime: "", tag: "", limit: 7) }) ?? [])
                .compactMap(StoredFile.init)
            folders = (try? await model.call { try await $0.folders() }) ?? []
            var query = PublicQuery()
            query.hideMine = true
            gallery = (try? await model.call { try await $0.publicPage(query, limit: 4) })?.apps ?? []
        }
        loaded = true
    }
}

private struct PanelGalleryTile: View {
    @Environment(AppModel.self) private var model
    let app: PublicApp
    @State private var image: UIImage?

    var body: some View {
        VStack(spacing: 4) {
            AppPicture(title: app.title, image: image, cornerRadius: 8)
            Text(app.title).font(.caption).lineLimit(1)
        }
        .contentShape(Rectangle())
        .task(id: app.thumbRev) { image = await PublicThumbs.image(for: app, model: model) }
    }
}
