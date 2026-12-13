import SwiftUI

/// After sign-in: the iPad workspace on a wide screen, the phone tabs on a
/// narrow one (an iPhone, or an iPad in Slide Over or a narrow Split View).
/// What is open lives in the `Workbench`, so it survives the switch.
struct MainView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.colorScheme) private var scheme
    @State private var workbench: Workbench
    /// The saved app this window was opened on (Open in New Window).
    let opening: Int?

    init(model: AppModel, opening: Int? = nil) {
        _workbench = State(initialValue: Workbench(model: model))
        self.opening = opening
    }

    var body: some View {
        Group {
            if sizeClass == .regular { WorkspaceView() } else { PhoneView() }
        }
        .task {
            if let opening, let app = model.apps.first(where: { $0.id == opening }) { workbench.open(app) }
        }
        .onAppear { workbench.wide = sizeClass == .regular }
        .onChange(of: sizeClass) { _, c in workbench.layoutChanged(wide: c == .regular) }
        .modifier(LibraryChrome())
        .modifier(UpdatePrompt())
        .environment(workbench)
        .focusedSceneValue(\.workbench, workbench)
    }
}

// MARK: iPad

/// The stage, with the other open apps in a rail beside it. My apps and the
/// Gallery open over it (LibraryOverlay.swift), as on the desktop.
private struct WorkspaceView: View {
    @Environment(Workbench.self) private var workbench
    /// Settings: show the other open apps in a rail beside the stage.
    @AppStorage("rail") private var rail = true

    var body: some View {
        ZStack {
            HStack(spacing: 0) {
                // The other open apps, parked (multitasking).
                if rail && !workbench.fullScreen && !workbench.parked.isEmpty {
                    TaskRail().transition(.move(edge: .leading))
                }
                NavigationStack {
                    if let selection = workbench.selection {
                        stage(for: selection).id("\(selection)-\(workbench.reloads)")
                    } else {
                        EmptyStage()
                    }
                }
            }
            .animation(.snappy, value: workbench.parked)
            .environment(\.wideStage, true)
            .accessibilityHidden(workbench.overlay != nil)
            if let overlay = workbench.overlay {
                OverlayCard {
                    switch overlay {
                    case .apps: MyAppsOverlay()
                    case .gallery: GalleryOverlay()
                    case .groups: GroupsOverlay()
                    }
                }
                .transition(.opacity.combined(with: .scale(scale: 0.98)))
                .zIndex(1)
            }
        }
        // The person's avatar in the bottom-left corner (over the rail, or beside the message box,
        // which keeps clear of it); not over My apps or the Gallery, nor an app on the whole screen.
        .overlay(alignment: .bottomLeading) {
            if workbench.overlay == nil && !workbench.fullScreen {
                AvatarCorner(margin: EdgeInsets(top: 0, leading: 19, bottom: 17, trailing: 0))
            }
        }
        .animation(.snappy(duration: 0.25), value: workbench.overlay)
        .onChange(of: workbench.selection) { _, _ in workbench.exitFullScreen() }
    }

    @ViewBuilder private func stage(for d: Workbench.Destination) -> some View {
        switch d {
        case .new:
            StageView(session: workbench.session(for: d))
        case .app(let id):
            StageView(session: workbench.session(for: d), app: workbench.summary(id))
        }
    }
}

private struct EmptyStage: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench

    var body: some View {
        ContentUnavailableView {
            Label("Choose an app", systemImage: "square.grid.2x2")
        } description: {
            Text("Open one from My apps, or describe a new one.")
        } actions: {
            Button("My apps") { workbench.showLibrary(.all) }.buttonStyle(.bordered)
            if model.config.role.usesModel {
                Button("New app") { workbench.newApp() }.buttonStyle(.borderedProminent)
            }
        }
    }
}

// MARK: phone

/// Tabs: the library to read and run apps in (full screen), Discover, and a
/// stage for making new ones.
private struct PhoneView: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @State private var search = ""

    var body: some View {
        @Bindable var workbench = workbench
        TabView(selection: $workbench.phoneTab) {
            NavigationStack {
                AppList(wide: false, search: $search, selection: Binding(
                    get: { nil },
                    set: { d in
                        if case .app(let id)? = d, let app = workbench.summary(id) { workbench.open(app) }
                    }))
                    .navigationTitle("Apps")
                    .toolbar {
                        ToolbarItem(placement: .topBarLeading) {
                            Menu {
                                if model.config.role.usesTools {
                                    Button { workbench.showDeleted = true } label: { Label("Recently Deleted", systemImage: "trash") }
                                }
                                Button { workbench.showLayouts = true } label: { Label("Layouts", systemImage: "rectangle.3.group") }
                                if model.config.role.usesModel { Button { workbench.showChat = true } label: { Label("Ask a question…", systemImage: "bubble.left.and.text.bubble.right") } }
                                if model.config.role.usesTools {
                                    Button { workbench.showFiles = true } label: { Label("Stored Files", systemImage: "doc.on.doc") }
                                }
                                if model.config.role.createsApps {
                                    Button { workbench.importing = true } label: { Label("Open a file…", systemImage: "doc.badge.plus") }
                                }
                            } label: { Image(systemName: "ellipsis") }
                            .accessibilityLabel("Library options")
                        }
                        ToolbarItem(placement: .topBarTrailing) { AccountMenu() }
                    }
                    .navigationDestination(isPresented: $workbench.showDeleted) { DeletedList() }
            }
            .modifier(AvatarBand())
            .tabItem { Label("Library", systemImage: "books.vertical") }
            .tag(Workbench.PhoneTab.library)

            if !model.onDevice {
                NavigationStack {
                    DiscoverList()
                }
                .modifier(AvatarBand())
                .tabItem { Label("Discover", systemImage: "globe") }
                .tag(Workbench.PhoneTab.discover)
            }

            if !model.onDevice && model.config.role.createsApps {
                GroupsTab()
                    .modifier(AvatarBand())
                    .tabItem { Label("Groups", systemImage: "person.3") }
                    .tag(Workbench.PhoneTab.groups)
            }

            if model.config.role.usesModel {
                NavigationStack {
                    StageView(session: workbench.session(for: workbench.newDestination))
                        .id(workbench.newDestination)
                        .toolbar {
                            ToolbarItem(placement: .topBarLeading) {
                                Button { workbench.newApp() } label: { Image(systemName: "square.and.pencil") }
                                    .accessibilityLabel("Start over")
                            }
                        }
                }
                .modifier(AvatarBand())
                .tabItem { Label("New", systemImage: "plus.bubble") }
                .tag(Workbench.PhoneTab.new)
            }
        }
        .fullScreenCover(item: $workbench.phoneApp) { app in
            StageView(session: workbench.session(for: .app(app.id)), app: app, style: .immersive)
                .id(workbench.reloads)
                .environment(workbench)
                .modifier(LibraryChrome())
        }
    }
}

/// The person's avatar at the left, just above the tab bar, in a band of its own so it covers
/// neither a tab, the last row of a list nor the message box.
private struct AvatarBand: ViewModifier {
    func body(content: Content) -> some View {
        content.safeAreaInset(edge: .bottom, alignment: .leading, spacing: 0) {
            AvatarCorner(margin: EdgeInsets(top: 8, leading: 16, bottom: 6, trailing: 0), size: 40)
        }
    }
}

// MARK: shared

/// The saved apps for the current view: a list, or (in the iPad workspace) a grid.
private struct AppList: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @AppStorage("library.grid") private var grid = false
    /// In the iPad workspace (the column itself reports a compact width): the
    /// grid is offered, and New app is in the sidebar instead.
    let wide: Bool
    @Binding var search: String
    @Binding var selection: Workbench.Destination?

    @AppStorage("library.sort") private var sort = AppSort.recent
    @AppStorage("library.kind") private var kind = AppKind.all

    private var apps: [AppSummary] { sort.sorted(workbench.apps(matching: search).filter(kind.allows)) }

    var body: some View {
        Group {
            if grid && wide { gridView } else { listView }
        }
        .themedScreen()
        .searchable(text: $search, prompt: "Search apps")
        .refreshable { await model.refresh() }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Picker("Show", selection: $kind) { ForEach(AppKind.allCases) { Text($0.label).tag($0) } }
                    Picker("Sort", selection: $sort) { ForEach(AppSort.allCases) { Text($0.label).tag($0) } }
                } label: { Image(systemName: "arrow.up.arrow.down") }
                    .accessibilityLabel("Sort and show")
            }
            if wide {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { grid.toggle() } label: { Image(systemName: grid ? "list.bullet" : "square.grid.2x2") }
                        .accessibilityLabel(grid ? "Show as a list" : "Show as a grid")
                }
            }
        }
        .overlay { emptyState }
        .safeAreaInset(edge: .top) {
            if model.offline {
                Label("Offline: the apps kept on this device", systemImage: "wifi.slash")
                    .font(.footnote)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(.thinMaterial, in: Capsule())
                    .padding(.top, 4)
                    .accessibilityIdentifier("offline")
            }
        }
    }

    private var listView: some View {
        List(selection: $selection) {
 Group {
            if !wide, model.config.role.usesModel, search.isEmpty {
                Button { workbench.newApp() } label: {
                    Label("New app", systemImage: "plus.bubble").font(.headline)
                }
            }
            Section {
                ForEach(apps) { app in
                    AppRow(app: app, image: model.thumbs[app.id])
                        .tag(Workbench.Destination.app(app.id))
                        .contextMenu { AppMenuItems(app: app) }
                        // Onto a window on the stage: opens it beside that window (iPad).
                        .draggable(StageDrag.app(app.id)) { AppDragPreview(app: app, image: model.thumbs[app.id]) }
                        .swipeActions(edge: .trailing) {
                            Button(role: .destructive) { Task { await workbench.delete(app) } } label: {
                                Label("Delete", systemImage: "trash")
                            }
                        }
                        .swipeActions(edge: .leading) {
                            Button { workbench.export(app) } label: { Label("Share", systemImage: "square.and.arrow.up") }
                                .tint(.blue)
                        }
                }
            }
        }
 .themedRows()
}
.themedScreen()
    }

    private var gridView: some View {
        ScrollView {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 170, maximum: 240), spacing: 14)], spacing: 14) {
                ForEach(apps) { app in
                    Button { selection = .app(app.id) } label: {
                        AppCard(app: app, image: model.thumbs[app.id], selected: selection == .app(app.id))
                    }
                    .buttonStyle(.plain)
                    .hoverEffect(.lift)
                    .contextMenu { AppMenuItems(app: app) }
                    .draggable(StageDrag.app(app.id)) { AppDragPreview(app: app, image: model.thumbs[app.id]) }
                }
            }
            .padding(16)
        }
    }

    @ViewBuilder private var emptyState: some View {
        if model.apps.isEmpty {
            if let e = model.listError {
                ContentUnavailableView {
                    Label("Could not load apps", systemImage: "exclamationmark.triangle")
                } description: { Text(e) } actions: {
                    Button("Try again") { Task { await model.refresh() } }
                }
            } else if model.isRefreshing {
                ProgressView()
            } else if search.isEmpty {
                ContentUnavailableView("No apps yet", systemImage: "tray",
                                       description: Text("Describe one under New app, open one from Discover, or make one in Tinker on your computer."))
            }
        } else if apps.isEmpty {
            if search.isEmpty {
                ContentUnavailableView("Nothing here", systemImage: "tray", description: Text("No apps match this view."))
            } else {
                ContentUnavailableView.search(text: search)
            }
        }
    }
}

private struct AppRow: View {
    let app: AppSummary
    let image: UIImage?

    var body: some View {
        HStack(spacing: 12) {
            AppPicture(title: app.title, image: image, cornerRadius: 8).frame(width: 64)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 4) {
                    Text(app.title.isEmpty ? "Untitled" : app.title).font(.headline).lineLimit(1)
                    if app.isPublic {
                        Image(systemName: "globe").font(.caption).foregroundStyle(.secondary).accessibilityLabel("Public")
                    }
                    if app.isLocked {
                        Image(systemName: "lock.fill").font(.caption).foregroundStyle(.secondary)
                            .accessibilityLabel("Locked: it stays as it is until you choose Edit")
                    }
                }
                if !app.prompt.isEmpty {
                    Text(app.prompt).font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
                }
                Text(app.lastUsed, format: .relative(presentation: .named))
                    .font(.caption).foregroundStyle(.tertiary)
            }
        }
        .padding(.vertical, 2)
    }
}

/// What follows the finger while an app is dragged.
private struct AppDragPreview: View {
    let app: AppSummary
    let image: UIImage?

    var body: some View {
        HStack(spacing: 8) {
            AppPicture(title: app.title, image: image, cornerRadius: 6).frame(width: 44)
            Text(app.title).font(.headline).lineLimit(1)
        }
        .padding(8)
        .themedSurface(RoundedRectangle(cornerRadius: 12))
    }
}

/// A grid card: the app's picture (or a coloured tile), its name and request.
private struct AppCard: View {
    let app: AppSummary
    let image: UIImage?
    let selected: Bool

    private var title: String { app.title.isEmpty ? "Untitled" : app.title }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            AppPicture(title: title, image: image)
            HStack(spacing: 4) {
                Text(title).font(.headline).lineLimit(1)
                if app.isPublic { Image(systemName: "globe").font(.caption).foregroundStyle(.secondary) }
                if app.isLocked {
                    Image(systemName: "lock.fill").font(.caption).foregroundStyle(.secondary)
                        .accessibilityLabel("Locked: it stays as it is until you choose Edit")
                }
            }
            Text(app.prompt).font(.caption).foregroundStyle(.secondary).lineLimit(2, reservesSpace: true)
        }
        .padding(10)
        .background(selected ? Color.accentColor.opacity(0.15) : Color.clear, in: RoundedRectangle(cornerRadius: 18))
        .contentShape(RoundedRectangle(cornerRadius: 18))
        .accessibilityElement(children: .combine)
    }
}

/// Who is signed in, the model settings, and signing out.
struct AccountMenu: View {
    @Environment(AppModel.self) private var model
    @Environment(Workbench.self) private var workbench
    @State private var confirmSignOut = false

    var body: some View {
        Menu {
            if model.onDevice {
                Text("Library on this device")
            } else if let user = model.user {
                Text(user.name.isEmpty ? user.email : "\(user.name) · \(user.email)")
            }
            Button { workbench.showSettings = true } label: { Label("Model and settings", systemImage: "gear") }
            if model.onDevice {
                Button { confirmSignOut = true } label: { Label("Use a Tinker server…", systemImage: "server.rack") }
            } else {
                Button("Sign out", role: .destructive) { confirmSignOut = true }
            }
        } label: {
            Image(systemName: "person.crop.circle")
        }
        .accessibilityLabel("Account")
        .confirmationDialog(model.onDevice ? "Use a Tinker server?" : "Sign out of Tinker?",
                            isPresented: $confirmSignOut, titleVisibility: .visible) {
            if model.onDevice {
                Button("Go to sign-in") { Task { await model.signOut() } }
            } else {
                Button("Sign out", role: .destructive) { Task { await model.signOut() } }
            }
        } message: {
            if model.onDevice {
                Text("The apps on this device stay here, and come back when you choose to use Tinker without a server again. To take them to a server, export the library in Settings and add it there.")
            }
        }
    }
}

extension Workbench.Filter {
    var title: String {
        switch self {
        case .all: "All apps"
        case .recent: "Recent"
        case .category(let c): Category.name(c)
        case .discover: "Discover"
        case .deleted: "Recently Deleted"
        }
    }
}
