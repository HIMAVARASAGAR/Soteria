#!/usr/bin/env swift
import AppKit
import CoreGraphics
import Foundation

// Renders Soteria's native macOS AppIcon.iconset (16x16 through 512x512@2x = 1024x1024)
// using the exact SoteriaBrandMark isometric hex-prism geometry on a Daylight Ceramic
// white continuous squircle with Botanical Mineral Teal & Deep Jade/Basalt theme colors.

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

func pt(_ x: CGFloat, _ y: CGFloat, in rect: CGRect) -> CGPoint {
    CGPoint(
        x: rect.minX + (x / 100.0) * rect.width,
        y: rect.minY + ((100.0 - y) / 100.0) * rect.height
    )
}

func makeUnifiedBrandGlyphPath(in rect: CGRect) -> CGPath {
    let upper = CGMutablePath()
    upper.move(to: pt(50, 6, in: rect))
    upper.addLine(to: pt(88, 28, in: rect))
    upper.addLine(to: pt(88, 48, in: rect))
    upper.addLine(to: pt(72, 39, in: rect))
    upper.addLine(to: pt(72, 35, in: rect))
    upper.addLine(to: pt(50, 22, in: rect))
    upper.addLine(to: pt(28, 35, in: rect))
    upper.addLine(to: pt(56, 51, in: rect))
    upper.addLine(to: pt(40, 60, in: rect))
    upper.addLine(to: pt(12, 44, in: rect))
    upper.addLine(to: pt(12, 28, in: rect))
    upper.closeSubpath()

    let lower = CGMutablePath()
    lower.move(to: pt(50, 94, in: rect))
    lower.addLine(to: pt(12, 72, in: rect))
    lower.addLine(to: pt(12, 52, in: rect))
    lower.addLine(to: pt(28, 61, in: rect))
    lower.addLine(to: pt(28, 65, in: rect))
    lower.addLine(to: pt(50, 78, in: rect))
    lower.addLine(to: pt(72, 65, in: rect))
    lower.addLine(to: pt(44, 49, in: rect))
    lower.addLine(to: pt(60, 40, in: rect))
    lower.addLine(to: pt(88, 56, in: rect))
    lower.addLine(to: pt(88, 72, in: rect))
    lower.closeSubpath()

    return upper.union(lower)
}

func makeUpperArchPlane(in rect: CGRect) -> CGPath {
    // Upper crown arch above the isometric fold line (12, 44) -> (28, 35)
    let path = CGMutablePath()
    path.move(to: pt(12, 44, in: rect))
    path.addLine(to: pt(12, 28, in: rect))
    path.addLine(to: pt(50, 6, in: rect))
    path.addLine(to: pt(88, 28, in: rect))
    path.addLine(to: pt(88, 48, in: rect))
    path.addLine(to: pt(72, 39, in: rect))
    path.addLine(to: pt(72, 35, in: rect))
    path.addLine(to: pt(50, 22, in: rect))
    path.addLine(to: pt(28, 35, in: rect))
    path.closeSubpath()
    return path
}

func makeLowerArchPlane(in rect: CGRect) -> CGPath {
    // Lower base arch below the isometric fold line (72, 65) -> (88, 56)
    let path = CGMutablePath()
    path.move(to: pt(88, 56, in: rect))
    path.addLine(to: pt(88, 72, in: rect))
    path.addLine(to: pt(50, 94, in: rect))
    path.addLine(to: pt(12, 72, in: rect))
    path.addLine(to: pt(12, 52, in: rect))
    path.addLine(to: pt(28, 61, in: rect))
    path.addLine(to: pt(28, 65, in: rect))
    path.addLine(to: pt(50, 78, in: rect))
    path.addLine(to: pt(72, 65, in: rect))
    path.closeSubpath()
    return path
}

func makeCenterRibbonPlane(in rect: CGRect) -> CGPath {
    // Continuous diagonal S-bridge connecting upper-left fold (12,44)-(28,35) to lower-right fold (72,65)-(88,56)
    let path = CGMutablePath()
    path.move(to: pt(12, 44, in: rect))
    path.addLine(to: pt(28, 35, in: rect))
    path.addLine(to: pt(88, 56, in: rect))
    path.addLine(to: pt(72, 65, in: rect))
    path.closeSubpath()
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

    // 1. Exterior macOS ambient + contact drop shadow
    ctx.saveGState()
    ctx.setShadow(
        offset: CGSize(width: 0, height: -14.0 * scale),
        blur: 30.0 * scale,
        color: srgb(0x0E1715, alpha: 0.22)
    )
    ctx.addPath(tilePath)
    ctx.setFillColor(srgb(0xFFFFFF))
    ctx.fillPath()
    ctx.restoreGState()

    // 2. Daylight Ceramic White / Warm Porcelain background fill
    ctx.saveGState()
    ctx.addPath(tilePath)
    ctx.clip()

    let bgGrad = CGGradient(
        colorsSpace: colorSpace,
        colors: [
            srgb(0xFFFFFF),        // Pure ceramic white top
            srgb(0xFCFBF8),        // Warm daylight mid
            srgb(0xF3EFE6),        // Soft tactile ceramic porcelain base
        ] as CFArray,
        locations: [0.0, 0.58, 1.0]
    )!
    ctx.drawLinearGradient(
        bgGrad,
        start: CGPoint(x: tileRect.midX, y: tileRect.maxY),
        end: CGPoint(x: tileRect.midX, y: tileRect.minY),
        options: []
    )

    // Subtle soft mineral wash halo behind center emblem
    let glowGrad = CGGradient(
        colorsSpace: colorSpace,
        colors: [
            srgb(0xDDF0EC, alpha: 0.50),
            srgb(0xFAF9F6, alpha: 0.0),
        ] as CFArray,
        locations: [0.0, 1.0]
    )!
    ctx.drawRadialGradient(
        glowGrad,
        startCenter: CGPoint(x: tileRect.midX, y: tileRect.midY + 10.0 * scale),
        startRadius: 10.0 * scale,
        endCenter: CGPoint(x: tileRect.midX, y: tileRect.midY),
        endRadius: 340.0 * scale,
        options: []
    )

    // 3. Exact SoteriaBrandMark unified silhouette
    let glyphSide = 548.0 * scale
    let glyphRect = CGRect(
        x: (size - glyphSide) / 2.0,
        y: (size - glyphSide) / 2.0,
        width: glyphSide,
        height: glyphSide
    )

    let unifiedGlyph = makeUnifiedBrandGlyphPath(in: glyphRect)
    let upperArch = makeUpperArchPlane(in: glyphRect)
    let lowerArch = makeLowerArchPlane(in: glyphRect)
    let _ = makeCenterRibbonPlane(in: glyphRect)

    // Soft ceramic-relief shadow beneath the unified mark
    ctx.saveGState()
    ctx.setShadow(
        offset: CGSize(width: 0, height: -10.0 * scale),
        blur: 20.0 * scale,
        color: srgb(0x0A3D36, alpha: 0.17)
    )
    ctx.addPath(unifiedGlyph)
    ctx.setFillColor(srgb(0x0F6B60))
    ctx.fillPath()
    ctx.restoreGState()

    // Clip strictly to the unified SoteriaBrandMark silhouette (zero center seam!)
    ctx.saveGState()
    ctx.addPath(unifiedGlyph)
    ctx.clip()

    // Base fill across the continuous center S-ribbon: Luminous Seafoam-Teal -> Signature Botanical Teal
    let ribbonGrad = CGGradient(
        colorsSpace: colorSpace,
        colors: [
            srgb(0x36B7A8), // Luminous mineral seafoam at upper-left fold
            srgb(0x148275), // Rich mid mineral teal across center bridge
            srgb(0x0D5F55), // Deep botanical teal into lower-right fold
        ] as CFArray,
        locations: [0.0, 0.52, 1.0]
    )!
    ctx.drawLinearGradient(
        ribbonGrad,
        start: pt(14, 38, in: glyphRect),
        end: pt(86, 62, in: glyphRect),
        options: [.drawsBeforeStartLocation, .drawsAfterEndLocation]
    )

    // Upper crown arch plane: Botanical Mineral Teal -> Deep Forest Jade
    ctx.saveGState()
    ctx.addPath(upperArch)
    ctx.clip()
    let upperGrad = CGGradient(
        colorsSpace: colorSpace,
        colors: [
            srgb(0x1A8D7F),
            srgb(0x0F6B60), // SoteriaTheme.teal
            srgb(0x094740),
        ] as CFArray,
        locations: [0.0, 0.52, 1.0]
    )!
    ctx.drawLinearGradient(
        upperGrad,
        start: pt(16, 14, in: glyphRect),
        end: pt(88, 44, in: glyphRect),
        options: [.drawsBeforeStartLocation, .drawsAfterEndLocation]
    )
    ctx.restoreGState()

    // Lower base arch plane: Deep Botanical Jade -> Warm Basalt Ink (#181816)
    ctx.saveGState()
    ctx.addPath(lowerArch)
    ctx.clip()
    let lowerGrad = CGGradient(
        colorsSpace: colorSpace,
        colors: [
            srgb(0x0E5B52),
            srgb(0x093D37),
            srgb(0x161B1A), // Grounded Warm Basalt / Mineral Slate
        ] as CFArray,
        locations: [0.0, 0.46, 1.0]
    )!
    ctx.drawLinearGradient(
        lowerGrad,
        start: pt(86, 64, in: glyphRect),
        end: pt(14, 78, in: glyphRect),
        options: [.drawsBeforeStartLocation, .drawsAfterEndLocation]
    )
    ctx.restoreGState()

    ctx.restoreGState() // end unifiedGlyph clip

    // Subtle outer specular rim on the unified silhouette only
    ctx.saveGState()
    ctx.setLineWidth(max(1.0, 1.25 * scale))
    ctx.setStrokeColor(srgb(0xFFFFFF, alpha: 0.16))
    ctx.addPath(unifiedGlyph)
    ctx.strokePath()
    ctx.restoreGState()

    // 4. Tactile Ceramic Tile Border
    ctx.saveGState()
    ctx.addPath(tilePath)
    ctx.setLineWidth(max(1.0, 3.0 * scale))
    ctx.setStrokeColor(srgb(0x181816, alpha: 0.085))
    ctx.strokePath()
    ctx.restoreGState()

    ctx.restoreGState() // end tile clip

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
