import SwiftUI
import UIKit

// The Share menu of a saved app and the screens behind it, as the desktop's: make it
// public in Discover (choosing its gallery category), publish it as a web page at
// tinker.click/<handle>/<name>, the list of what you have published, and sending an
// app to someone on the server with the inbox of what people sent you. All of it
// needs a server; the pages are built by `tinker_core::publish` (`publish*` in the ffi).

/// What the Share menu opened.
enum SharingSheet: Identifiable {
    case makePublic(AppSummary)
    case publish(AppSummary)
    case send(AppSummary)
    /// Send to… with "Share its data too" ticked (from Who has its data…).
    case sendWithData(AppSummary)
    case people(AppSummary)
    case email(AppSummary)
    case published
    case inbox

    var id: String {
        switch self {
        case .makePublic(let app): "public-\(app.id)"
        case .publish(let app): "publish-\(app.id)"
        case .send(let app): "send-\(app.id)"
        case .sendWithData(let app): "send-data-\(app.id)"
        case .people(let app): "people-\(app.id)"
        case .email(let app): "email-\(app.id)"
        case .published: "published"
        case .inbox: "inbox"
        }
    }
}

// MARK: the menu

/// Share this app: as a file, with the other people on the server, on the web, to a person.
struct ShareMenuItems: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    let app: AppSummary

    var body: some View {
        Button { workbench.export(app) } label: { Label("Share as a file…", systemImage: "doc") }
        Button { workbench.sharing = .email(app) } label: { Label("Send by email…", systemImage: "envelope") }
        if !model.onDevice {
            Divider()
            if app.isPublic {
                Button { workbench.publishing = app } label: { Label("Make private…", systemImage: "lock") }
            } else if model.config.role.createsApps {
                Button { workbench.sharing = .makePublic(app) } label: { Label("Make public…", systemImage: "globe") }
            }
            Button { workbench.sharing = .publish(app) } label: { Label("Publish as a web page…", systemImage: "safari") }
            if model.config.role.createsApps {
                Button { workbench.askInteractive(app) } label: { Label("Make this app interactive…", systemImage: "bubble.left.and.bubble.right") }
            }
            Button { workbench.sharing = .published } label: { Label("My published apps", systemImage: "list.bullet.rectangle") }
            if model.config.role.createsApps {
                Divider()
                Button { workbench.sharing = .send(app) } label: { Label("Send to…", systemImage: "paperplane") }
                Button { workbench.sharing = .people(app) } label: { Label("Who has its data…", systemImage: "person.2") }
                Button { workbench.groupSheet = .shareApp(app) } label: { Label("Share this app with a group…", systemImage: "person.3") }
                Button { workbench.sharing = .inbox } label: { Label("View Inbox", systemImage: "tray") }
            }
        }
    }
}

extension Workbench {
    /// Open `app` on the stage with a request for shared data (a tinker-shared block) in its
    /// message box, for the owner to send as it is or change first: an app without one keeps its
    /// data on the device, so its published page takes nothing from visitors (the desktop's
    /// /app-make-interactive).
    func askInteractive(_ app: AppSummary) {
        sharing = nil
        open(app)
        session(for: .app(app.id)).draft = String(localized: "Make this app interactive on the web: when I publish it, the people who open the page should see its data live and be able to send their own (sign-ups, answers, bookings, whatever fits this app). What only I should change stays mine. Use shared data (a tinker-shared block).")
        model.show(String(localized: "The request is in the message box: change it if you like, then send it."))
    }
}

/// The Share sheets, attached with the library's (`LibraryChrome`).
struct SharingChrome: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench

    func body(content: Content) -> some View {
        @Bindable var workbench = workbench
        content
            .sheet(item: $workbench.sharing) { sheet in
                Group {
                    switch sheet {
                    case .makePublic(let app): MakePublicSheet(app: app)
                    case .publish(let app): PublishSheet(app: app)
                    case .send(let app): SendAppSheet(app: app)
                    case .sendWithData(let app): SendAppSheet(app: app, share: true)
                    case .people(let app): PeopleSheet(app: app)
                    case .email(let app): EmailAppSheet(app: app)
                    case .published: PublishedAppsView()
                    case .inbox: InboxView()
                    }
                }
                .themedApp()
                .environment(model)
                .environment(workbench)
            }
    }
}

// MARK: making it public

/// The category picker of the desktop's confirm card: the app as the gallery will show it, and
/// the category it goes under (picked before it can be made public).
struct MakePublicSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let app: AppSummary
    @State private var category: String?
    @State private var prompts = false
    /// What the gallery says about it: its first request until the one it was given before arrives.
    @State private var about: String
    @State private var working = false

    init(app: AppSummary) {
        self.app = app
        _category = State(initialValue: app.category)
        _about = State(initialValue: app.prompt.components(separatedBy: " → ").first?.trimmingCharacters(in: .whitespaces) ?? "")
    }

    var body: some View {
        NavigationStack {
            List {
                Group {
                    Section {
                        HStack(spacing: 12) {
                            AppPicture(title: app.title, image: model.thumbs[app.id], cornerRadius: 8).frame(width: 96)
                            VStack(alignment: .leading, spacing: 4) {
                                Text(app.title).font(.headline).lineLimit(2)
                                Text(category.map(Category.name) ?? String(localized: "No category yet"))
                                    .font(.caption).foregroundStyle(category == nil ? .secondary : Color.accentColor)
                            }
                        }
                    } header: {
                        Text("In the gallery")
                    } footer: {
                        Text("Everyone signed in to this server can see it in Discover and open a copy of it. They cannot change yours. You can make it private again at any time.")
                    }
                    Section("Description") {
                        TextField("Description", text: $about, axis: .vertical)
                            .lineLimit(2...6)
                            .accessibilityIdentifier("share-description")
                    }
                    Section {
                        Toggle("Show the requests that made it", isOn: $prompts)
                            .accessibilityIdentifier("share-prompts")
                    } footer: {
                        Text("Off unless you ask: the requests are yours to share.")
                    }
                    Section("Pick a category") {
                        ForEach(Category.byName, id: \.self) { id in
                            Button { category = id } label: {
                                HStack {
                                    Text(Category.name(id)).foregroundStyle(.primary)
                                    Spacer()
                                    if category == id { Image(systemName: "checkmark").foregroundStyle(Color.accentColor) }
                                }
                            }
                            .accessibilityIdentifier("category-\(id)")
                            .accessibilityAddTraits(category == id ? .isSelected : [])
                        }
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .navigationTitle("Make \(app.title) public?")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Make public") { go() }
                        .disabled(category == nil || working)
                        .accessibilityIdentifier("make-public")
                }
            }
        }
        .presentationDetents([.large])
        .task {
            if let given = try? await model.call({ try await $0.appDescription(app.id) }), !given.isEmpty { about = given }
        }
    }

    private func go() {
        guard let category else { return }
        working = true
        Task {
            // The category first, so the app reaches the gallery already in it.
            await model.setCategory(app, category)
            await model.setPublic(app, true, prompts: prompts, description: String(about.prefix(500)))
            dismiss()
        }
    }
}

// MARK: publishing as a web page

/// What the Publish card needs to know, and what it does.
@MainActor
@Observable
final class PublishModel {
    struct Picture: Identifiable {
        /// Where it comes from: the library's files, a shared folder, or the web.
        enum Source {
            case file(StoredFile)
            case folder(folder: String, path: String)
            case web(String)
        }
        let source: Source
        var on: Bool
        var preview: UIImage?
        /// The bytes the page carries, once read: a HEIC photo's as a web-sized JPEG.
        var data: Data?
        var id: String {
            switch source {
            case .file(let f): "file:\(f.id)"
            case .folder(let folder, let path): "folder:\(folder)/\(path)"
            case .web(let url): "web:\(url)"
            }
        }
        /// Its name on the page: a HEIC photo's becomes `.jpg`. A shared folder's picture shows where
        /// it is in the folder, and a picture from the web its address.
        var name: String {
            switch source {
            case .file(let f): WebPictures.pageName(name: f.name, mime: f.mime)
            case .folder(let folder, let path): "\(folder)/\(path)"
            case .web(let url): url
            }
        }
        /// nil for a picture from a shared folder or the web until it is read.
        var size: Int? {
            if let data { return data.count }
            if case .file(let f) = source { return f.size }
            return nil
        }
        /// What shows in place of the size until it is known.
        var origin: String {
            if case .web = source { return String(localized: "from the web") }
            return String(localized: "from a shared folder")
        }
    }

    enum Stage { case loading, handle, page, done(SitePage) }

    let app: AppSummary
    private let model: AppModel
    var stage: Stage = .loading
    var info: SiteInfo?
    var error: String?
    var busy = false
    var handle = ""
    var title: String
    var slug: String
    var pictures: [Picture] = []
    /// The app reads stored pictures without naming any: the person ticks the ones it needs.
    var choosing = false
    /// The server keeps pictures apart from the pages (`POST /v1/site/files/missing`): it takes the
    /// ones from shared folders and the web too, and more of them. An older one takes stored ones only.
    var keepsPictures = false
    /// Pictures this app showed from shared folders or the web that the server cannot take: they will be missing.
    var leftOut = 0
    private var html = ""
    /// What the app lets visitors send back (its `tinker-shared` block), when it has one.
    struct Shared {
        struct Collection: Identifiable { let name: String; let write: String; let read: String; let perVisitor: Int; var id: String { name } }
        var collections: [Collection] = []
        var error: String?
    }
    var shared: Shared?
    /// The access code visitors need (empty for none) and whether they may send answers now.
    var code = ""
    var open = true
    /// The app's lasting id, once it has one.
    var appTag: String?
    /// The access code of the page just published, to show with its address.
    var publishedCode = ""
    private var settingsFor: String?

    /// What the pictures of one page may add up to, inside the page or kept by the server (the ffi
    /// checks again, on the cleaned files, as it checks each picture).
    static let pictureLimit = 5 * 1024 * 1024
    static let keptPictureLimit = 50 * 1024 * 1024

    init(app: AppSummary, model: AppModel) {
        self.app = app
        self.model = model
        title = app.title
        slug = publishSlug(title: app.title)
    }

    var existing: SitePage? { info?.pages.first { $0.slug.lowercased() == slug.trimmingCharacters(in: .whitespaces).lowercased() } }
    var pictureBytes: Int { pictures.filter(\.on).reduce(0) { $0 + ($1.size ?? 0) } }
    var limit: Int { keepsPictures ? Self.keptPictureLimit : Self.pictureLimit }
    var tooMany: Bool { pictureBytes > limit }
    var badCode: Bool { !code.trimmingCharacters(in: .whitespaces).isEmpty && !(4...40).contains(code.trimmingCharacters(in: .whitespaces).count) }
    /// What the code and the switch were last set to from the page: changed since, they are the owner's.
    private var loaded = (code: "", open: true)
    /// The page's settings are kept when it is published again: when its name is typed they come
    /// from its space (this account's), unless the owner changed them meanwhile.
    func loadSettings() {
        let key = existing?.slug.lowercased() ?? ""
        guard shared != nil, settingsFor != key else { return }
        settingsFor = key
        code = ""
        open = true
        loaded = (code, open)
        guard let space = existing?.gun else { return }
        Task {
            guard let mine = try? await DataHost.shared.ownerPub(model), mine == space.owner,
                  let got = try? await DataHost.shared.settings(model, uid: space.uid),
                  settingsFor == key, code == loaded.code, open == loaded.open else { return }
            code = got["code"] as? String ?? ""
            open = got["open"] as? Bool ?? true
            loaded = (code, open)
        }
    }
    var slugOK: Bool {
        let s = slug.trimmingCharacters(in: .whitespaces)
        return (1...60).contains(s.count) && s.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") }
    }

    func load() async {
        do {
            let found = try await model.load(id: app.id)
            html = found.html
            if let json = sharedManifest(html: html), let obj = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] {
                var shared = Shared()
                if let error = obj["error"] as? String { shared.error = error }
                let all = obj["collections"] as? [String: [String: Any]] ?? [:]
                shared.collections = all.keys.sorted().map { name in
                    let c = all[name] ?? [:]
                    return Shared.Collection(name: name, write: c["write"] as? String ?? "", read: c["read"] as? String ?? "",
                                             perVisitor: c["perVisitor"] as? Int ?? 0)
                }
                self.shared = shared
            }
            appTag = await model.appTag(app.id, make: false)
            let info = try await model.call { try await $0.siteInfo() }
            self.info = info
            handle = info.handleSuggestion ?? publishHandleFrom(name: model.user?.name ?? "", email: model.user?.email ?? "")
            stage = info.handle == nil ? .handle : .page
            // An older server answers 404: it keeps no pictures apart from the pages.
            keepsPictures = (try? await model.call { try await $0.siteFilesMissing([]) }) != nil
            loadSettings()
            await loadPictures()
        } catch {
            self.error = describe(error)
        }
    }

    func claimHandle() async {
        busy = true
        defer { busy = false }
        error = nil
        do {
            _ = try await model.call { try await $0.setHandle(self.handle) }
            info = try await model.call { try await $0.siteInfo() }
            stage = .page
            loadSettings()
        } catch {
            self.error = describe(error)
        }
    }

    /// The stored pictures the app's code names (by id or by name) and the pictures this version of it showed, ticked
    /// (from shared folders and the web only when the server keeps pictures); or, when it reads stored
    /// files without either, all of them, unticked.
    private func loadPictures() async {
        let all = ((try? await model.call { try await $0.fileList(query: "", mime: "image/", tag: "", limit: 500) }) ?? [])
            .compactMap(StoredFile.init)
            .filter { Self.offered($0) }
        let named = Set(publishNamedFiles(html: html).map(Int.init))
        var chosen = all.filter { named.contains($0.id) }.map { Picture(source: .file($0), on: true) }
        // An app that finds its picture with files.list and picks it by name ('logo.jpg') names no id.
        let byName = publishNamesFiles(html: html, names: all.map(\.name))
        for (file, hit) in zip(all, byName) where hit && !named.contains(file.id) {
            chosen.append(Picture(source: .file(file), on: true))
        }
        let key = shownRecordKey(appId: Int64(app.id))
        let record = try? await model.call { try await $0.metaGet(key) }
        leftOut = 0
        for s in shownPictures(record: record, html: html) {
            let source: Picture.Source
            switch s.kind {
            case "file":
                // One that is still there and a page can carry.
                var found = all.first { $0.id == Int(s.id) }
                if found == nil, let info = try? await model.call({ try await $0.fileInfo(Int(s.id)) }) {
                    found = StoredFile(info).flatMap { Self.offered($0) ? $0 : nil }
                }
                guard let file = found else { continue }
                source = .file(file)
            case "folder" where keepsPictures:
                source = .folder(folder: s.folder, path: s.path)
            case "web" where keepsPictures:
                source = .web(s.url)
            case "folder", "web":
                leftOut += 1
                continue
            default:
                continue
            }
            let p = Picture(source: source, on: true)
            if !chosen.contains(where: { $0.id == p.id }) { chosen.append(p) }
        }
        choosing = chosen.isEmpty && publishReadsFiles(html: html)
        if choosing { chosen = all.map { Picture(source: .file($0), on: false) } }
        pictures = chosen
        for p in chosen {
            guard let data = try? await pageBytes(p),
                  let url = try? publishPicturePreview(data: data),
                  let image = Thumbnail.image(fromDataURL: url),
                  let i = pictures.firstIndex(where: { $0.id == p.id }) else { continue }
            pictures[i].preview = image
            pictures[i].data = data
        }
    }

    /// Can a page carry this stored file (as it is, or a HEIC photo as a JPEG)?
    private nonisolated static func offered(_ file: StoredFile) -> Bool {
        publishOffers(mime: file.mime) || WebPictures.isHEICFile(name: file.name, mime: file.mime)
    }

    /// A picture's bytes as the page carries them: a stored one's data, a shared folder's read as
    /// `folder_read` reads it (inside the folder), one from the web fetched again.
    private func pageBytes(_ p: Picture) async throws -> Data {
        switch p.source {
        case .file(let f):
            let stored = try await model.call { try await $0.fileData(f.id) }
            return try await Self.pageBytes(name: f.name, mime: f.mime, stored)
        case .folder(let folder, let path):
            let input = String(decoding: try JSONSerialization.data(withJSONObject: ["folder": folder, "path": path, "encoding": "base64"]), as: UTF8.self)
            let answer: [String: Any]?
            do {
                let out = try await model.folders.run("folder_read", input: input)
                answer = try JSONSerialization.jsonObject(with: Data(out.utf8)) as? [String: Any]
            } catch {
                throw APIError.server("“\(p.name)”: \(describe(error))")
            }
            guard let read = answer, let content = read["content"] as? String, let data = Data(base64Encoded: content) else {
                throw APIError.server(String(localized: "Could not read the picture."))
            }
            return try await Self.pageBytes(name: path, mime: read["mime"] as? String ?? "", data)
        case .web(let url):
            let data = try await Self.fetch(url)
            return try await Self.pageBytes(name: URL(string: url)?.lastPathComponent ?? "", mime: "", data)
        }
    }

    /// Bytes as the page carries them (a HEIC photo made a JPEG off the main thread).
    private static func pageBytes(name: String, mime: String, _ data: Data) async throws -> Data {
        try await Task.detached { try WebPictures.pageBytes(name: name, mime: mime, data: data) }.value
    }

    /// A picture from the web as the app got it: a plain GET, of at most 30 MB as on the desktop.
    private nonisolated static func fetch(_ address: String) async throws -> Data {
        let limit = 30 * 1024 * 1024
        guard let url = URL(string: address), ["http", "https"].contains(url.scheme?.lowercased() ?? "") else {
            throw APIError.server(String(localized: "Not a valid address."))
        }
        var req = URLRequest(url: url)
        req.timeoutInterval = 30
        let tooLarge = APIError.server(String(localized: "“\(address)”: it is too large."))
        do {
            let (bytes, resp) = try await URLSession.shared.bytes(for: req)
            let status = (resp as? HTTPURLResponse)?.statusCode ?? 0
            guard (200..<300).contains(status) else {
                throw APIError.server(String(localized: "“\(address)”: the web answered \(status)."))
            }
            if resp.expectedContentLength > Int64(limit) { throw tooLarge }
            var data = Data()
            if resp.expectedContentLength > 0 { data.reserveCapacity(Int(resp.expectedContentLength)) }
            for try await byte in bytes {
                data.append(byte)
                if data.count > limit { throw tooLarge }
            }
            return data
        } catch let error as APIError {
            throw error
        } catch {
            throw APIError.server("“\(address)”: \(error.localizedDescription)")
        }
    }

    /// The pictures ticked now, with their bytes as the page carries them.
    private func readyPictures() async throws -> [ReadyPicture] {
        var ready: [ReadyPicture] = []
        for p in pictures where p.on {
            let data: Data
            if let read = p.data { data = read } else { data = try await pageBytes(p) }
            switch p.source {
            case .file(let f):
                ready.append(ReadyPicture(kind: "file", id: Int64(f.id), name: p.name, createdAt: Int64(f.created.timeIntervalSince1970),
                                          folder: "", path: "", modified: 0, url: "", data: data))
            case .folder(let folder, let path):
                ready.append(ReadyPicture(kind: "folder", id: 0, name: "", createdAt: 0, folder: folder, path: path, modified: 0, url: "", data: data))
            case .web(let url):
                ready.append(ReadyPicture(kind: "web", id: 0, name: "", createdAt: 0, folder: "", path: "", modified: 0, url: url, data: data))
            }
        }
        return ready
    }

    /// Preview as a visitor (the desktop's `publish_preview`): the app as the page would carry it,
    /// and its pictures, checked as Publish checks them, for the preview's bridge
    /// (`publishVisitorPictures`). Throws what publishing would refuse, with the same reason.
    func visitorPage() async throws -> (html: String, pictures: String) {
        let ready = try await readyPictures()
        let kept = keepsPictures
        let page = html
        let json = try await Task.detached { try publishVisitorPictures(html: page, pictures: ready, kept: kept) }.value
        return (page, json)
    }

    /// The page takes answers from its visitors (a tinker-shared block that reads).
    var sharesAnswers: Bool { shared != nil && shared?.error == nil && !(shared?.collections.isEmpty ?? true) }

    func publish() async {
        busy = true
        defer { busy = false }
        error = nil
        do {
            let ready = try await readyPictures()
            // A server that keeps pictures gets the page with its pictures listed by hash, and the
            // pictures it lacks; an older one (it answers 404) the stored pictures inside the page.
            let page: String
            let files: [String]?
            let prepared: PreparedPage? = try keepsPictures ? publishPreparePage(html: html, pictures: ready) : nil
            if let prepared, let missing = try await model.call({ try await $0.siteFilesMissing(prepared.files) }) {
                for upload in prepared.uploads where missing.contains(upload.sha256) {
                    try await model.call { try await $0.putSiteFile(upload.sha256, data: upload.data) }
                }
                page = prepared.html
                files = prepared.files
            } else {
                // An older server: pictures from shared folders or the web cannot go (as on the desktop).
                if let other = ready.first(where: { $0.kind != "file" }) {
                    let label = other.kind == "web" ? other.url : "\(other.folder)/\(other.path)"
                    throw APIError.server(String(localized: "“\(label)”: this server cannot carry pictures from shared folders or the web. Untick it."))
                }
                let inline = ready.filter { $0.kind == "file" }
                    .map { PublishPicture(id: $0.id, name: $0.name, createdAt: $0.createdAt, data: $0.data) }
                page = try publishBuildPage(html: html, pictures: inline)
                files = nil
            }
            let name = slug.trimmingCharacters(in: .whitespaces)
            let shown = publishPageTitle(typed: title, appTitle: app.title)
            let tag = shared == nil ? nil : await model.appTag(app.id, make: true)
            let settings = shared == nil ? nil : (code: code.trimmingCharacters(in: .whitespaces), open: open)
            // Shared data on GUN, when the server keeps it there: the server pins the space under
            // this account's key, then the page's rules go into it from here (DataHost.swift).
            let collections = sharedManifest(html: html)
                .flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }?["collections"] as? [String: Any]
            let gunOwner: String?
            if collections != nil, tag != nil, model.gunRelay != nil {
                gunOwner = try await DataHost.shared.ownerPub(model)
            } else {
                gunOwner = nil
            }
            let done = try await model.call { client -> SitePage in
                let page = try await client.publish(slug: name, title: shown, html: page, app: tag, gunOwner: gunOwner, files: files)
                // So My published apps can open the app a page came from, and the app can find its page.
                try? await client.setMeta(publishPageKey(slug: name), "\(self.app.id)")
                try? await client.setMeta(AppModel.publishedAppKey(self.app.id), page.slug)
                if let gunOwner, let tag { try? await client.setMeta(AppModel.gunPageKey(page.slug), "\(gunOwner)/\(tag)") }
                else { try? await client.metaDelete(AppModel.gunPageKey(page.slug)) }
                return page
            }
            if gunOwner != nil, let tag, let collections {
                try await DataHost.shared.publish(model, uid: tag, collections: collections,
                                                  open: settings?.open ?? true, code: settings?.code ?? "")
            }
            publishedCode = settings?.code ?? ""
            info = try? await model.call { try await $0.siteInfo() }
            stage = .done(done)
        } catch {
            self.error = describe(error)
        }
    }

    /// Take the page down. Answers whether it went (the card then closes, as the desktop's does).
    func unpublish(deleteData: Bool = false) async -> Bool {
        guard let page = existing else { return false }
        busy = true
        defer { busy = false }
        do {
            try await model.call { try await $0.unpublish(slug: page.slug, deleteData: deleteData) }
            await model.forgetPage(page.slug, app: app.id)
            model.show(String(localized: "The page is no longer published."))
            return true
        } catch {
            self.error = describe(error)
            return false
        }
    }
}

struct PublishSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let app: AppSummary
    @State private var publisher: PublishModel?

    var body: some View {
        NavigationStack {
            Group {
                if let publisher { PublishForm(publisher: publisher) }
                else { ProgressView() }
            }
            .navigationTitle("Publish “\(app.title)” on the web")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } } }
        }
        .task {
            let p = PublishModel(app: app, model: model)
            publisher = p
            await p.load()
        }
    }
}

private struct PublishForm: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.openURL) private var openURL
    @Environment(\.dismiss) private var dismiss
    @Bindable var publisher: PublishModel
    @State private var copied = false
    @State private var asking = false

    var body: some View {
        List {
            Group {
                switch publisher.stage {
                case .loading:
                    if let error = publisher.error { Text(error).foregroundStyle(.red) }
                    else { HStack { Spacer(); ProgressView(); Spacer() } }
                case .handle: handleSection
                case .page: pageSections
                case .done(let page): doneSection(page)
                }
            }
            .themedRows()
        }
        .themedScreen()
        .onChange(of: publisher.slug) { _, _ in publisher.loadSettings() }
    }

    private var site: String { (publisher.info?.site ?? "").replacingOccurrences(of: "https://", with: "").replacingOccurrences(of: "http://", with: "") }

    // First time: the name your pages live under.
    @ViewBuilder private var handleSection: some View {
        Section {
            TextField("your-name", text: $publisher.handle)
                .textInputAutocapitalization(.never).autocorrectionDisabled()
                .accessibilityIdentifier("publish-handle")
            Text(verbatim: "\(site)/\(publisher.handle.trimmingCharacters(in: .whitespaces).lowercased())/").font(.footnote).foregroundStyle(.secondary)
        } header: {
            Text("Choose your name on the web")
        } footer: {
            Text("Your pages will live under this name. Pick one you are happy to keep: it cannot be changed while you have pages published.")
        }
        errorRow
        Section {
            Button("Continue") { Task { await publisher.claimHandle() } }
                .disabled(publisher.busy || publisher.handle.trimmingCharacters(in: .whitespaces).isEmpty)
                .accessibilityIdentifier("publish-handle-save")
        }
    }

    @ViewBuilder private var pageSections: some View {
        Section {
            TextField("Page title", text: $publisher.title)
                .accessibilityIdentifier("publish-title")
        } header: {
            Text("Page title (shown in the browser tab)")
        } footer: {
            Text("Anyone on the internet will be able to open this page, without signing in. It is a snapshot of the app as it is now: publish again to update it.")
        }
        Section {
            HStack(spacing: 0) {
                Text(verbatim: "\(site)/\(publisher.info?.handle ?? "")/").foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.6)
                TextField("Page name", text: $publisher.slug)
                    .textInputAutocapitalization(.never).autocorrectionDisabled()
                    .accessibilityIdentifier("publish-name")
            }
            .font(.callout)
        } header: {
            Text("Page name")
        } footer: {
            if !publisher.slugOK {
                Text("Use letters, digits, hyphens and underscores only (up to 60).").foregroundStyle(.red)
            } else if publisher.existing != nil {
                Text("A page with this name is already published. Publishing replaces it.")
            }
        }
        if !publisher.pictures.isEmpty || publisher.leftOut > 0 {
            Section {
                ForEach($publisher.pictures) { $p in
                    Toggle(isOn: $p.on) {
                        HStack(spacing: 10) {
                            Group {
                                if let image = p.preview { Image(uiImage: image).resizable().scaledToFill() }
                                else { Color.secondary.opacity(0.15) }
                            }
                            .frame(width: 44, height: 44).clipShape(RoundedRectangle(cornerRadius: 6))
                            VStack(alignment: .leading, spacing: 2) {
                                Text(verbatim: p.name).lineLimit(1).truncationMode(.middle)
                                Text(verbatim: p.size.map { ByteCountFormatter.string(fromByteCount: Int64($0), countStyle: .file) } ?? p.origin)
                                    .font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            } header: {
                Text("Pictures")
            } footer: {
                VStack(alignment: .leading, spacing: 6) {
                    if !publisher.pictures.isEmpty {
                        Text(publisher.choosing
                             ? "This app reads stored pictures, but its code does not say which. Tick the ones it needs, or they will not appear on the page. Anyone who opens the page can see and save them."
                             : "The pictures this app uses are copied into the page, without their location and other hidden details. Anyone who opens the page can see and save them. Untick any you do not want to publish.")
                    }
                    // Pictures the app showed from shared folders or the web, which an older server cannot take.
                    if publisher.leftOut == 1 {
                        Text("One picture this app showed comes from a shared folder or the web. A page cannot carry those yet, so it will be missing there.")
                    } else if publisher.leftOut > 1 {
                        Text("\(publisher.leftOut) pictures this app showed come from shared folders or the web. A page cannot carry those yet, so they will be missing there.")
                    }
                    if publisher.pictures.contains(where: \.on) {
                        let size = ByteCountFormatter.string(fromByteCount: Int64(publisher.pictureBytes), countStyle: .file)
                        if publisher.tooMany {
                            Text("The pictures add up to \(size); a page can carry \(ByteCountFormatter.string(fromByteCount: Int64(publisher.limit), countStyle: .file)). Untick some.")
                                .foregroundStyle(.red)
                        } else {
                            Text("\(publisher.pictures.filter(\.on).count) selected, \(size).")
                        }
                    }
                }
            }
        }
        sharedSections
        errorRow
        Section {
            // The page as a visitor gets it, answered the way the site answers it; nothing is published.
            NavigationLink("Preview as a visitor") { VisitorPreviewView(publisher: publisher) }
                .disabled(publisher.busy || publisher.tooMany)
                .accessibilityIdentifier("publish-preview")
        }
        Section {
            Button(publisher.existing == nil ? "Publish" : "Update") { Task { await publisher.publish() } }
                .disabled(publisher.busy || !publisher.slugOK || publisher.tooMany || publisher.badCode
                          || publisher.shared?.error != nil)
                .accessibilityIdentifier("publish-go")
            if publisher.existing != nil {
                Button("Unpublish", role: .destructive) {
                    if publisher.existing?.gun != nil { asking = true }
                    else { Task { if await publisher.unpublish() { dismiss() } } }
                }
                .disabled(publisher.busy)
                .confirmationDialog("Unpublish “\(publisher.existing.map { $0.title.isEmpty ? $0.slug : $0.title } ?? "")”?", isPresented: $asking, titleVisibility: .visible) {
                    Button("Unpublish and delete its data", role: .destructive) { Task { if await publisher.unpublish(deleteData: true) { dismiss() } } }
                    Button("Unpublish, keep its data for 30 days") { Task { if await publisher.unpublish() { dismiss() } } }
                    Button("Cancel", role: .cancel) {}
                } message: {
                    Text("The page has shared data.")
                }
            }
        }
    }

    /// An app that takes answers from its visitors (its tinker-shared block): what each collection
    /// lets them do, whether they may send any now, and an optional access code.
    @ViewBuilder private var sharedSections: some View {
        if publisher.shared == nil && model.config.role.createsApps {
            // No shared data: the page can't take answers until the app asks for some.
            Section {
                Button("Make this app interactive") { workbench.askInteractive(publisher.app) }
            } header: {
                Text("Answers from visitors")
            } footer: {
                Text("This app keeps its data on your device only, so visitors can't send anything back. Ask Tinker to make it interactive, then publish it again to choose whether it takes answers and set an access code.")
            }
        }
        if let shared = publisher.shared {
            Section {
                if let error = shared.error {
                    Text("The app's tinker-shared block is wrong: \(error)").foregroundStyle(.red)
                } else {
                    ForEach(shared.collections) { c in
                        Text(sharedKind(c))
                    }
                    // The rules are the app's: changing them is a request like any other.
                    Text("To change who can see or send what, ask Tinker in the message box, for example: “Let visitors see each other's sign-ups.” Then publish again.")
                        .font(.footnote).foregroundStyle(.secondary)
                    Toggle("Visitors may send answers now", isOn: $publisher.open)
                    TextField("Access code (optional)", text: $publisher.code)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                        .accessibilityIdentifier("publish-code")
                    Button("Suggest a code") { publisher.code = Self.suggestCode() }
                }
            } header: {
                Text("Answers from visitors")
            } footer: {
                VStack(alignment: .leading, spacing: 6) {
                    Text("This app lets the people who open the page send answers back. You see them in the app. With an access code, only visitors who have it can send.")
                    if publisher.badCode { Text("A code is 4 to 40 characters.").foregroundStyle(.red) }
                }
            }
        }
    }

    private func sharedKind(_ c: PublishModel.Shared.Collection) -> String {
        let publicRead = c.read == "public"
        if c.write == "owner" {
            return publicRead ? String(localized: "“\(c.name)”: you write it, everyone sees it.")
                              : String(localized: "“\(c.name)”: you write it, visitors see only their own.")
        }
        return publicRead ? String(localized: "“\(c.name)”: visitors add up to \(c.perVisitor) each, everyone sees them.")
                          : String(localized: "“\(c.name)”: visitors add up to \(c.perVisitor) each, only you and the sender see them.")
    }

    /// A code easy to read out in a class (no 0/O, 1/l).
    private static func suggestCode() -> String {
        let letters = Array("abcdefghjkmnpqrstuvwxyz23456789")
        return String((0..<6).map { _ in letters.randomElement()! })
    }

    @ViewBuilder private func doneSection(_ page: SitePage) -> some View {
        Section {
            Text(verbatim: page.shownAddress).textSelection(.enabled).accessibilityIdentifier("publish-url")
        } header: {
            Text("Published")
        } footer: {
            Text("Your app is on the web at this address.")
        }
        if !publisher.publishedCode.isEmpty {
            Section {
                Text(publisher.publishedCode).textSelection(.enabled).font(.body.monospaced())
            } header: {
                Text("Access code")
            } footer: {
                Text("Visitors need this code to send answers.")
            }
        }
        Section {
            Button(copied ? "Link copied." : "Copy link") {
                UIPasteboard.general.string = page.url
                copied = true
            }
            if let url = page.address {
                Button("Open in Safari") { openURL(url) }
                ShareLink(item: url) { Text("Share link") }
            }
        }
    }

    @ViewBuilder private var errorRow: some View {
        if let error = publisher.error {
            Section { Text(error).foregroundStyle(.red).accessibilityIdentifier("publish-error") }
        }
    }
}

// MARK: my published apps

/// Everything you have published, each page with its address and the app it came from.
struct PublishedAppsView: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @State private var pages: [SitePage]?
    @State private var origins: [String: Int] = [:]
    @State private var error: String?
    @State private var unpublishing: SitePage?

    var body: some View {
        NavigationStack {
            List {
                Group {
                    ForEach(pages ?? []) { page in
                        VStack(alignment: .leading, spacing: 8) {
                            Text(page.title.isEmpty ? page.slug : page.title).font(.headline)
                            Text(verbatim: page.shownAddress).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                            HStack(spacing: 12) {
                                Button("Browser") { if let url = page.address { openURL(url) } }
                                    .disabled(page.address == nil)
                                Button("In app") { open(page) }
                                    .disabled(origin(page) == nil)
                                Spacer()
                                Button("Unpublish", role: .destructive) { unpublishing = page }
                            }
                            .buttonStyle(.bordered).controlSize(.small)
                        }
                        .padding(.vertical, 2)
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .overlay {
                if let error {
                    ContentUnavailableView("Could not load your published apps", systemImage: "exclamationmark.triangle", description: Text(error))
                } else if pages == nil {
                    ProgressView()
                } else if pages?.isEmpty == true {
                    ContentUnavailableView("Nothing published yet", systemImage: "safari",
                                           description: Text("Apps you publish from the Share menu appear here."))
                }
            }
            .navigationTitle("My published apps")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
            .alert(unpublishing.map { String(localized: "Unpublish “\($0.title.isEmpty ? $0.slug : $0.title)”?") } ?? "",
                   isPresented: Binding(get: { unpublishing != nil }, set: { if !$0 { unpublishing = nil } }),
                   presenting: unpublishing) { page in
                Button("Unpublish", role: .destructive) { Task { await unpublish(page) } }
                if page.gun != nil {
                    Button("Unpublish and delete its data", role: .destructive) { Task { await unpublish(page, deleteData: true) } }
                }
                Button("Cancel", role: .cancel) {}
            } message: { page in
                Text("\(page.shownAddress) goes offline at once (the site can keep showing it for up to 30 seconds). The app stays in your library and you can publish it again.\(page.gun != nil ? String(localized: " Its shared data is kept for 30 days unless you delete it.") : "")")
            }
        }
        .task { await load() }
    }

    private func origin(_ page: SitePage) -> AppSummary? {
        origins[page.slug].flatMap { workbench.summary($0) }
    }

    private func open(_ page: SitePage) {
        guard let app = origin(page) else { return }
        dismiss()
        workbench.open(app)
    }

    private func load() async {
        do {
            let info = try await model.call { try await $0.siteInfo() }
            pages = info.pages
            for page in info.pages {
                if let value = try? await model.call({ try await $0.metaGet(publishPageKey(slug: page.slug)) }), let id = Int(value) {
                    origins[page.slug] = id
                }
            }
        } catch {
            self.error = describe(error)
        }
    }

    private func unpublish(_ page: SitePage, deleteData: Bool = false) async {
        do {
            try await model.call { try await $0.unpublish(slug: page.slug, deleteData: deleteData) }
            await model.forgetPage(page.slug, app: origins[page.slug])
            pages = pages?.filter { $0.slug != page.slug }
            model.show(String(localized: "The page is no longer published."))
        } catch {
            model.show(describe(error))
        }
    }
}

// MARK: sending an app, and the inbox

/// An app's shared data, for Send to… and Who has its data…: its lasting id, the collections its
/// tinker-shared block declares, and the space it uses when someone else shared theirs with you.
struct AppData {
    let uid: String?
    let collections: [String: Any]?
    let theirs: (owner: String, uid: String)?
}

extension AppModel {
    func appData(_ app: AppSummary) async -> AppData {
        let html = (try? await load(id: app.id).html) ?? ""
        var collections: [String: Any]?
        if let json = sharedManifest(html: html), let obj = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] {
            collections = obj["collections"] as? [String: Any]
        }
        var theirs: (owner: String, uid: String)?
        if let link = try? await call({ try await $0.metaGet(Self.gunAppKey(app.id)) }), let at = link.firstIndex(of: "/"), at != link.startIndex {
            theirs = (String(link[..<at]), String(link[link.index(after: at)...]))
        }
        let uid = collections != nil || theirs != nil ? await appTag(app.id, make: true) : nil
        return AppData(uid: uid, collections: collections, theirs: theirs)
    }
}

struct SendAppSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let app: AppSummary
    var share = false
    /// An app that keeps shared data (its own, on a server that keeps it on GUN) can send it along.
    @State private var data: AppData?
    @State private var sharing = false
    @State private var address = ""
    @State private var note = ""
    @State private var error: String?
    @State private var sending = false

    private var looksLikeEmail: Bool {
        let parts = address.trimmingCharacters(in: .whitespaces).split(separator: "@", omittingEmptySubsequences: false)
        return parts.count == 2 && !parts[0].isEmpty && parts[1].contains(".") && !parts[1].hasPrefix(".") && !parts[1].hasSuffix(".") && !address.contains(" ")
    }

    var body: some View {
        NavigationStack {
            List {
                Group {
                    Section {
                        TextField("name@example.com", text: $address)
                            .keyboardType(.emailAddress).textContentType(.emailAddress)
                            .textInputAutocapitalization(.never).autocorrectionDisabled()
                            .accessibilityIdentifier("send-to")
                    } header: {
                        Text("To")
                    } footer: {
                        Text("They get a copy in their inbox. It joins their library only if they accept it.")
                    }
                    Section("Note (optional)") {
                        TextField("Why they might like it", text: $note, axis: .vertical)
                            .lineLimit(2...5)
                            .onChange(of: note) { _, new in if new.count > 500 { note = String(new.prefix(500)) } }
                            .accessibilityIdentifier("send-note")
                    }
                    if data != nil {
                        Section {
                            Toggle("Share its data too", isOn: $sharing).accessibilityIdentifier("send-share")
                        } footer: {
                            Text("They can see and change what the app keeps, and you both see each other's changes as they happen. If you stop sharing, what they already saw stays with them.")
                        }
                    }
                    if let error {
                        Section { Text(error).foregroundStyle(.red).accessibilityIdentifier("send-error") }
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .task {
                sharing = share
                guard model.gunRelay != nil else { return }
                let d = await model.appData(app)
                // Its own data only: a copy someone shared with you is theirs to share.
                var mine = d.theirs == nil
                if let theirs = d.theirs { mine = theirs.owner == (try? await DataHost.shared.ownerPub(model)) }
                if d.collections != nil, mine, d.uid != nil { data = d }
            }
            .navigationTitle("Send “\(app.title)”")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Send") { send() }
                        .disabled(!looksLikeEmail || sending)
                        .accessibilityIdentifier("send-go")
                }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func send() {
        sending = true
        error = nil
        let to = address.trimmingCharacters(in: .whitespaces)
        Task {
            do {
                // They become a member of the app's space first, so the copy they accept reads and writes it.
                var gun: String?
                if let data, sharing, let uid = data.uid {
                    gun = try await DataHost.shared.shareWith(model, uid: uid, email: to, collections: data.collections)
                }
                let link = gun
                try await model.call { try await $0.sendApp(app.id, to: to, note: note, gun: link) }
                // This app uses that space from now on too, published or not, so the owner sees
                // what the people it was shared with write (not a draft on this device).
                if let link { try? await model.call { try await $0.setMeta(AppModel.gunAppKey(app.id), link) } }
                model.show(String(localized: "Sent “\(app.title)” to \(to)."))
                dismiss()
            } catch {
                // The card stays open with the server's reason.
                self.error = describe(error)
                sending = false
            }
        }
    }
}

/// Share > Who has its data…: the people an app's shared data is shared with. The owner changes what
/// each may do or stops sharing with them, and adds someone through Send to… with the data; someone it
/// was shared with sees the list only.
struct PeopleSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.dismiss) private var dismiss
    let app: AppSummary
    @State private var people: DataPeople?
    @State private var error: String?
    @State private var busy: String?
    @State private var removing: DataMember?

    private func roleName(_ role: String) -> String {
        role == "viewer" ? String(localized: "Can only look") : String(localized: "Can change")
    }

    private func nameOf(_ m: DataMember) -> String { m.name.isEmpty ? String(localized: "Someone") : m.name }

    var body: some View {
        NavigationStack {
            List {
                Group {
                    if let people {
                        Section {
                            ForEach(people.members) { m in row(m, mine: people.mine) }
                        } footer: {
                            if people.members.isEmpty {
                                Text(people.mine ? "Nobody else has this app's data yet. Share with someone to send them the app with its data." : "Nobody else has this app's data.")
                            } else {
                                Text(people.mine ? "The people you shared this app's data with. Everyone sees the others' changes as they happen." : "This app's data was shared with you. Only its owner chooses who has it.")
                            }
                        }
                        if people.mine {
                            Section {
                                Button { workbench.sharing = .sendWithData(app) } label: { Label("Share with someone…", systemImage: "person.badge.plus") }
                            }
                        }
                    }
                    if let error {
                        Section { Text(error).foregroundStyle(.red) }
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .overlay { if people == nil && error == nil { ProgressView() } }
            .navigationTitle("Who has the data of “\(app.title)”")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
            .confirmationDialog("Stop sharing", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), titleVisibility: .visible, presenting: removing) { m in
                Button("Stop sharing", role: .destructive) { unshare(m) }
            } message: { _ in
                Text("They keep what they already saw, but see nothing new and can change nothing.")
            }
        }
        .task { await load() }
    }

    @ViewBuilder private func row(_ m: DataMember, mine: Bool) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(nameOf(m))
                Text("key \(String(m.pub.prefix(10)))…").font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            if mine {
                Menu(roleName(m.role)) {
                    ForEach(["member", "viewer"], id: \.self) { role in
                        Button(roleName(role)) { setRole(m, role) }
                    }
                }
                .disabled(busy != nil)
            } else {
                Text(roleName(m.role)).foregroundStyle(.secondary)
            }
        }
        .swipeActions {
            if mine { Button("Stop sharing", role: .destructive) { removing = m } }
        }
    }

    private func load() async {
        do {
            guard model.gunRelay != nil else { throw APIError.server(String(localized: "Your Tinker server does not keep shared data yet.")) }
            let d = await model.appData(app)
            guard let uid = d.theirs?.uid ?? d.uid else {
                model.show(String(localized: "This app keeps no shared data."))
                dismiss()
                return
            }
            people = try await DataHost.shared.people(model, owner: d.theirs?.owner, uid: uid)
        } catch {
            self.error = describe(error)
        }
    }

    private func setRole(_ m: DataMember, _ role: String) {
        guard let people, role != m.role else { return }
        busy = m.pub
        Task {
            defer { busy = nil }
            do {
                try await DataHost.shared.setRole(model, uid: people.uid, member: m, role: role)
                if let i = self.people?.members.firstIndex(where: { $0.pub == m.pub }) { self.people?.members[i].role = role }
                model.show(String(localized: "Changed what \(nameOf(m)) may do."))
            } catch {
                self.error = describe(error)
            }
        }
    }

    private func unshare(_ m: DataMember) {
        guard let people else { return }
        busy = m.pub
        Task {
            defer { busy = nil }
            do {
                try await DataHost.shared.unshare(model, uid: people.uid, pub: m.pub)
                self.people?.members.removeAll { $0.pub == m.pub }
            } catch {
                self.error = describe(error)
            }
        }
    }
}

/// Share > Send by email…: an email about an app. When the server sends email it goes from there in
/// your name and the server keeps a copy; otherwise it opens in the email app, to send from there.
/// A published app's message carries the page's address.
struct EmailAppSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    let app: AppSummary
    @State private var to = ""
    @State private var subject = ""
    @State private var message = ""
    @State private var edited = false
    @State private var linked = false
    @State private var error: String?
    @State private var sending = false

    private var viaServer: Bool { model.mailOn && !model.onDevice }
    private var addresses: [String] { to.split(whereSeparator: { ",; \n".contains($0) }).map(String.init) }
    private func looksLikeEmail(_ a: String) -> Bool {
        let parts = a.split(separator: "@", omittingEmptySubsequences: false)
        return parts.count == 2 && !parts[0].isEmpty && parts[1].contains(".") && !parts[1].hasPrefix(".") && !parts[1].hasSuffix(".")
    }
    private var ready: Bool {
        !sending && addresses.allSatisfy(looksLikeEmail)
            && (!viaServer || (!addresses.isEmpty && !subject.trimmingCharacters(in: .whitespaces).isEmpty
                               && !message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty))
    }

    var body: some View {
        NavigationStack {
            List {
                Group {
                    Section {
                        TextField("name@example.com", text: $to)
                            .keyboardType(.emailAddress).textContentType(.emailAddress)
                            .textInputAutocapitalization(.never).autocorrectionDisabled()
                            .accessibilityIdentifier("email-to")
                    } header: {
                        Text(viaServer ? "To" : "To (optional)")
                    } footer: {
                        Text(viaServer
                             ? "The server sends it in your name and keeps a copy; replies come to your address."
                             : "Your email app opens with this message, to send from there.")
                        + Text(linked ? " " + String(localized: "The address of the app's web page is in the message.") : "")
                    }
                    Section("Subject") {
                        TextField("Subject", text: $subject).accessibilityIdentifier("email-subject")
                    }
                    Section("Message") {
                        TextField("Message", text: $message, axis: .vertical)
                            .lineLimit(5...12)
                            .onChange(of: message) { _, _ in edited = true }
                            .accessibilityIdentifier("email-body")
                    }
                    if let error {
                        Section { Text(error).foregroundStyle(.red).accessibilityIdentifier("email-error") }
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .navigationTitle("Email “\(app.title)”")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button(viaServer ? "Send" : "Open in email app") { go() }
                        .disabled(!ready)
                        .accessibilityIdentifier("email-go")
                }
            }
            .task { await start() }
        }
        .presentationDetents([.medium, .large])
    }

    private func start() async {
        subject = app.title
        message = String(localized: "I made “\(app.title)” with Tinker and thought you might like it.")
        edited = false
        // A published app: its page's address goes in the message, unless it was edited already.
        guard !model.onDevice, let info = try? await model.call({ try await $0.siteInfo() }),
              let url = info.pages.first(where: { $0.slug.lowercased() == publishSlug(title: app.title).lowercased() })?.url,
              !edited else { return }
        message = String(localized: "I made “\(app.title)” with Tinker and thought you might like it:\n\n\(url)")
        edited = false
        linked = true
    }

    private func go() {
        error = nil
        if viaServer {
            sending = true
            let list = addresses, subject = subject.trimmingCharacters(in: .whitespaces)
            Task {
                do {
                    try await model.call { try await $0.sendMail(to: list, subject: subject, body: message) }
                    model.show(String(localized: "Emailed “\(app.title)” to \(list.joined(separator: ", "))."))
                    dismiss()
                } catch {
                    self.error = describe(error)
                    sending = false
                }
            }
        } else {
            // Line breaks as CRLF, as the mailto format asks.
            func enc(_ s: String) -> String { s.replacingOccurrences(of: "\n", with: "\r\n").addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed.subtracting(CharacterSet(charactersIn: "&=+?#"))) ?? "" }
            let list = addresses.joined(separator: ",")
            guard let url = URL(string: "mailto:\(list)?subject=\(enc(subject))&body=\(enc(message))") else { return }
            openURL(url)
            model.show(String(localized: "Opened the email in your email app."))
            dismiss()
        }
    }
}

extension AppModel {
    /// Copy an app of the inbox into the library (it starts private; an app already there is kept),
    /// then take it out of the inbox. Returns the app in the library.
    func acceptInbox(_ item: InboxItem) async throws -> AppSummary {
        let id = try await call { client -> Int in
            guard let sent = try await client.inboxApp(item.id) else {
                throw APIError.server(String(localized: "That app is no longer in your inbox."))
            }
            let mine: Int
            if let have = try await client.findByHTML(sent.html) {
                mine = have
            } else {
                let prompt = sent.prompt.trimmingCharacters(in: .whitespaces).isEmpty ? item.title : sent.prompt
                mine = try await client.insertApp(prompt: prompt, title: item.title, html: sent.html,
                                                  provider: "shared", model: "", language: "")
                if let windows = sent.windows, !(windows is NSNull) { try? await client.setWindows(mine, windows) }
                if let thumb = sent.thumb ?? item.thumb, thumb.hasPrefix("data:image/") { try? await client.setAppThumb(mine, thumb) }
            }
            // Its data was shared with you: your copy reads and writes the sender's space.
            if let link = sent.gun ?? item.gun, link.contains("/") { try? await client.setMeta(Self.gunAppKey(mine), link) }
            // The copy is made: a failure to tidy the inbox only leaves the item to decline later.
            try? await client.removeInbox(item.id)
            return mine
        }
        await refresh()
        guard let app = apps.first(where: { $0.id == id }) else {
            throw APIError.server(String(localized: "That app is no longer in the library."))
        }
        return app
    }
}

/// The picture of an app in the inbox. The list comes without pictures: a row asks for its own when it comes into view.
private struct InboxPicture: View {
    @Environment(AppModel.self) private var model
    let item: InboxItem
    @State private var fetched: UIImage?

    var body: some View {
        Group {
            if let image = fetched ?? item.thumb.flatMap(Thumbnail.image(fromDataURL:)) { Image(uiImage: image).resizable().scaledToFill() }
            else { Color.secondary.opacity(0.15) }
        }
        .task(id: item.id) {
            guard item.thumb == nil, fetched == nil else { return }
            let url = try? await model.call { try await $0.inboxThumb(item.id) }
            fetched = url.flatMap(Thumbnail.image(fromDataURL:))
        }
    }
}

struct InboxView: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.dismiss) private var dismiss
    @State private var items: [InboxItem]?
    /// Accepted while the screen is open: inbox id → the app in the library.
    @State private var accepted: [Int: AppSummary] = [:]
    @State private var error: String?
    @State private var busy: Set<Int> = []
    /// Invitations to groups and requests to join yours, above the apps (Groups.swift).
    @State private var groups = GroupInbox.empty

    var body: some View {
        NavigationStack {
            List {
                Group {
                    if groups.count > 0 {
                        Section("Invitations and requests") { GroupInboxRows(inbox: groups) }
                        if items?.isEmpty == false {
                            Section("Apps sent to you") { ForEach(items ?? []) { item in row(item) } }
                        }
                    } else {
                        ForEach(items ?? []) { item in row(item) }
                    }
                }
                .themedRows()
            }
            .themedScreen()
            .overlay {
                if let error {
                    ContentUnavailableView("Could not load your inbox", systemImage: "exclamationmark.triangle", description: Text(error))
                } else if items == nil {
                    ProgressView()
                } else if items?.isEmpty == true && groups.count == 0 {
                    ContentUnavailableView("Nothing waiting", systemImage: "tray",
                                           description: Text("When someone sends you an app with Share > Send to…, it shows up here. It joins your library only when you accept it."))
                }
            }
            .navigationTitle("Inbox")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .task {
            groups = (try? await model.call { try await $0.groupInbox() }) ?? .empty
            do { items = try await model.call { try await $0.inbox(pictures: false) } }
            catch { self.error = describe(error) }
        }
        // Count again what is left for the message box (InboxWatch.swift).
        .onDisappear { InboxWatcher.shared.recount(model) }
    }

    @ViewBuilder private func row(_ item: InboxItem) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 12) {
                InboxPicture(item: item)
                    .frame(width: 80, height: 50).clipShape(RoundedRectangle(cornerRadius: 6))
                VStack(alignment: .leading, spacing: 2) {
                    Text(item.title).font(.headline).lineLimit(2)
                    Text("From \(item.sender) · \(item.sent.formatted(.relative(presentation: .named)))")
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            if !item.note.isEmpty { Text(item.note).font(.callout).foregroundStyle(.secondary) }
            HStack(spacing: 12) {
                if let app = accepted[item.id] {
                    Label("In your library", systemImage: "checkmark.circle").font(.footnote).foregroundStyle(.secondary)
                    Spacer()
                    Button("Open") { dismiss(); workbench.open(app) }
                } else {
                    Button("Decline", role: .destructive) { decline(item) }
                        .accessibilityIdentifier("inbox-decline")
                    Spacer()
                    Button("Accept") { accept(item) }
                        .accessibilityIdentifier("inbox-accept")
                }
            }
            .buttonStyle(.bordered).controlSize(.small)
            .disabled(busy.contains(item.id))
        }
        .padding(.vertical, 2)
    }

    private func accept(_ item: InboxItem) {
        busy.insert(item.id)
        Task {
            defer { busy.remove(item.id) }
            do {
                accepted[item.id] = try await model.acceptInbox(item)
                model.show(String(localized: "“\(item.title)” is in your library now."))
            } catch {
                model.show(describe(error))
            }
        }
    }

    private func decline(_ item: InboxItem) {
        busy.insert(item.id)
        Task {
            defer { busy.remove(item.id) }
            do {
                try await model.call { try await $0.removeInbox(item.id) }
                items?.removeAll { $0.id == item.id }
            } catch {
                model.show(describe(error))
            }
        }
    }
}
