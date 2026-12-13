import ImageIO
import SwiftUI
import UniformTypeIdentifiers

// Documents and text files attached to the message box (the desktop's
// `ui/js/composer/attachments.js`): Word, PowerPoint, OpenDocument and PDF files and text or
// code in any language are read by the engine (`readDocument`), shown as chips above the
// box, and go to the model with the next request, never into the box. CSV and Excel files are
// stored with the person's files and attached as they are: when the request is sent, their data
// goes into one SQLite database for that turn (`attachSpreadsheets` in tinker-core, the desktop's
// `tabular::attach_database`) that the model reads with sqlite_schema and sqlite_query. Pictures
// (picked in Photos or Files, dropped, pasted, or a stored one) become chips too and go to the
// model as pictures, scaled down as on the desktop (`ui/js/composer/image.js`), each named so a
// name in the request is known to be that picture; one from Files or a drop is also kept with the
// stored files (the desktop's dropped picture), one from Photos or the clipboard only goes with
// the request (the desktop's pasted one).

/// A document on its way to the next request.
struct Attachment: Identifiable, Equatable {
    let id = UUID()
    var name: String
    var text: String
    /// The stored file it came from, if any.
    var fileID: Int?
    /// A stored CSV or Excel file, which reaches the model as a database, not as text.
    var sheet = false
    /// A picture, scaled for the model, and what its chip shows.
    var picture: TurnImage?
    var thumbnail: UIImage?
}

/// Pictures for the model, as the desktop's `ui/js/composer/image.js`: scaled to fit 1568 pixels
/// (the model scales larger ones down itself, so more only costs tokens) and re-encoded as JPEG on
/// white, which also leaves their metadata behind.
enum Pictures {
    /// At most this many go with one request (the engine refuses more).
    static let max = 8
    private static let side = 1568
    private static let quality = 0.85

    /// A picture the model can be sent: by its name's type; an SVG is not one (it is stored as a file).
    static func isPicture(_ name: String) -> Bool {
        guard let type = UTType(filenameExtension: (name as NSString).pathExtension) else { return false }
        return type.conforms(to: .image) && !type.conforms(to: .svg)
    }

    /// `data` decoded, turned upright and scaled, as JPEG; nil when it is not a picture iOS can read.
    static func scaled(_ data: Data) -> (jpeg: Data, image: UIImage)? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: side,
        ]
        guard let cg = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }
        let size = CGSize(width: cg.width, height: cg.height)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = true
        // JPEG has no transparency: a see-through picture would turn black.
        let image = UIGraphicsImageRenderer(size: size, format: format).image { ctx in
            UIColor.white.setFill()
            ctx.fill(CGRect(origin: .zero, size: size))
            UIImage(cgImage: cg).draw(in: CGRect(origin: .zero, size: size))
        }
        guard let jpeg = image.jpegData(compressionQuality: quality) else { return nil }
        return (jpeg, image)
    }
}

enum PictureError: LocalizedError {
    case tooMany, unreadable
    var errorDescription: String? {
        switch self {
        case .tooMany: String(localized: "At most \(Pictures.max) pictures fit in one message.")
        case .unreadable: String(localized: "It is not a picture Tinker can read.")
        }
    }
}

extension StageSession {
    /// Attach text already read; a name attached again is replaced by the newer copy.
    func attach(name: String, text: String, fileID: Int? = nil) {
        attachments.removeAll { $0.name == name && !$0.sheet }
        attachments.append(Attachment(name: name, text: text, fileID: fileID))
    }

    /// Attach a stored CSV or Excel file (once).
    func attachSheet(name: String, fileID: Int) {
        guard !attachments.contains(where: { $0.sheet && $0.fileID == fileID }) else { return }
        attachments.append(Attachment(name: name, text: "", fileID: fileID, sheet: true))
    }

    func removeAttachment(_ a: Attachment) { attachments.removeAll { $0.id == a.id } }

    /// A name no attachment has yet: "image.png", then "image (2).png".
    private func freeName(_ name: String) -> String {
        let taken = Set(attachments.map(\.name))
        guard taken.contains(name) else { return name }
        let ext = (name as NSString).pathExtension
        let base = (name as NSString).deletingPathExtension
        var n = 2
        while taken.contains(ext.isEmpty ? "\(base) (\(n))" : "\(base) (\(n)).\(ext)") { n += 1 }
        return ext.isEmpty ? "\(base) (\(n))" : "\(base) (\(n)).\(ext)"
    }

    /// Attach a picture as a chip: scaled here, it goes to the model with the next request.
    /// `stored`: the stored file it came from, if any. Throws past the limit or when it cannot be read.
    func attachPicture(_ data: Data, name: String, stored: String? = nil, fileID: Int? = nil) async throws {
        guard attachments.filter({ $0.picture != nil }).count < Pictures.max else { throw PictureError.tooMany }
        guard let made = await Task.detached(operation: { Pictures.scaled(data) }).value else { throw PictureError.unreadable }
        let shown = freeName(name)
        let picture = TurnImage(mediaType: "image/jpeg", data: made.jpeg.base64EncodedString(), name: shown, stored: stored)
        attachments.append(Attachment(name: shown, text: "", fileID: fileID, picture: picture, thumbnail: made.image))
    }

    /// The pictures on the clipboard, attached as chips (the desktop's paste into the message box).
    func pastePictures() async {
        let pasted = UIPasteboard.general.images ?? []
        var failed: [String] = []
        for image in pasted {
            let name = "image.png"
            do {
                guard let data = image.pngData() else { throw PictureError.unreadable }
                try await attachPicture(data, name: name)
            } catch {
                failed.append("\(name): \(describe(error))")
            }
        }
        if !failed.isEmpty { model.show(String(localized: "Couldn't attach: \(failed.joined(separator: "; "))")) }
    }

    /// Pictures picked in Photos (their data and a name each), attached as chips.
    func attachPhotos(_ photos: [(data: Data, name: String)]) async {
        var failed: [String] = []
        for p in photos {
            do { try await attachPicture(p.data, name: p.name) } catch { failed.append("\(p.name): \(describe(error))") }
        }
        if !failed.isEmpty { model.show(String(localized: "Couldn't attach: \(failed.joined(separator: "; "))")) }
    }

    /// The attached pictures, for the request being sent.
    var attachedPictures: [TurnImage] { attachments.compactMap(\.picture) }

    /// What the model gets after the request (empty without attachments); spreadsheets and pictures are not in it.
    var attachedContext: String {
        documentsContext(documents: attachments.filter { !$0.sheet && $0.picture == nil }.map { AttachedDocument(name: $0.name, text: $0.text) })
    }

    /// The attached spreadsheets (name, stored file id), for `attachDatabase`.
    var attachedSheets: [(name: String, id: Int)] {
        attachments.filter(\.sheet).compactMap { a in a.fileID.map { (a.name, $0) } }
    }

    /// Put the data of the attached spreadsheets in one new SQLite database and say what the model
    /// needs to know about it (empty without spreadsheets). The text stays in English.
    func attachDatabase(_ sheets: [(name: String, id: Int)]) async -> String {
        guard !sheets.isEmpty else { return "" }
        var files: [SpreadsheetFile] = []
        var missing: [String] = []
        for sheet in sheets {
            do {
                files.append(SpreadsheetFile(name: sheet.name, data: try await model.call { try await $0.fileData(sheet.id) }))
            } catch {
                missing.append("\(sheet.name): \(describe(error))")
            }
        }
        let folder = Databases.attachedFolder.path
        let (files0, missing0) = (files, missing)
        let made = await Task.detached { attachSpreadsheets(files: files0, missing: missing0, folder: folder) }.value
        return made.note
    }

    /// Attach files picked or dropped: documents and text are read and attached, a picture is stored
    /// and attached as one, anything else goes to the stored files. Says what could not be read.
    func attachFiles(_ urls: [URL]) async {
        var failed: [String] = []
        var stored = 0
        // "Processing image…" shows while they are stored: a large photo takes a while to make smaller.
        await model.whileProcessing(urls.map(\.lastPathComponent)) {
            for url in urls {
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                let name = url.lastPathComponent
                do {
                    let data = try Data(contentsOf: url)
                    // A CSV or Excel file is stored and attached as it is; its data reaches the model as a database.
                    if isSpreadsheet(name: name) {
                        let saved = try await model.saveFile(name: name, data: data, mime: nil, description: "", tags: [], source: "added by you")
                        guard let id = (saved["file"] as? [String: Any])?["id"] as? Int else { throw APIError.server(String(localized: "It could not be read.")) }
                        attachSheet(name: name, fileID: id)
                        continue
                    }
                    // A picture is kept with the stored files and goes to the model as a picture (the desktop's dropped one).
                    // Made fit to store first (a camera raw photo becomes the JPEG in it, one over the upload limit
                    // a smaller JPEG), so the chip shows what was stored.
                    if AppModel.isAddedPicture(name) {
                        let ready = try await model.storable(name: name, data: data)
                        let saved = try await model.saveFile(name: ready.name, data: ready.data, mime: nil, description: "", tags: [],
                                                             source: "added by you")
                        let file = saved["file"] as? [String: Any]
                        try await attachPicture(ready.data, name: ready.name, stored: file?["name"] as? String ?? ready.name,
                                                fileID: file?["id"] as? Int)
                        continue
                    }
                    switch await Self.read(name, data) {
                    case .text(let text): attach(name: name, text: text)
                    case .notADocument:
                        _ = try await model.saveFile(name: name, data: data, mime: nil, description: "", tags: [],
                                                     source: "added by you")
                        stored += 1
                    case .tooLarge: failed.append("\(name): " + String(localized: "It is larger than 64 MB."))
                    case .empty: failed.append("\(name): " + String(localized: "There is no text in it (a scanned PDF has only pictures of text)."))
                    case .unreadable: failed.append("\(name): " + String(localized: "It could not be read; it may be damaged or password-protected."))
                    }
                } catch {
                    failed.append("\(name): \(describe(error))")
                }
            }
        }
        if stored > 0 {
            model.show(stored == 1 ? String(localized: "Not a document: it is in your stored files.")
                                   : String(localized: "\(stored) files are not documents: they are in your stored files."))
        }
        if !failed.isEmpty { model.show(String(localized: "Couldn't attach: \(failed.joined(separator: "; "))")) }
    }

    /// Attach a stored file as if it had been picked: a document or text file by its text, anything
    /// else (a picture, a spreadsheet) as a pointer the model follows with the `vfile_*` tools.
    func attachStored(_ file: StoredFile) async {
        if isSpreadsheet(name: file.name) { return attachSheet(name: (file.name as NSString).lastPathComponent, fileID: file.id) }
        do {
            let data = try await model.call { try await $0.fileData(file.id) }
            // A picture goes to the model itself, scaled.
            if Pictures.isPicture(file.name) || (file.mime.hasPrefix("image/") && !file.mime.contains("svg")) {
                let name = (file.name as NSString).lastPathComponent
                return try await attachPicture(data, name: name, stored: file.name, fileID: file.id)
            }
            switch await Self.read(file.name, data) {
            case .text(let text): attach(name: file.name, text: text, fileID: file.id)
            case .tooLarge: model.show("\(file.name): " + String(localized: "It is larger than 64 MB."))
            case .empty: model.show("\(file.name): " + String(localized: "There is no text in it (a scanned PDF has only pictures of text)."))
            case .unreadable: model.show("\(file.name): " + String(localized: "It could not be read; it may be damaged or password-protected."))
            case .notADocument:
                attach(name: file.name, text:
                    "This stored file is attached: \"\(file.name)\" (\(file.kind), \(file.mime)). Find it with vfile_list and read it with vfile_read or vfile_info.", fileID: file.id)
            }
        } catch {
            model.show(describe(error))
        }
    }

    /// Reading can take a moment (a long PDF): off the main thread.
    private nonisolated static func read(_ name: String, _ data: Data) async -> DocumentRead {
        await Task.detached { readDocument(name: name, data: data) }.value
    }
}

/// The chips above the message box: what is attached, each with ✕.
struct AttachmentChips: View {
    let session: StageSession
    @State private var viewing: Attachment?

    var body: some View {
        if !session.attachments.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(session.attachments) { a in
                        HStack(spacing: 6) {
                            if let thumb = a.thumbnail {
                                // A picture: a tap shows it larger.
                                Button { viewing = a } label: {
                                    Image(uiImage: thumb).resizable().scaledToFill()
                                        .frame(width: 22, height: 22).clipShape(RoundedRectangle(cornerRadius: 4))
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel("View full size")
                            } else {
                                Image(systemName: a.sheet ? "tablecells" : "doc.text").foregroundStyle(.secondary)
                            }
                            Text(a.name).lineLimit(1).font(.callout)
                            Button { session.removeAttachment(a) } label: {
                                Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Remove \(a.name)")
                        }
                        .padding(.leading, 10)
                        .padding(.trailing, 6)
                        .padding(.vertical, 6)
                        .themedSurface(Capsule())
                        .accessibilityElement(children: .contain)
                        .accessibilityIdentifier("attachment-\(a.name)")
                    }
                }
                .padding(.horizontal, 4)
            }
            .accessibilityIdentifier("attachments")
            .sheet(item: $viewing) { a in PictureSheet(attachment: a) }
        }
    }
}

/// An attached picture, larger (the copy the model gets).
private struct PictureSheet: View {
    let attachment: Attachment
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Group {
                if let thumb = attachment.thumbnail {
                    Image(uiImage: thumb).resizable().scaledToFit().padding()
                }
            }
            .navigationTitle(attachment.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
    }
}
