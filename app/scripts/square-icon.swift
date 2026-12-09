// swift square-icon.swift artwork.png icon.icns
import AppKit

func generate(source: String, target: String) throws {
    guard let art = NSImage(contentsOfFile: source), art.size.width > 0, art.size.height > 0 else {
        throw CocoaError(.fileReadCorruptFile)
    }
    let fm = FileManager.default
    let temp = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    let iconset = temp.appendingPathComponent("Square.iconset")
    try fm.createDirectory(at: iconset, withIntermediateDirectories: true)
    defer { try? fm.removeItem(at: temp) }
    for base in [16, 32, 128, 256, 512] {
        for scale in [1, 2] {
            let n = base * scale
            let pad = Double(n / 8)
            let edge = Double(n) - 2 * pad
            guard let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: n, pixelsHigh: n,
                bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
                bytesPerRow: 0, bitsPerPixel: 0),
                let context = NSGraphicsContext(bitmapImageRep: rep) else {
                throw CocoaError(.fileWriteUnknown)
            }
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = context
            context.cgContext.clear(CGRect(x: 0, y: 0, width: n, height: n))
            context.cgContext.setFillColor(red: 0.06, green: 0.07, blue: 0.10, alpha: 1)
            context.cgContext.fill(CGRect(x: pad, y: pad, width: edge, height: edge))
            context.imageInterpolation = .high
            let fit = edge * 0.78 / max(art.size.width, art.size.height)
            let w = art.size.width * fit
            let h = art.size.height * fit
            art.draw(in: CGRect(x: (Double(n) - w) / 2, y: (Double(n) - h) / 2, width: w, height: h))
            NSGraphicsContext.restoreGraphicsState()
            guard let png = rep.representation(using: .png, properties: [:]) else {
                throw CocoaError(.fileWriteUnknown)
            }
            let suffix = scale == 2 ? "@2x" : ""
            try png.write(to: iconset.appendingPathComponent("icon_\(base)x\(base)\(suffix).png"))
        }
    }
    let proc = Process()
    proc.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
    proc.arguments = ["--convert", "icns", "--output", target, iconset.path]
    try proc.run()
    proc.waitUntilExit()
    guard proc.terminationStatus == 0 else { throw CocoaError(.fileWriteUnknown) }
}

guard CommandLine.arguments.count == 3, CommandLine.arguments[2].hasSuffix(".icns") else {
    FileHandle.standardError.write(Data("Usage: swift square-icon.swift artwork.png output.icns\n".utf8))
    exit(2)
}
try generate(source: CommandLine.arguments[1], target: CommandLine.arguments[2])
