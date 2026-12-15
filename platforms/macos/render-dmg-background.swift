// Renders a DMG background SVG into a multi-resolution TIFF (640x400 pt at 1x
// and @2x in one file, the way Finder picks a Retina window background).
// Usage: swift render-dmg-background.swift [input.svg [output.tiff]]
// Defaults: dmg-background.svg beside this script -> dmg-background.tiff.
// CoreSVG has no system font, so the single <text> caption element is left
// out of the SVG it draws and set here in the system font (SF Pro) with the
// same position, size and colour. Other SVG text would be dropped: keep at
// most one <text> (the caption) and draw everything else as shapes.
// Run via platforms/macos/render-dmg-background.sh (no other tools needed).
import AppKit

let dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
let args = CommandLine.arguments
let svgURL = args.count > 1 ? URL(fileURLWithPath: args[1]) : dir.appendingPathComponent("dmg-background.svg")
let out = args.count > 2 ? args[2] : dir.appendingPathComponent("dmg-background.tiff").path
let svg = try! String(contentsOf: svgURL, encoding: .utf8)
precondition(svg.components(separatedBy: "<text").count - 1 <= 1, "at most one <text> caption (CoreSVG has no font); draw other lettering as paths")

func attr(_ name: String, _ tag: String) -> String {
    let r = tag.range(of: "\(name)=\"([^\"]*)\"", options: .regularExpression)!
    return String(tag[r].dropFirst(name.count + 2).dropLast())
}

var captionLabel: NSAttributedString? = nil
var captionPoint = NSPoint.zero
let shapesData: Data
if let textRange = svg.range(of: "<text[^>]*>[^<]*</text>", options: .regularExpression) {
    let text = String(svg[textRange])
    shapesData = svg.replacingCharacters(in: textRange, with: "").data(using: .utf8)!
    let caption = String(text[text.range(of: ">[^<]*<", options: .regularExpression)!].dropFirst().dropLast())
    let (x, y, size) = (Double(attr("x", text))!, Double(attr("y", text))!, Double(attr("font-size", text))!)
    let hex = Int(attr("fill", text).dropFirst(), radix: 16)!
    let colour = NSColor(srgbRed: Double(hex >> 16) / 255, green: Double(hex >> 8 & 255) / 255, blue: Double(hex & 255) / 255, alpha: 1)
    let font = NSFont.systemFont(ofSize: size)
    captionLabel = NSAttributedString(string: caption, attributes: [.font: font, .foregroundColor: colour])
    // SVG x/y are the label centre x and the baseline, measured from the top;
    // NSPoint is the label origin, measured from the bottom. The y offset
    // (image height minus baseline, plus descender) is resolved below.
    captionPoint = NSPoint(x: x - captionLabel!.size().width / 2, y: -y + font.descender)
} else {
    shapesData = svg.data(using: .utf8)!
}
let shapes = NSImage(data: shapesData)!
let (w, h) = (shapes.size.width, shapes.size.height)
if captionLabel != nil {
    captionPoint.y += h
}

func render(_ scale: Int) -> URL {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(w) * scale, pixelsHigh: Int(h) * scale, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    rep.size = NSSize(width: w, height: h)
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    shapes.draw(in: NSRect(x: 0, y: 0, width: w, height: h))
    if let label = captionLabel {
        label.draw(at: captionPoint)
    }
    NSGraphicsContext.restoreGraphicsState()
    let url = FileManager.default.temporaryDirectory.appendingPathComponent("dmg-background@\(scale)x.png")
    try! rep.representation(using: .png, properties: [:])!.write(to: url)
    return url
}
let tiffutil = Process()
tiffutil.executableURL = URL(fileURLWithPath: "/usr/bin/tiffutil")
tiffutil.arguments = ["-cathidpicheck", render(1).path, render(2).path, "-out", out]
try! tiffutil.run(); tiffutil.waitUntilExit()
precondition(tiffutil.terminationStatus == 0)
print(out)
