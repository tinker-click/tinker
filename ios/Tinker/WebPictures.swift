import ImageIO
import UIKit

// Pictures that not every browser shows (HEIC photos from the camera or iCloud above all) are
// kept and published as JPEGs, as on the desktop (`web_ready` in src-tauri's vfiles.rs, and its
// Publish card): a page cannot show a HEIC picture, so an app that showed one would publish blank.

enum WebPictures {
    /// Pictures stored as they are: every browser shows them. A GIF can move and an SVG is drawn,
    /// so turning either into a JPEG would lose something.
    static let webExtensions: Set<String> = ["jpg", "jpeg", "png", "webp", "gif", "svg"]
    /// Pictures stored as a JPEG instead.
    static let jpegExtensions: Set<String> = ["heic", "heif", "avif", "bmp", "tif", "tiff", "ico"]

    /// The longest side, and the quality, of a HEIC photo once it is a JPEG on a published page.
    static let webSide = 2560
    static let webQuality: CGFloat = 0.85

    /// Is this a HEIF photo of any kind (HEIC, or AVIF), by its bytes?
    static func isHEIF(_ data: Data) -> Bool {
        guard data.count >= 12 else { return false }
        let bytes = [UInt8](data.prefix(12))
        guard bytes[4...7].elementsEqual(Array("ftyp".utf8)) else { return false }
        let brand = String(decoding: bytes[8...11], as: UTF8.self)
        return ["heic", "heix", "hevc", "hevx", "heim", "heis", "hevm", "hevs", "mif1", "msf1",
                "avif", "avis", "mif2", "mif3"].contains(brand)
    }

    /// The name and bytes to store for a file the person adds: a picture of a kind not every browser
    /// shows becomes a JPEG named `<stem>.jpg`; anything else is kept as it is. A photo whose bytes are
    /// HEIC is converted whatever its name says; one named `.heic` that is really a JPEG, PNG or WebP
    /// is only renamed.
    static func webReady(name: String, data: Data) throws -> (name: String, data: Data) {
        let ext = (name as NSString).pathExtension.lowercased()
        let heif = isHEIF(data)
        if !heif && !jpegExtensions.contains(ext) { return (name, data) }
        // Not a picture by its name: left alone.
        if heif && !webExtensions.contains(ext) && !jpegExtensions.contains(ext) { return (name, data) }
        let stem = ext.isEmpty ? name : (name as NSString).deletingPathExtension
        if !heif, let real = webFormat(data) { return ("\(stem).\(real)", data) }
        return ("\(stem).jpg", try jpeg(data, maxSide: nil, quality: 0.9))
    }

    /// A JPEG, PNG or WebP by its first bytes: the extension it should have.
    private static func webFormat(_ data: Data) -> String? {
        let b = [UInt8](data.prefix(12))
        if b.starts(with: [0xFF, 0xD8, 0xFF]) { return "jpg" }
        if b.starts(with: [0x89, 0x50, 0x4E, 0x47]) { return "png" }
        if b.count >= 12, b[0...3].elementsEqual(Array("RIFF".utf8)), b[8...11].elementsEqual(Array("WEBP".utf8)) { return "webp" }
        return nil
    }

    /// The picture decoded, turned upright and encoded as a JPEG, its longer side at most `maxSide`
    /// (nil: as it is). JPEG has no transparency, so see-through parts become white.
    static func jpeg(_ data: Data, maxSide: Int?, quality: CGFloat) throws -> Data {
        let unreadable = APIError.server(String(localized: "Could not read the picture."))
        guard let source = CGImageSourceCreateWithData(data as CFData, nil), CGImageSourceGetCount(source) > 0 else { throw unreadable }
        let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any]
        let width = props?[kCGImagePropertyPixelWidth] as? Int ?? 0
        let height = props?[kCGImagePropertyPixelHeight] as? Int ?? 0
        let longest = max(width, height)
        let side = min(maxSide ?? longest, longest)
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: max(side, 1),
        ]
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { throw unreadable }
        let size = CGSize(width: image.width, height: image.height)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = true
        let flat = UIGraphicsImageRenderer(size: size, format: format).image { ctx in
            UIColor.white.setFill()
            ctx.fill(CGRect(origin: .zero, size: size))
            UIImage(cgImage: image).draw(in: CGRect(origin: .zero, size: size))
        }
        guard let out = flat.jpegData(compressionQuality: quality) else {
            throw APIError.server(String(localized: "Could not write the JPG."))
        }
        return out
    }

    /// Is a stored file a HEIC photo, which a published page carries as a JPEG?
    static func isHEICFile(name: String, mime: String) -> Bool {
        let mime = mime.lowercased()
        return ["heic", "heif"].contains((name as NSString).pathExtension.lowercased())
            || mime.hasPrefix("image/heic") || mime.hasPrefix("image/heif")
    }

    /// The name a stored picture has on a published page: a HEIC photo becomes `<name>.jpg`.
    static func pageName(name: String, mime: String) -> String {
        guard isHEICFile(name: name, mime: mime) else { return name }
        let ext = (name as NSString).pathExtension
        return (ext.isEmpty ? name : (name as NSString).deletingPathExtension) + ".jpg"
    }

    /// A stored picture's bytes as a published page carries them: a HEIC photo as a web-sized JPEG.
    static func pageBytes(name: String, mime: String, data: Data) throws -> Data {
        guard isHEICFile(name: name, mime: mime) || isHEIF(data) else { return data }
        do { return try jpeg(data, maxSide: webSide, quality: webQuality) }
        catch { throw APIError.server("“\(name)”: \(describe(error))") }
    }
}
