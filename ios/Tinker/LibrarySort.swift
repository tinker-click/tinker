import SwiftUI

// The Sort menu of My apps and the Gallery, and the Show filter of My apps (the desktop's
// ui/js/commands/my-apps.js `SORTS`). Each choice is remembered.

/// The orders My apps can show its apps in; the first is the default.
enum AppSort: String, CaseIterable, Identifiable {
    case recent, used, newest, name
    var id: String { rawValue }

    var label: LocalizedStringKey {
        switch self {
        case .recent: "Recently used"
        case .used: "Most used"
        case .newest: "Newest"
        case .name: "Name"
        }
    }

    func sorted(_ apps: [AppSummary]) -> [AppSummary] {
        switch self {
        case .recent: apps.sorted { $0.lastUsedAt > $1.lastUsedAt }
        case .used: apps.sorted { ($0.useCount, $0.lastUsedAt) > ($1.useCount, $1.lastUsedAt) }
        case .newest: apps.sorted { $0.createdAt > $1.createdAt }
        case .name: apps.sorted { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending }
        }
    }
}

/// The orders the Gallery can show its apps in; the first is the default.
enum GallerySort: String, CaseIterable, Identifiable {
    case recent, rating, ratings, name
    var id: String { rawValue }

    var label: LocalizedStringKey {
        switch self {
        case .recent: "Recently updated"
        case .rating: "Top rated"
        case .ratings: "Most rated"
        case .name: "Name"
        }
    }

    func sorted(_ apps: [PublicApp]) -> [PublicApp] {
        switch self {
        case .recent: apps.sorted { $0.updated > $1.updated }
        case .rating: apps.sorted { ($0.rating, $0.ratings, $0.updated) > ($1.rating, $1.ratings, $1.updated) }
        case .ratings: apps.sorted { ($0.ratings, $0.rating) > ($1.ratings, $1.rating) }
        case .name: apps.sorted { $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending }
        }
    }
}

/// Which of the apps My apps shows: all, the ones made here, or the ones copied from the Gallery.
enum AppKind: String, CaseIterable, Identifiable {
    case all, mine, downloaded
    var id: String { rawValue }

    var label: LocalizedStringKey {
        switch self {
        case .all: "All"
        case .mine: "My apps only"
        case .downloaded: "Downloaded only"
        }
    }

    func allows(_ app: AppSummary) -> Bool {
        switch self {
        case .all: true
        case .mine: app.downloaded != true
        case .downloaded: app.downloaded == true
        }
    }
}

/// A pill menu like the category one.
struct PickerPill<Value: Hashable & Identifiable>: View where Value: CaseIterable, Value.AllCases: RandomAccessCollection {
    let title: LocalizedStringKey
    @Binding var selection: Value
    let label: (Value) -> LocalizedStringKey
    var width: CGFloat = 150

    var body: some View {
        Menu {
            Picker(title, selection: $selection) {
                ForEach(Value.allCases) { Text(label($0)).tag($0) }
            }
        } label: {
            HStack {
                Text(label(selection))
                Spacer(minLength: 12)
                Image(systemName: "chevron.down").font(.caption.weight(.semibold))
            }
            .frame(width: width)
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
            .themedSurface(RoundedRectangle(cornerRadius: 12))
        }
        .foregroundStyle(.primary)
        .accessibilityLabel(Text(title))
    }
}
