#!/usr/bin/env swift
import AppKit
import CoreGraphics
import Foundation

// Renders Soteria's native macOS AppIcon.iconset (16x16 through 512x512@2x = 1024x1024)
// using the pure flat soft-edge `</>` SoteriaBrandMark on a clean dark graphite squircle.

func continuousSquirclePath(in rect: CGRect) -> CGPath {
    let path = CGMutablePath()
    let cx = rect.midX
    let cy = rect.midY
    let a = rect.width / 2.0
    let b = rect.height / 2.0
    let n: CGFloat = 4.65
    let steps = 360
    for i in 0...steps {
        let theta = (CGFloat(i) / CGFloat(steps)) * (.pi * 2.0)
        let cosT = cos(theta)
        let sinT = sin(theta)
        let x = cx + a * (cosT >= 0 ? 1 : -1) * pow(abs(cosT), 2.0 / n)
        let y = cy + b * (sinT >= 0 ? 1 : -1) * pow(abs(sinT), 2.0 / n)
        if i == 0 {
            path.move(to: CGPoint(x: x, y: y))
        } else {
            path.addLine(to: CGPoint(x: x, y: y))
        }
    }
    path.closeSubpath()
    return path
}

func mapPt(_ x: CGFloat, _ y: CGFloat, in rect: CGRect) -> CGPoint {
    CGPoint(
        x: rect.minX + (x / 100.0) * rect.width,
        y: rect.minY + ((100.0 - y) / 100.0) * rect.height
    )
}

func leftBracket(in rect: CGRect) -> CGPath {
    let path = CGMutablePath()
    path.move(to: mapPt(29, 34, in: rect))
    path.addCurve(to: mapPt(12, 50, in: rect), control1: mapPt(23.0, 39.6, in: rect), control2: mapPt(14.4, 47.7, in: rect))
    path.addCurve(to: mapPt(29, 66, in: rect), control1: mapPt(14.4, 52.3, in: rect), control2: mapPt(23.0, 60.4, in: rect))
    return path
}

func rightBracket(in rect: CGRect) -> CGPath {
    let path = CGMutablePath()
    path.move(to: mapPt(71, 34, in: rect))
    path.addCurve(to: mapPt(88, 50, in: rect), control1: mapPt(77.0, 39.6, in: rect), control2: mapPt(85.6, 47.7, in: rect))
    path.addCurve(to: mapPt(71, 66, in: rect), control1: mapPt(85.6, 52.3, in: rect), control2: mapPt(77.0, 60.4, in: rect))
    return path
}

func slash(in rect: CGRect) -> CGPath {
    let path = CGMutablePath()
    path.move(to: mapPt(55.5, 26, in: rect))
    path.addLine(to: mapPt(44.5, 74, in: rect))
    return path
}

func srgb(_ hex: UInt32, alpha: CGFloat = 1.0) -> CGColor {
    let r = CGFloat((hex >> 16) & 0xFF) / 255.0
    let g = CGFloat((hex >> 8) & 0xFF) / 255.0
    let b = CGFloat(hex & 0xFF) / 255.0
    return CGColor(srgbRed: r, green: g, blue: b, alpha: alpha)
}

func renderIcon(pixelSize: Int) -> Data {
    let size = CGFloat(pixelSize)
    let scale = size / 1024.0
    let colorSpace = CGColorSpace(name: CGColorSpace.sRGB)!
    let ctx = CGContext(
        data: nil,
        width: pixelSize,
        height: pixelSize,
        bitsPerComponent: 8,
        bytesPerRow: 0,
        space: colorSpace,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    )!

    ctx.setAllowsAntialiasing(true)
    ctx.setShouldAntialias(true)
    ctx.interpolationQuality = .high

    // Apple HIG macOS icon grid: 824x824 continuous squircle inside 1024x1024 canvas
    let margin = 100.0 * scale
    let tileRect = CGRect(x: margin, y: margin, width: size - margin * 2, height: size - margin * 2)
    let tilePath = continuousSquirclePath(in: tileRect)

    // Flat matte dark obsidian tile (no gloss, no radial glow, no 3D bevels)
    ctx.saveGState()
    ctx.addPath(tilePath)
    ctx.setFillColor(srgb(0x111318))
    ctx.fillPath()

    ctx.addPath(tilePath)
    ctx.setLineWidth(max(1.0, 2.0 * scale))
    ctx.setStrokeColor(srgb(0xFFFFFF, alpha: 0.08))
    ctx.strokePath()
    ctx.restoreGState()

    // Pure flat soft-edge `</>` glyph centered inside the squircle
    let glyphSide = 560.0 * scale
    let glyphRect = CGRect(
        x: (size - glyphSide) / 2.0,
        y: (size - glyphSide) / 2.0,
        width: glyphSide,
        height: glyphSide
    )
    let lw = max(1.6, glyphSide * 0.105)

    ctx.saveGState()
    ctx.setStrokeColor(srgb(0xF1F3F7))
    ctx.setLineWidth(lw)
    ctx.setLineCap(.round)
    ctx.setLineJoin(.round)

    ctx.addPath(leftBracket(in: glyphRect))
    ctx.strokePath()
    ctx.addPath(rightBracket(in: glyphRect))
    ctx.strokePath()
    ctx.addPath(slash(in: glyphRect))
    ctx.strokePath()
    ctx.restoreGState()

    let cgImage = ctx.makeImage()!
    let rep = NSBitmapImageRep(cgImage: cgImage)
    return rep.representation(using: .png, properties: [:])!
}

let fm = FileManager.default
let root = URL(fileURLWithPath: fm.currentDirectoryPath)
let macosDir = root.appendingPathComponent("macos")
let iconsetDir = root.appendingPathComponent("target/iconbuild/AppIcon.iconset")
try? fm.removeItem(at: iconsetDir)
try fm.createDirectory(at: iconsetDir, withIntermediateDirectories: true)

let specs: [(String, Int)] = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
]

var cache: [Int: Data] = [:]
for (filename, px) in specs {
    let png = cache[px] ?? {
        let d = renderIcon(pixelSize: px)
        cache[px] = d
        return d
    }()
    try png.write(to: iconsetDir.appendingPathComponent(filename))
}

let icnsOut = macosDir.appendingPathComponent("AppIcon.icns")
let proc = Process()
proc.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
proc.arguments = ["-c", "icns", iconsetDir.path, "-o", icnsOut.path]
try proc.run()
proc.waitUntilExit()
guard proc.terminationStatus == 0 else {
    fputs("iconutil failed with exit code \(proc.terminationStatus)\n", stderr)
    exit(proc.terminationStatus)
}
print("Generated \(icnsOut.path)")
