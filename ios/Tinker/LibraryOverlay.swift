import SwiftUI

// The iPad's library, over the stage as on the desktop (ui/js/commands/my-apps.js
// and discover.js): My apps and the Gallery, each a card with a filter, a
// category menu and a gallery or list view. The phone keeps its tabs.

/// A card over the dimmed stage. A tap outside it, ✕ or Esc closes it.
struct OverlayCard<Content: View>: View {
    @Environment(Workbench.self) private var workbench
    @Environment(\.palette) private var palette
    @ViewBuilder let content: Content

    var body: some View {
        ZStack {
            Color.black.opacity(0.35)
                .ignoresSafeArea()
                .onTapGesture { close() }
                .accessibilityHidden(true)
            content
                .background(palette?.bg ?? Color(.systemBackground))
                .clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 22, style: .continuous).strokeBorder(.quaternary))
                .shadow(color: .black.opacity(0.25), radius: 30, y: 10)
                .padding(.horizontal, 24)
                .padding(.vertical, 20)
                .frame(maxWidth: 1400)
        }
    }

    private func close() {
        withAnimation(.snappy(duration: 0.25)) { workbench.overlay = nil }
    }
}

/// The card's top: its heading, a line under it, its own buttons, and ✕.
private struct OverlayHeader<Actions: View>: View {
    @Environment(Workbench.self) private var workbench
    let title: LocalizedStringKey
    let subtitle: String
    @ViewBuilder var actions: Actions

    var body: some View {
        HStack(alignment: .top) {
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.largeTitle.weight(.semibold))
                Text(subtitle).font(.title3).foregroundStyle(.secondary)
            }
            Spacer()
            HStack(spacing: 18) {
                actions
                Button {
                    withAnimation(.snappy(duration: 0.25)) { workbench.overlay = nil }
                } label: {
                    Image(systemName: "xmark").font(.title3.weight(.medium))
                }
                .keyboardShortcut(.cancelAction)
                .accessibilityLabel("Close")
                .accessibilityIdentifier("overlay-close")
            }
            .foregroundStyle(.secondary)
        }
    }
}

/// The filter, the category menu, and gallery or list.
private struct OverlayBar: View {
    let prompt: LocalizedStringKey
    @Binding var search: String
    @Binding var category: String
    @Binding var grid: Bool
    /// Extra pills (Show, Sort) between the category menu and the view switch.
    var extras: AnyView?
    @FocusState private var focused: Bool

    var body: some View {
        // One row where it fits; on a narrower window (an opened iPhone Duo, a small iPad) the
        // filter takes a row of its own, so the menus do not squeeze it to nothing.
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) {
                field.frame(minWidth: 220)
                menus
            }
            VStack(alignment: .leading, spacing: 10) {
                field
                HStack(spacing: 12) {
                    menus
                    Spacer(minLength: 0)
                }
            }
        }
    }

    private var field: some View {
        TextField(prompt, text: $search)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .focused($focused)
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
            .themedSurface(RoundedRectangle(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(focused ? Color.accentColor : .clear, lineWidth: 1.5))
            .accessibilityIdentifier("library-filter")
    }

    @ViewBuilder private var menus: some View {
        Menu {
            Picker("Category", selection: $category) {
                Text("All categories").tag("")
                ForEach(Category.byName, id: \.self) { Text(Category.name($0)).tag($0) }
            }
        } label: {
            HStack {
                Text(category.isEmpty ? String(localized: "All categories") : Category.name(category))
                Spacer(minLength: 12)
                Image(systemName: "chevron.down").font(.caption.weight(.semibold))
            }
            .frame(width: 190)
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
            .themedSurface(RoundedRectangle(cornerRadius: 12))
        }
        .foregroundStyle(.primary)
        .accessibilityLabel("Category")
        extras
        Picker("View", selection: $grid) {
            Image(systemName: "square.grid.2x2").accessibilityLabel("Gallery").tag(true)
            Image(systemName: "list.bullet").accessibilityLabel("List").tag(false)
        }
        .pickerStyle(.segmented)
        .frame(width: 110)
    }
}

/// A section's heading, in small capitals as on the desktop.
private struct SectionTitle: View {
    let text: LocalizedStringKey
    var body: some View {
        Text(text).font(.subheadline.weight(.semibold)).textCase(.uppercase).foregroundStyle(.secondary)
            .tracking(1)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.top, 8)
    }
}

// MARK: My apps

struct MyAppsOverlay: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @AppStorage("library.grid") private var grid = true
    @AppStorage("library.category") private var category = ""
    @AppStorage("library.sort") private var sort = AppSort.recent
    @AppStorage("library.kind") private var kind = AppKind.all
    @State private var search = ""

    private func matches(_ a: AppSummary) -> Bool {
        kind.allows(a) && (category.isEmpty || (a.category ?? "other") == category)
            && (search.isEmpty || a.title.localizedCaseInsensitiveContains(search) || a.prompt.localizedCaseInsensitiveContains(search))
    }

    var body: some View {
        @Bindable var workbench = workbench
        let shown = sort.sorted(model.apps.filter(matches))
        // "Most used": apps opened more than once, up to five; only with all categories.
        let most = category.isEmpty
            ? Array(shown.filter { $0.useCount > 1 }.sorted { ($0.useCount, $0.lastUsedAt) > ($1.useCount, $1.lastUsedAt) }.prefix(5))
            : []
        NavigationStack(path: $workbench.overlayPath) {
            VStack(alignment: .leading, spacing: 18) {
                OverlayHeader(title: "My apps", subtitle: model.apps.count == 1
                              ? String(localized: "1 saved app") : String(localized: "\(model.apps.count) saved apps")) {
                    Menu {
                        if model.config.role.usesTools {
                            Button { workbench.overlayPath = [.deleted] } label: { Label("Recently Deleted", systemImage: "trash") }
                        }
                        Button { workbench.showLayouts = true } label: { Label("Layouts", systemImage: "rectangle.3.group") }
                        if model.config.role.usesModel { Button { workbench.showChat = true } label: { Label("Ask a question…", systemImage: "bubble.left.and.text.bubble.right") } }
                        if model.config.role.usesTools {
                            Button { workbench.showFiles = true } label: { Label("Stored Files", systemImage: "doc.on.doc") }
                        }
                        if model.config.role.createsApps {
                            Button { workbench.importing = true } label: { Label("Open a file…", systemImage: "doc.badge.plus") }
                        }
                        Divider()
                        Button { Task { await model.refresh() } } label: { Label("Refresh", systemImage: "arrow.clockwise") }
                    } label: {
                        Image(systemName: "ellipsis").font(.title3)
                    }
                    .accessibilityLabel("Library options")
                }
                OverlayBar(prompt: "Filter by name or request…", search: $search, category: $category, grid: $grid,
                           extras: AnyView(HStack(spacing: 12) {
                               PickerPill(title: "Show", selection: $kind, label: { $0.label })
                               PickerPill(title: "Sort", selection: $sort, label: { $0.label })
                           }))
                if model.offline {
                    Label("Offline: the apps kept on this device", systemImage: "wifi.slash")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("offline")
                }
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 16) {
                        if !most.isEmpty {
                            SectionTitle(text: "Most used")
                            tiles(most)
                        }
                        let mine = shown.filter { $0.downloaded != true }
                        if !mine.isEmpty {
                            SectionTitle(text: "My apps")
                            tiles(mine)
                        }
                        let downloaded = shown.filter { $0.downloaded == true }
                        if !downloaded.isEmpty {
                            SectionTitle(text: "Downloaded apps")
                            tiles(downloaded)
                        }
                    }
                    .padding(.bottom, 20)
                }
                .scrollDismissesKeyboard(.interactively)
                .refreshable { await model.refresh() }
                .overlay { empty(shown) }
            }
            .padding(.horizontal, 32)
            .padding(.top, 28)
            .toolbar(.hidden, for: .navigationBar)
            .navigationDestination(for: Workbench.OverlayPage.self) { _ in
                DeletedList().toolbar(.visible, for: .navigationBar)
            }
        }
        .accessibilityIdentifier("my-apps")
    }

    @ViewBuilder private func tiles(_ apps: [AppSummary]) -> some View {
        if grid {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 230, maximum: 360), spacing: 20)], spacing: 20) {
                ForEach(apps) { LibraryTile(app: $0, grid: true) }
            }
        } else {
            LazyVStack(spacing: 10) {
                ForEach(apps) { LibraryTile(app: $0, grid: false) }
            }
        }
    }

    @ViewBuilder private func empty(_ shown: [AppSummary]) -> some View {
        if shown.isEmpty {
            if let e = model.listError, model.apps.isEmpty {
                ContentUnavailableView {
                    Label("Could not load apps", systemImage: "exclamationmark.triangle")
                } description: { Text(e) } actions: {
                    Button("Try again") { Task { await model.refresh() } }
                }
            } else if model.isRefreshing && model.apps.isEmpty {
                ProgressView()
            } else if model.apps.isEmpty {
                ContentUnavailableView("No saved apps yet", systemImage: "tray",
                                       description: Text("Everything you build is saved here."))
            } else {
                ContentUnavailableView("Nothing matches the filter.", systemImage: "magnifyingglass")
            }
        }
    }
}

/// An app in My apps: its picture, name, how often it was opened, its request,
/// its category, and delete.
private struct LibraryTile: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    let app: AppSummary
    let grid: Bool
    @State private var confirmDelete = false

    private var title: String { app.title.isEmpty ? String(localized: "Untitled") : app.title }

    private var opened: String {
        let when = app.lastUsed.formatted(.relative(presentation: .named))
        return app.useCount > 1 ? String(localized: "opened \(app.useCount)× · \(when)") : when
    }

    var body: some View {
        Group {
            if grid {
                VStack(alignment: .leading, spacing: 10) {
                    AppPicture(title: title, image: model.thumbs[app.id], cornerRadius: 10)
                    text
                    Spacer(minLength: 0)
                    foot
                }
                .padding(14)
            } else {
                HStack(spacing: 16) {
                    AppPicture(title: title, image: model.thumbs[app.id], cornerRadius: 8).frame(width: 120)
                    text
                    Spacer(minLength: 12)
                    foot
                }
                .padding(10)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(RoundedRectangle(cornerRadius: 16).strokeBorder(.quaternary))
        .contentShape(RoundedRectangle(cornerRadius: 16))
        .onTapGesture { workbench.open(app) }
        .hoverEffect(.lift)
        .contextMenu { AppMenuItems(app: app) }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("library-app-\(app.title)")
        .accessibilityAction { workbench.open(app) }
        .alert(Text("Delete “\(title)”?"), isPresented: $confirmDelete) {
            Button("Delete", role: .destructive) { Task { await workbench.delete(app) } }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("You can restore it from Recently Deleted.")
        }
    }

    private var text: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Text(title).font(.title3.weight(.medium)).lineLimit(1)
                if app.isPublic {
                    Image(systemName: "globe").foregroundStyle(.tint).accessibilityLabel("Public")
                }
                if app.isLocked {
                    Image(systemName: "lock.fill").foregroundStyle(.secondary)
                        .accessibilityLabel("Locked: it stays as it is until you choose Edit")
                        .help("Locked: it stays as it is until you choose Edit")
                }
            }
            Text(opened).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
            Text(app.prompt.components(separatedBy: " → ").first ?? "")
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .lineLimit(2, reservesSpace: grid)
        }
    }

    private var foot: some View {
        HStack {
            Menu {
                Picker("Category", selection: Binding(
                    get: { app.category ?? "other" },
                    set: { c in Task { await model.setCategory(app, c) } })) {
                    ForEach(Category.ids, id: \.self) { Text(Category.name($0)).tag($0) }
                }
            } label: {
                HStack(spacing: 8) {
                    Text(Category.name(app.category ?? "other"))
                    Image(systemName: "chevron.down").font(.caption2.weight(.semibold))
                }
                .font(.subheadline)
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .background(RoundedRectangle(cornerRadius: 8).strokeBorder(.tertiary))
            }
            .foregroundStyle(.primary)
            .accessibilityLabel("Category")
            if grid { Spacer() }
            Button { confirmDelete = true } label: {
                Image(systemName: "xmark")
                    .font(.caption.weight(.semibold))
                    .frame(width: 30, height: 30)
                    .background(Circle().fill(.quaternary))
            }
            .buttonStyle(.plain)
            .foregroundStyle(.secondary)
            .accessibilityLabel("Delete this app")
        }
    }
}

// MARK: the Gallery

struct GalleryOverlay: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @AppStorage("library.grid") private var grid = true
    @AppStorage("gallery.category") private var category = ""
    @AppStorage("gallery.hideMine") private var hideMine = false
    @AppStorage("gallery.sort") private var sort = GallerySort.recent
    @State private var search = ""
    /// "" is all of them, "none" the apps without one, otherwise "ds:" and its name.
    @State private var design = ""
    @State private var pager = PublicPager()
    @State private var path: [PublicApp] = []

    private var query: PublicQuery {
        PublicQuery(q: search, category: category, design: design, sort: sort, hideMine: hideMine)
    }
    private var designs: [String] { pager.designs }
    private var shown: [PublicApp] { pager.apps ?? [] }
    private var error: String? { pager.error }

    var body: some View {
        NavigationStack(path: $path) {
            VStack(alignment: .leading, spacing: 18) {
                OverlayHeader(title: "Discover public apps",
                              subtitle: String(localized: "\(pager.total) shown. Opening someone else’s app copies it into your library.")) {
                    if !designs.isEmpty {
                        Menu {
                            Picker("Design system", selection: $design) {
                                Text("All design systems").tag("")
                                ForEach(designs, id: \.self) { Text($0).tag("ds:\($0)") }
                                Text("None").tag("none")
                            }
                        } label: {
                            Label("Design system", systemImage: design.isEmpty ? "paintpalette" : "paintpalette.fill")
                                .labelStyle(.iconOnly)
                        }
                        .accessibilityLabel("Design system")
                    }
                    Toggle(isOn: $hideMine) { Label("Hide my apps", systemImage: "person.crop.circle.badge.minus") }
                        .toggleStyle(.button)
                        .labelStyle(.iconOnly)
                        .accessibilityLabel("Hide my apps")
                }
                OverlayBar(prompt: "Filter by name, request or person…", search: $search, category: $category, grid: $grid,
                           extras: AnyView(PickerPill(title: "Sort", selection: $sort, label: { $0.label })))
                ScrollView {
                    Group {
                        if grid {
                            LazyVGrid(columns: [GridItem(.adaptive(minimum: 230, maximum: 360), spacing: 20)], spacing: 20) {
                                ForEach(shown) { a in tile(a) }
                            }
                        } else {
                            LazyVStack(spacing: 10) {
                                ForEach(shown) { a in tile(a) }
                            }
                        }
                    }
                    .padding(.bottom, 20)
                }
                .refreshable { await load() }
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
            }
            .padding(.horizontal, 32)
            .padding(.top, 28)
            .toolbar(.hidden, for: .navigationBar)
            .navigationDestination(for: PublicApp.self) { a in
                PublicAppPage(app: a).toolbar(.visible, for: .navigationBar)
            }
        }
        .accessibilityIdentifier("gallery")
        .task(id: query) { await pager.loadSoon(query, model: model) }
    }

    private func tile(_ a: PublicApp) -> some View {
        Button { path.append(a) } label: { GalleryTile(app: a, grid: grid) }
            .buttonStyle(.plain)
            .hoverEffect(.lift)
            .accessibilityIdentifier("gallery-app-\(a.title)")
            // The comments button: all of the app's comments, without opening its page.
            .overlay(alignment: .topTrailing) { CommentsButton(app: a).background(.regularMaterial, in: Circle()).padding(8) }
            .onAppear { pager.reached(a, model: model) }
    }

    private func load() async {
        await pager.load(query, model: model)
    }
}

/// A public app in the Gallery: its picture, name, stars, who made it, its request.
private struct GalleryTile: View {
    @Environment(AppModel.self) private var model
    let app: PublicApp
    let grid: Bool
    @State private var image: UIImage?

    var body: some View {
        Group {
            if grid {
                VStack(alignment: .leading, spacing: 10) {
                    AppPicture(title: app.title, image: image, cornerRadius: 10)
                    text
                    Spacer(minLength: 0)
                }
                .padding(14)
            } else {
                HStack(spacing: 16) {
                    AppPicture(title: app.title, image: image, cornerRadius: 8).frame(width: 120)
                    text
                    Spacer(minLength: 0)
                }
                .padding(10)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(RoundedRectangle(cornerRadius: 16).strokeBorder(.quaternary))
        .contentShape(RoundedRectangle(cornerRadius: 16))
        .task(id: app.thumbRev) { image = await PublicThumbs.image(for: app, model: model) }
        .accessibilityElement(children: .combine)
    }

    private var text: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                Text(app.title).font(.title3.weight(.medium)).lineLimit(1)
                Text(Category.name(app.category ?? "other"))
                    .font(.caption)
                    .padding(.horizontal, 7)
                    .padding(.vertical, 2)
                    .background(Capsule().strokeBorder(.tertiary))
                    .foregroundStyle(.secondary)
            }
            if model.ratingsOn, app.ratings > 0 {
                HStack(spacing: 4) {
                    Stars(value: app.rating, size: 11)
                    Text("(\(app.ratings))").font(.caption).foregroundStyle(.secondary)
                }
            }
            Text(verbatim: [app.mine ? String(localized: "You") : app.ownerName, Date(timeIntervalSince1970: TimeInterval(app.updated)).formatted(.relative(presentation: .named))].filter { !$0.isEmpty }.joined(separator: " · "))
                .font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
            Text(app.blurb)
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .lineLimit(2, reservesSpace: grid)
        }
    }
}
