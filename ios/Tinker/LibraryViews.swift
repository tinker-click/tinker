import SwiftUI
import UniformTypeIdentifiers

// MARK: menus

/// What can be done to a saved app, in its context menu and in the stage's menu.
struct AppMenuItems: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.openWindow) private var openWindow
    @Environment(\.supportsMultipleWindows) private var multipleWindows
    let app: AppSummary
    /// The stage showing it, for its picture.
    var session: StageSession?

    /// The iPad stage in front, when another app is on it (Open Beside).
    private var besideStage: StageSession? {
        guard session == nil, workbench.wide, let front = workbench.front,
              let shown = front.shown, shown.appID != app.id else { return nil }
        return front
    }

    var body: some View {
        if let stage = besideStage {
            Button {
                workbench.overlay = nil
                stage.openBeside(app)
            } label: {
                Label("Open Beside", systemImage: "rectangle.split.2x1")
            }
        }
        if multipleWindows, DeviceKind.largeScreen { // an iPad, or an iPhone Duo opened (new windows only open there)
            Button { openWindow(id: TinkerApp.windowID, value: app.id) } label: {
                Label("Open in New Window", systemImage: "macwindow.badge.plus")
            }
        }
        if let session {
            Button { Task { await session.useAsPicture() } } label: {
                Label("Use as the app's picture", systemImage: "camera")
            }
        }
        Button { workbench.versionsOf = app } label: { Label("Versions…", systemImage: "clock.arrow.circlepath") }
        Button { workbench.sourceOf = app } label: { Label(model.config.role.createsApps ? LocalizedStringKey("Edit source…") : "View source…", systemImage: "chevron.left.forwardslash.chevron.right") }
        Menu { ShareMenuItems(app: app) } label: { Label("Share", systemImage: "square.and.arrow.up") }
        Button { workbench.renaming = app } label: { Label("Rename…", systemImage: "pencil") }
        Button { workbench.duplicating = app } label: { Label("Duplicate…", systemImage: "plus.square.on.square") }
        if model.config.role.usesModel {
            // Lock and Edit, the one in force checked (the desktop's App menu).
            Picker(selection: Binding(get: { app.isLocked }, set: { locked in Task { await model.setLocked(app, locked) } })) {
                Label("Edit", systemImage: "pencil").tag(false)
                Label("Lock", systemImage: "lock").tag(true)
            } label: { EmptyView() }
            .pickerStyle(.inline)
        }
        Menu {
            Picker("Category", selection: Binding(
                get: { app.category ?? "other" },
                set: { c in Task { await model.setCategory(app, c) } })) {
                ForEach(Category.ids, id: \.self) { Text(Category.name($0)).tag($0) }
            }
        } label: { Label("Category", systemImage: "folder") }
        Divider()
        Button(role: .destructive) { Task { await workbench.delete(app) } } label: {
            Label("Delete", systemImage: "trash")
        }
    }
}

// MARK: sheets, alerts and messages

/// The library's sheets and alerts, and the message at the bottom, attached once
/// at the root so every menu can ask for them.
struct LibraryChrome: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @Environment(\.horizontalSizeClass) private var sizeClass
    private var compact: Bool { sizeClass == .compact }
    @State private var newName = ""
    @State private var copyName = ""

    func body(content: Content) -> some View {
        @Bindable var workbench = workbench
        content
            .sheet(isPresented: $workbench.showLayouts) { LayoutsSheet().environment(workbench) }
            .sheet(isPresented: $workbench.showChat) { ChatSheet().environment(workbench) }
            .sheet(isPresented: $workbench.showFiles) { FilesView() }
            .sheet(isPresented: $workbench.showSettings) { ModelSettingsView().environment(workbench) }
            .modifier(SaveLayoutAlerts())
            .modifier(CommandChrome())
            .modifier(SharingChrome())
            .modifier(GroupsChrome())
            .sheet(item: $workbench.versionsOf) { app in
                VersionsView(app: app).environment(workbench)
            }
            .sheet(item: $workbench.sourceOf) { app in
                ViewSourceView(app: app).environment(workbench)
            }
            .sheet(item: $workbench.exported) { url in
                ShareSheet(url: url).presentationDetents([.medium, .large])
            }
            // `presenting`: the action gets the app even though closing the alert clears it.
            .alert("Rename", isPresented: Binding(get: { workbench.renaming != nil }, set: { if !$0 { workbench.renaming = nil } }),
                   presenting: workbench.renaming) { app in
                TextField("Name", text: $newName)
                Button("Cancel", role: .cancel) {}
                Button("Rename") {
                    let name = newName
                    Task { await model.rename(app, to: name) }
                }
            }
            .onChange(of: workbench.renaming) { _, app in
                newName = workbench.renameHint ?? app?.title ?? ""
                workbench.renameHint = nil
            }
            .alert("Duplicate this app", isPresented: Binding(get: { workbench.duplicating != nil }, set: { if !$0 { workbench.duplicating = nil } }),
                   presenting: workbench.duplicating) { app in
                TextField("Name of the copy", text: $copyName)
                Button("Cancel", role: .cancel) {}
                Button("Duplicate") {
                    let name = copyName
                    Task { await workbench.duplicate(app, as: name) }
                }
            }
            .onChange(of: workbench.duplicating) { _, app in copyName = app.map { String(localized: "\($0.title) (copy)") } ?? "" }
            .alert(publishTitle, isPresented: Binding(get: { workbench.publishing != nil }, set: { if !$0 { workbench.publishing = nil } }),
                   presenting: workbench.publishing) { app in
                Button(app.isPublic ? "Make private" : "Make public") { Task { await model.setPublic(app, !app.isPublic) } }
                Button("Cancel", role: .cancel) {}
            } message: { app in
                Text(app.isPublic
                     ? "Nobody else can open it any more. Copies people already made stay theirs."
                     : "Everyone signed in to this server can see it in Discover and open a copy of it. They cannot change yours.")
            }
            .fileImporter(isPresented: $workbench.importing, allowedContentTypes: [.html, .tinkerLayout, .oldTinkerLayout]) { result in
                if case .success(let url) = result { workbench.importFile(url) }
            }
            // At the bottom on an iPad; at the top on a phone, where the keyboard
            // would push it over the message box in the middle of an empty stage.
            .overlay(alignment: compact ? .top : .bottom) {
                if let toast = model.toast {
                    ToastView(toast: toast)
                        .padding(compact ? .top : .bottom, compact ? 56 : 90)
                        .transition(.move(edge: compact ? .top : .bottom).combined(with: .opacity))
                }
            }
            .animation(.spring(duration: 0.35), value: model.toast?.id)
    }

    private var publishTitle: String {
        guard let app = workbench.publishing else { return "" }
        return app.isPublic ? "Make \(app.title) private?" : "Make \(app.title) public?"
    }
}

private struct ToastView: View {
    @Environment(AppModel.self) private var model
    let toast: Toast

    var body: some View {
        HStack(spacing: 14) {
            Text(toast.message).font(.callout)
            if let label = toast.actionLabel, let action = toast.action {
                Button(label) {
                    model.toast = nil
                    Task { await action() }
                }
                .font(.callout.weight(.semibold))
            }
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 12)
        .themedSurface(Capsule())
        .shadow(color: .black.opacity(0.12), radius: 12, y: 4)
        .padding(.horizontal, 16)
    }
}

// MARK: pictures

/// An app's picture, or a tile coloured from its title with its initials.
struct AppPicture: View {
    let title: String
    let image: UIImage?
    var cornerRadius: CGFloat = 14

    private var initials: String {
        let words = title.split(whereSeparator: { !$0.isLetter && !$0.isNumber })
        return String(words.prefix(2).compactMap(\.first)).uppercased()
    }

    private var hue: Double {
        Double(title.unicodeScalars.reduce(0) { ($0 &* 31 &+ Int($1.value)) % 360 }) / 360
    }

    var body: some View {
        RoundedRectangle(cornerRadius: cornerRadius)
            .fill(LinearGradient(colors: [Color(hue: hue, saturation: 0.55, brightness: 0.85),
                                          Color(hue: hue, saturation: 0.75, brightness: 0.6)],
                                 startPoint: .topLeading, endPoint: .bottomTrailing))
            .aspectRatio(16 / 10, contentMode: .fit)
            .overlay {
                if let image {
                    Image(uiImage: image).resizable().scaledToFill()
                } else {
                    GeometryReader { g in
                        Text(initials)
                            .font(.system(size: g.size.height * 0.36, weight: .bold, design: .rounded))
                            .foregroundStyle(.white)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: cornerRadius))
            .overlay(RoundedRectangle(cornerRadius: cornerRadius).strokeBorder(.quaternary))
    }
}

/// Stars out of five.
struct Stars: View {
    let value: Double
    var size: CGFloat = 12

    var body: some View {
        HStack(spacing: 1) {
            ForEach(1...5, id: \.self) { n in
                Image(systemName: Double(n) <= value + 0.25 ? "star.fill" : Double(n) - 0.5 <= value + 0.25 ? "star.leadinghalf.filled" : "star")
            }
        }
        .font(.system(size: size))
        .foregroundStyle(.orange)
        .accessibilityElement()
        .accessibilityLabel(String(format: String(localized: "%.1f stars"), value))
    }
}

// MARK: versions

/// Every saved version of an app: compare one with the version before it, or make it current.
struct VersionsView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let app: AppSummary
    @State private var list: VersionList?
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Group {
                if let list {
                    List(list.versions) { v in
 Group {
                        NavigationLink {
                            DiffView(app: app, version: v, versions: list.versions)
                        } label: {
                            VersionRow(version: v)
                        }
                    }
 .themedRows()
}
.themedScreen()
                } else if let error {
                    ContentUnavailableView("Could not load the versions", systemImage: "exclamationmark.triangle", description: Text(error))
                } else {
                    ProgressView()
                }
            }
            .navigationTitle("Versions of \(app.title)")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .task {
            do { list = try await model.call { try await $0.versions(app.id) } }
            catch { self.error = describe(error) }
        }
    }
}

private struct VersionRow: View {
    let version: VersionSummary

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text("Version \(version.version)").font(.headline)
                if version.current {
                    Text("Current").font(.caption.weight(.semibold))
                        .padding(.horizontal, 6).padding(.vertical, 2)
                        .background(.tint.opacity(0.15), in: Capsule())
                }
                Spacer()
                Text(version.created, format: .relative(presentation: .named)).font(.caption).foregroundStyle(.secondary)
            }
            // A restore made no change of its own: it says where it went back to, not the old request again.
            if version.kind == "restored", let from = version.restoredFrom {
                Text("Went back to version \(from)").font(.subheadline).foregroundStyle(.secondary)
            } else if !version.request.isEmpty {
                Text(version.request).font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
            }
            HStack(spacing: 8) {
                Text(version.kind.capitalized)
                if version.linesAdded > 0 { Text("+\(version.linesAdded)").foregroundStyle(.green) }
                if version.linesRemoved > 0 { Text("−\(version.linesRemoved)").foregroundStyle(.red) }
                if !version.model.isEmpty { Text(version.model) }
            }
            .font(.caption.monospacedDigit())
            .foregroundStyle(.secondary)
        }
        .padding(.vertical, 2)
    }
}

/// What a version changed, line by line, and trying it before making it current.
private struct DiffView: View {
    @Environment(AppModel.self) private var model
    let app: AppSummary
    let version: VersionSummary
    let versions: [VersionSummary]
    @State private var diff: VersionDiff?
    @State private var error: String?

    var body: some View {
        Group {
            if let diff {
                ScrollView([.vertical, .horizontal]) {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(Array(diff.lines.enumerated()), id: \.offset) { _, line in
                            DiffLine(line: line)
                        }
                    }
                    .padding(.vertical, 8)
                }
                .defaultScrollAnchor(.topLeading)
                .overlay {
                    if diff.lines.isEmpty { ContentUnavailableView("No changes", systemImage: "equal") }
                }
            } else if let error {
                ContentUnavailableView("Could not compare it", systemImage: "exclamationmark.triangle", description: Text(error))
            } else {
                ProgressView()
            }
        }
        .navigationTitle(diff?.against.map { "Version \(version.version) against \($0)" } ?? "Version \(version.version)")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if !version.current {
                ToolbarItem(placement: .primaryAction) {
                    NavigationLink("Try") { TryVersionView(app: app, version: version, versions: versions) }
                }
            }
        }
        .task {
            do { diff = try await model.call { try await $0.versionDiff(app.id, version: version.id) } }
            catch { self.error = describe(error) }
        }
    }
}

private struct DiffLine: View {
    let line: VersionDiff.Line

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(line.new.map(String.init) ?? line.old.map(String.init) ?? "")
                .frame(width: 36, alignment: .trailing)
                .foregroundStyle(.tertiary)
            Text(line.tag == "~" ? "⋯" : line.tag)
                .frame(width: 10)
                .foregroundStyle(color)
            Text(line.text.isEmpty ? " " : line.text)
                .fixedSize(horizontal: true, vertical: false)
        }
        .font(.caption.monospaced())
        .padding(.horizontal, 10)
        .padding(.vertical, 1)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(background)
    }

    private var color: Color {
        switch line.tag {
        case "+": .green
        case "-": .red
        default: .secondary
        }
    }

    private var background: Color {
        switch line.tag {
        case "+": .green.opacity(0.12)
        case "-": .red.opacity(0.12)
        case "~": .secondary.opacity(0.08)
        default: .clear
        }
    }
}

// MARK: recently deleted

/// Deleted apps and versions: restore them, or delete them for good.
struct DeletedList: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @State private var items: [DeletedItem]?
    @State private var purging: DeletedItem?
    @State private var purgeAll = false

    var body: some View {
        List {
 Group {
            ForEach(items ?? []) { item in
                VStack(alignment: .leading, spacing: 3) {
                    Text(item.title.isEmpty ? "Untitled" : item.title).font(.headline)
                    Text(item.versionId == nil
                         ? (item.versions > 1 ? "The app and its \(item.versions) versions" : "The app")
                         : "Version \(item.version ?? 0)")
                        .font(.subheadline).foregroundStyle(.secondary)
                    Text("Deleted \(item.deleted.formatted(.relative(presentation: .named)))")
                        .font(.caption).foregroundStyle(.tertiary)
                }
                .swipeActions(edge: .leading) {
                    Button("Restore") { Task { await restore(item) } }.tint(.blue)
                }
                .swipeActions(edge: .trailing) {
                    Button("Delete", role: .destructive) { purging = item }
                }
                .contextMenu {
                    Button { Task { await restore(item) } } label: { Label("Restore", systemImage: "arrow.uturn.backward") }
                    Button(role: .destructive) { purging = item } label: { Label("Delete for good", systemImage: "trash") }
                }
            }
        }
 .themedRows()
}
.themedScreen()
        .overlay {
            if items?.isEmpty == true {
                ContentUnavailableView("Nothing deleted", systemImage: "trash", description: Text("Deleted apps and versions wait here until you delete them for good."))
            } else if items == nil {
                ProgressView()
            }
        }
        .navigationTitle("Recently Deleted")
        .toolbar {
            if items?.isEmpty == false {
                ToolbarItem(placement: .primaryAction) {
                    Button("Delete All", role: .destructive) { purgeAll = true }
                }
            }
        }
        .confirmationDialog("Delete \(purging?.title ?? "it") for good?", isPresented: Binding(get: { purging != nil }, set: { if !$0 { purging = nil } }), titleVisibility: .visible, presenting: purging) { item in
            Button("Delete for good", role: .destructive) {
                Task {
                    await model.perform(String(localized: "Could not delete it")) { try await model.call { try await $0.purge(item.appId, version: item.versionId) } }
                    await load()
                }
            }
        } message: { _ in Text("This cannot be undone.") }
        .confirmationDialog("Delete everything here for good?", isPresented: $purgeAll, titleVisibility: .visible) {
            Button("Delete All", role: .destructive) {
                Task {
                    await model.perform(String(localized: "Could not delete them")) { _ = try await model.call { try await $0.purgeAll() } }
                    await load()
                }
            }
        } message: { Text("This cannot be undone.") }
        .refreshable { await load() }
        .task { await load() }
    }

    private func load() async {
        items = (try? await model.call { try await $0.deletedItems() }) ?? []
    }

    private func restore(_ item: DeletedItem) async {
        await workbench.restore(item)
        await load()
    }
}

// MARK: discover

/// The apps other people on the server share, with their pictures and ratings.
struct DiscoverList: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    /// Rows choose a public app (iPad: shown beside); without, they push its page.
    var choose: ((PublicApp) -> Void)?
    @State private var pager = PublicPager()
    @State private var search = ""
    @State private var hideMine = false
    @AppStorage("gallery.sort") private var sort = GallerySort.recent

    private var query: PublicQuery { PublicQuery(q: search, sort: sort, hideMine: hideMine) }
    private var shown: [PublicApp] { pager.apps ?? [] }
    private var error: String? { pager.error }

    var body: some View {
        List {
 Group {
            ForEach(shown) { app in
                Group {
                    if let choose {
                        Button { choose(app) } label: { PublicRow(app: app) }
                            .buttonStyle(.plain)
                            .listRowBackground(workbench.publicApp?.id == app.id ? Color.accentColor.opacity(0.15) : nil)
                    } else {
                        NavigationLink { PublicAppPage(app: app) } label: { PublicRow(app: app) }
                    }
                }
                .onAppear { pager.reached(app, model: model) }
            }
        }
 .themedRows()
}
.themedScreen()
        .searchable(text: $search, prompt: "Search shared apps")
        .overlay {
            if let error {
                ContentUnavailableView {
                    Label("Could not load the shared apps", systemImage: "exclamationmark.triangle")
                } description: { Text(error) } actions: {
                    Button("Try again") { Task { await load() } }
                }
            } else if pager.apps == nil {
                ProgressView()
            } else if shown.isEmpty {
                ContentUnavailableView("Nothing shared yet", systemImage: "globe",
                                       description: Text("Apps people on this server make public appear here."))
            }
        }
        .navigationTitle("Discover")
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Toggle(isOn: $hideMine) { Label("Hide mine", systemImage: "person.crop.circle.badge.minus") }
                    .toggleStyle(.button)
            }
            ToolbarItem(placement: .primaryAction) {
                Menu {
                    Picker("Sort", selection: $sort) { ForEach(GallerySort.allCases) { Text($0.label).tag($0) } }
                } label: { Label("Sort", systemImage: "arrow.up.arrow.down") }
            }
        }
        .refreshable { await load() }
        .task(id: query) { await pager.loadSoon(query, model: model) }
    }

    private func load() async {
        await pager.load(query, model: model)
    }
}

/// The public apps the server has answered so far for a query: a page at a time, the next
/// when the last one comes into view.
@MainActor
@Observable
final class PublicPager {
    private(set) var apps: [PublicApp]?
    private(set) var total = 0
    private(set) var designs: [String] = []
    private(set) var error: String?
    private var query = PublicQuery()
    private var next: String?
    private var loadingMore = false

    func load(_ query: PublicQuery, model: AppModel) async {
        self.query = query
        do {
            let page = try await model.call { try await $0.publicPage(query) }
            guard query == self.query else { return } // another question was asked since
            apps = page.apps
            next = page.next
            total = page.total
            designs = page.designs
            error = nil
        } catch {
            if query == self.query, !Task.isCancelled { self.error = describe(error) }
        }
    }

    /// `load` a moment after a filter changed (the first time at once), so typing asks only once.
    func loadSoon(_ query: PublicQuery, model: AppModel) async {
        if apps != nil {
            try? await Task.sleep(for: .milliseconds(300))
            if Task.isCancelled { return }
        }
        await load(query, model: model)
    }

    /// `app` came into view: when it is the last one, ask for the next page.
    func reached(_ app: PublicApp, model: AppModel) {
        guard app.id == apps?.last?.id, let cursor = next, !loadingMore else { return }
        loadingMore = true
        let query = query
        Task {
            defer { loadingMore = false }
            guard let page = try? await model.call({ try await $0.publicPage(query, cursor: cursor) }),
                  query == self.query else { return }
            let had = Set((apps ?? []).map(\.id)) // apps move while you scroll: never one twice
            apps = (apps ?? []) + page.apps.filter { !had.contains($0.id) }
            next = page.next
            total = page.total
        }
    }
}

/// Pictures of public apps, fetched once per picture revision.
@MainActor
enum PublicThumbs {
    private static var cache: [String: UIImage] = [:]

    static func image(for app: PublicApp, model: AppModel) async -> UIImage? {
        let key = "\(app.id)#\(app.thumbRev ?? "")"
        if let hit = cache[key] { return hit }
        var url = app.thumb
        if url == nil, app.thumbRev != nil {
            url = try? await model.call { try await $0.publicThumb(owner: app.owner, id: app.appId) }
        }
        guard let url, let image = Thumbnail.image(fromDataURL: url) else { return nil }
        cache[key] = image
        return image
    }
}

private struct PublicRow: View {
    @Environment(AppModel.self) private var model
    let app: PublicApp
    @State private var image: UIImage?

    var body: some View {
        HStack(spacing: 12) {
            AppPicture(title: app.title, image: image, cornerRadius: 8).frame(width: 88)
            VStack(alignment: .leading, spacing: 3) {
                Text(app.title).font(.headline).lineLimit(1)
                HStack(spacing: 6) {
                    Text(app.mine ? "Yours" : app.ownerName).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
                    Text(Category.name(app.category ?? "other"))
                        .font(.caption2)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 1)
                        .background(Capsule().strokeBorder(.tertiary))
                        .foregroundStyle(.secondary)
                }
                if model.ratingsOn, app.ratings > 0 {
                    HStack(spacing: 4) {
                        Stars(value: app.rating, size: 10)
                        Text("(\(app.ratings))").font(.caption2).foregroundStyle(.secondary)
                    }
                }
            }
            Spacer(minLength: 0)
            CommentsButton(app: app)
        }
        .padding(.vertical, 2)
        .contentShape(Rectangle())
        .task(id: app.thumbRev) { image = await PublicThumbs.image(for: app, model: model) }
    }
}

/// A public app's page: its picture, who made it, its ratings (and yours), and Open.
struct PublicAppPage: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    let app: PublicApp
    @State private var image: UIImage?
    @State private var ratings: [AppRating] = []
    @State private var myStars = 0
    @State private var myComment = ""
    @State private var opening = false

    var body: some View {
        List {
 Group {
            Section {
                AppPicture(title: app.title, image: image, cornerRadius: 12)
                    .listRowInsets(EdgeInsets())
                    .listRowBackground(Color.clear)
            }
            Section {
                VStack(alignment: .leading, spacing: 6) {
                    Text(app.title).font(.title2.bold())
                    // An old account may have no name: then no line, never the address.
                    if app.mine || !app.ownerName.isEmpty {
                        Text(app.mine ? "Yours, shared with everyone on this server" : "By \(app.ownerName)").foregroundStyle(.secondary)
                    }
                    if let about = app.about {
                        Text(about).font(.callout).padding(.top, 4)
                    }
                    if !app.prompt.isEmpty {
                        Text(app.prompt).font(.callout).foregroundStyle(app.about == nil ? .primary : .secondary).padding(.top, 4)
                    }
                }
                .padding(.vertical, 4)
                Button {
                    opening = true
                    workbench.open(app)
                } label: {
                    Label(app.mine ? "Open" : "Open a copy", systemImage: "arrow.up.forward.app")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .disabled(opening)
                .listRowBackground(Color.clear)
                .listRowInsets(EdgeInsets())
            } footer: {
                if !app.mine { Text("The copy is yours: changing it never changes the original, and it starts out private.") }
            }
            if model.ratingsOn {
                if !app.mine {
                    Section("Your rating") {
                        HStack {
                            ForEach(1...5, id: \.self) { n in
                                Button { myStars = n } label: {
                                    Image(systemName: n <= myStars ? "star.fill" : "star").font(.title2).foregroundStyle(.orange)
                                }
                                .buttonStyle(.borderless)
                                .accessibilityLabel("\(n) stars")
                            }
                        }
                        TextField("A comment (optional)", text: $myComment, axis: .vertical).lineLimit(1...4)
                        HStack {
                            Button("Save rating") { Task { await rate(myStars) } }.disabled(myStars == 0)
                            if ratings.contains(where: \.mine) {
                                Spacer()
                                Button("Remove", role: .destructive) { Task { await rate(0) } }
                            }
                        }
                        .buttonStyle(.borderless)
                    }
                }
                Section {
                    if ratings.isEmpty {
                        Text("No ratings yet.").foregroundStyle(.secondary)
                    }
                    ForEach(ratings, id: \.self) { r in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack {
                                Stars(value: Double(r.stars))
                                Text(r.mine ? "You" : r.userName).font(.subheadline.weight(.semibold))
                            }
                            if !r.comment.isEmpty { Text(r.comment).font(.callout) }
                        }
                    }
                } header: {
                    HStack {
                        Text("Ratings")
                        if app.ratings > 0 { Stars(value: app.rating, size: 10); Text("(\(app.ratings))") }
                    }
                }
            }
        }
 .themedRows()
}
.themedScreen()
        .navigationTitle(app.title)
        .navigationBarTitleDisplayMode(.inline)
        .task(id: app.id) {
            opening = false
            image = await PublicThumbs.image(for: app, model: model)
            await loadRatings()
        }
    }

    private func loadRatings() async {
        guard model.ratingsOn else { return }
        ratings = (try? await model.call { try await $0.ratings(owner: app.owner, id: app.appId) }) ?? []
        if let mine = ratings.first(where: \.mine) {
            myStars = mine.stars
            myComment = mine.comment
        }
    }

    private func rate(_ stars: Int) async {
        await model.perform(String(localized: "Could not save the rating")) {
            try await model.call { try await $0.rate(owner: app.owner, id: app.appId, stars: stars, comment: myComment) }
            if stars == 0 { myStars = 0; myComment = "" }
            model.show(stars == 0 ? String(localized: "Rating removed.") : String(localized: "Thanks for rating it."))
            await loadRatings()
        }
    }
}
