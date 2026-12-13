// Renders the DMG window background (660x400 pt, plus a @2x) in the website's design:
// near-black ground, the Anton "TINKER CLICK" hero wordmark over a cream rule, an arrow drawn
// like the orb mark's strand (fine orange tail to full blue head), and a Geist caption.
//   swift scripts/make-dmg-background.swift <output-dir>
// Writes dmg-background.png and dmg-background@2x.png (committed in src-tauri/installer). Icon positions used by build-macos.sh:
// app at (165,215), Applications at (495,215) — keep in sync with the arrow drawn here.
import AppKit
import CoreText

let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "."
let W = 660.0, H = 400.0

for f in ["ui/fonts/Anton-Regular.ttf", "ui/fonts/Geist-wght.ttf"] {
    CTFontManagerRegisterFontsForURL(URL(fileURLWithPath: f) as CFURL, .process, nil)
}
func geist(_ size: Double, weight: Double) -> NSFont {
    let base = NSFontDescriptor(fontAttributes: [.family: "Geist"])
    let wght = 0x77676874 // 'wght'
    return NSFont(descriptor: base.addingAttributes([.variation: [wght: weight]]), size: size)!
}
let anton = { (size: Double) in NSFont(name: "Anton-Regular", size: size)! }

func rgb(_ hex: UInt32, _ a: Double = 1) -> NSColor {
    NSColor(srgbRed: Double(hex >> 16 & 0xff) / 255, green: Double(hex >> 8 & 0xff) / 255,
            blue: Double(hex & 0xff) / 255, alpha: a)
}
// Site tokens (web-tinker-click.pages.dev): --ink-dark ground, --on-ink cream, blue + orange accents.
let ground = rgb(0x0e0e0f), cream = rgb(0xeee9e2), muted = rgb(0x8b867d)
let blue = rgb(0x7590ff), markBlue = rgb(0x126cfd), orange = rgb(0xff5f00)

func render(scale: Double, to path: String) {
    let px = Int(W * scale), py = Int(H * scale)
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: py, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    rep.size = NSSize(width: W, height: H)
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    ground.setFill(); NSRect(x: 0, y: 0, width: W, height: H).fill()
    // the site's faint halo, centred on the install row
    let halo = CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB),
        colors: [NSColor(white: 1, alpha: 0.06).cgColor, NSColor(white: 1, alpha: 0).cgColor] as CFArray, locations: [0, 1])!
    NSGraphicsContext.current!.cgContext.drawRadialGradient(halo, startCenter: CGPoint(x: W / 2, y: 185), startRadius: 0,
        endCenter: CGPoint(x: W / 2, y: 185), endRadius: 300, options: [])

    // Hero wordmark: TINKER in cream, CLICK in blue on the same baseline, then the cream rule.
    let left = 40.0, rule = 288.0
    let big = NSAttributedString(string: "TINKER", attributes: [
        .font: anton(54), .foregroundColor: cream, .kern: -0.5])
    let small = NSAttributedString(string: "CLICK", attributes: [
        .font: anton(24), .foregroundColor: blue, .kern: 0.2])
    let baseline = rule + 10 - anton(54).descender  // sits just above the rule
    big.draw(at: NSPoint(x: left, y: baseline + anton(54).descender))
    let bw = big.size().width
    small.draw(at: NSPoint(x: left + bw + 7, y: baseline + anton(24).descender))
    cream.setFill(); NSRect(x: left, y: rule, width: W - 2 * left, height: 2).fill()
    // tagline on the right, as on the site
    let tag = NSMutableParagraphStyle(); tag.alignment = .right; tag.lineSpacing = 1
    "Make it. Use it.\nShare it.".draw(in: NSRect(x: W - left - 160, y: rule + 12, width: 160, height: 36),
        withAttributes: [.font: geist(11.5, weight: 500), .foregroundColor: muted, .paragraphStyle: tag])

    // Arrow between the icon slots (y from bottom: 400-215 = 185): a strand that thickens and
    // turns from orange to blue, ending in a blue chevron — the mark's own stroke.
    let y = 185.0, x0 = 258.0, x1 = 390.0, n = 40
    for i in 0..<n {
        let t0 = Double(i) / Double(n), t1 = Double(i + 1) / Double(n)
        let seg = NSBezierPath(); seg.lineCapStyle = .round
        seg.lineWidth = 1.1 + 3.4 * t0
        seg.move(to: NSPoint(x: x0 + (x1 - x0) * t0, y: y)); seg.line(to: NSPoint(x: x0 + (x1 - x0) * t1, y: y))
        (orange.blended(withFraction: min(1, max(0, (t0 - 0.2) / 0.6)), of: markBlue) ?? markBlue).setStroke()
        seg.stroke()
    }
    let head = NSBezierPath(); head.lineWidth = 4.5; head.lineCapStyle = .round; head.lineJoinStyle = .round
    head.move(to: NSPoint(x: x1 - 6, y: y + 13)); head.line(to: NSPoint(x: x1 + 7, y: y)); head.line(to: NSPoint(x: x1 - 6, y: y - 13))
    markBlue.setStroke(); head.stroke()

    // Caption, with the destination in the site's orange emphasis
    let p = NSMutableParagraphStyle(); p.alignment = .center
    let body: [NSAttributedString.Key: Any] = [.font: geist(16, weight: 500), .foregroundColor: cream,
                                               .kern: -0.3, .paragraphStyle: p]
    let caption = NSMutableAttributedString(string: "Drag Tinker Click to ", attributes: body)
    caption.append(NSAttributedString(string: "Applications", attributes: body.merging([.foregroundColor: orange]) { $1 }))
    caption.append(NSAttributedString(string: " to install.", attributes: body))
    caption.draw(in: NSRect(x: 0, y: 44, width: W, height: 24))
    NSGraphicsContext.restoreGraphicsState()
    try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: path))
}
render(scale: 1, to: "\(out)/dmg-background.png")
render(scale: 2, to: "\(out)/dmg-background@2x.png")
