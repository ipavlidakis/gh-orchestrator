import AppKit

@MainActor
enum DesignNativeSymbol {
    /// Writes straight BGRA for GPUI, at the requested backing dimensions.
    static func render(
        _ name: String, tint: UInt32, points: Double, pixels: Int,
        into buffer: UnsafeMutablePointer<UInt8>
    ) -> Bool {
        guard points.isFinite, points > 0, (1...256).contains(pixels),
              let symbol = NSImage(systemSymbolName: name, accessibilityDescription: nil)?
                .withSymbolConfiguration(.init(pointSize: points * 13 / 16, weight: .medium)),
              symbol.size.width > 0, symbol.size.height > 0,
              let bitmap = CGContext(
                data: buffer, width: pixels, height: pixels, bitsPerComponent: 8,
                bytesPerRow: pixels * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
              ) else { return false }

        bitmap.clear(CGRect(x: 0, y: 0, width: pixels, height: pixels))
        bitmap.scaleBy(x: Double(pixels) / points, y: Double(pixels) / points)
        // SF Symbols keep their own shapes at the size of the text beside them: a chevron stays
        // small and a gear fills the square. A symbol that is wider than the square shrinks to it.
        let ratio = min(1, points / max(symbol.size.width, symbol.size.height))
        let width = symbol.size.width * ratio
        let height = symbol.size.height * ratio
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: bitmap, flipped: false)
        // On the pixel grid, so that the edges stay sharp.
        let scale = Double(pixels) / points
        let x = ((points - width) / 2 * scale).rounded() / scale
        let y = ((points - height) / 2 * scale).rounded() / scale
        symbol.draw(in: NSRect(x: x, y: y, width: width, height: height))
        NSGraphicsContext.restoreGraphicsState()

        // Keep only the AppKit glyph's coverage. Rust supplies the appearance token.
        for index in stride(from: 0, to: pixels * pixels * 4, by: 4) {
            buffer[index] = UInt8(truncatingIfNeeded: tint)
            buffer[index + 1] = UInt8(truncatingIfNeeded: tint >> 8)
            buffer[index + 2] = UInt8(truncatingIfNeeded: tint >> 16)
        }
        return true
    }
}

@_cdecl("gh_design_symbol")
@MainActor
func ghDesignSymbol(
    _ name: UnsafePointer<CChar>, _ tint: UInt32, _ points: Double,
    _ pixels: Int, _ buffer: UnsafeMutablePointer<UInt8>
) -> Bool {
    DesignNativeSymbol.render(String(cString: name), tint: tint, points: points, pixels: pixels, into: buffer)
}
