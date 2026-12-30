import AppKit

@_cdecl("gh_viewer_supports_toolbar_glass")
func gh_viewer_supports_toolbar_glass(_ id: UInt64) -> Bool {
#if compiler(>=6.2)
    MainActor.assumeIsolated {
        guard #available(macOS 26.0, *) else { return false }
        return ViewerMount.mounts[id]?.root != nil
            && !NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency
    }
#else
    // Xcode 16 builds against the macOS 15 SDK, which has no glass view.
    false
#endif
}

@_cdecl("gh_viewer_layout_toolbar_glass")
func gh_viewer_layout_toolbar_glass(
    _ id: UInt64, _ leading: Bool, _ x: Double, _ y: Double,
    _ width: Double, _ height: Double, _ variant: UInt8
) {
#if compiler(>=6.2)
    MainActor.assumeIsolated {
        guard #available(macOS 26.0, *), let mount = ViewerMount.mounts[id],
              let root = mount.root else { return }
        let key = leading ? 0 : 1
        let existing = mount.toolbarGlass[key] as? ViewerToolbarGlass
        guard width > 0, height > 0, gh_viewer_supports_toolbar_glass(id) else {
            mount.toolbarGlass.removeValue(forKey: key)?.removeFromSuperview()
            return
        }
        let glass = existing ?? ViewerToolbarGlass()
        let origin = root.isFlipped ? y : root.bounds.height - y - height
        let frame = NSRect(x: x, y: origin, width: width, height: height).insetBy(dx: 3, dy: 3)
        if glass.frame != frame { glass.frame = frame }
        glass.apply(leading: leading, variant: variant)
        if existing == nil {
            mount.toolbarGlass[key] = glass
            root.addSubview(glass, positioned: .above, relativeTo: nil)
        }
    }
#endif
}

@_cdecl("gh_viewer_draw_toolbar_outline")
func gh_viewer_draw_toolbar_outline(_ id: UInt64, _ leading: Bool, _ index: UInt8, _ rgba: UInt32) {
#if compiler(>=6.2)
    MainActor.assumeIsolated {
        guard #available(macOS 26.0, *),
              let glass = ViewerMount.mounts[id]?.toolbarGlass[leading ? 0 : 1] as? ViewerToolbarGlass
        else { return }
        glass.drawOutline(index: Int(index), rgba: rgba)
    }
#endif
}

#if compiler(>=6.2)
/// The chrome paint layer follows GPUI's control bounds. Input, accessible names,
/// toggle semantics, focus and tooltip delivery stay with the underlying controls.
@available(macOS 26.0, *)
@MainActor
private final class ViewerToolbarGlass: NSGlassEffectView {
    private var variant: UInt8?
    private var outlines: [NSView] = []

    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func isAccessibilityElement() -> Bool { false }
    override func accessibilityChildren() -> [Any]? { [] }

    func apply(leading: Bool, variant: UInt8) {
        guard self.variant != variant else { return }
        self.variant = variant
        let symbols = leading
            ? ["sidebar.left"]
            : ["gearshape"]
        let content = NSStackView()
        content.frame = bounds
        content.orientation = .horizontal
        content.alignment = .centerY
        content.distribution = .fillEqually
        content.spacing = 8
        content.autoresizingMask = [.width, .height]
        let diameter: CGFloat = leading ? 26 : 22
        outlines = symbols.map { symbol in
            let icon = NSImageView(frame: NSRect(x: 0, y: 0, width: diameter, height: diameter))
            icon.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)?
                .withSymbolConfiguration(.init(pointSize: leading ? 14 : 13, weight: .medium))
            // Variant 2 of the leading group: the section has no sidebar.
            icon.contentTintColor = leading && variant == 2 ? .disabledControlTextColor : .labelColor
            icon.imageScaling = .scaleNone
            let outline = NSView()
            outline.wantsLayer = true
            outline.layer?.cornerRadius = diameter / 2
            outline.translatesAutoresizingMaskIntoConstraints = false
            outline.addSubview(icon)
            let slot = NSView()
            slot.addSubview(outline)
            content.addArrangedSubview(slot)
            NSLayoutConstraint.activate([
                slot.heightAnchor.constraint(equalToConstant: diameter),
                outline.centerXAnchor.constraint(equalTo: slot.centerXAnchor),
                outline.centerYAnchor.constraint(equalTo: slot.centerYAnchor),
                outline.widthAnchor.constraint(equalToConstant: diameter),
                outline.heightAnchor.constraint(equalToConstant: diameter),
            ])
            return outline
        }
        cornerRadius = leading ? 14 : 12
        contentView = content
    }

    func drawOutline(index: Int, rgba: UInt32) {
        guard outlines.indices.contains(index), let layer = outlines[index].layer else { return }
        let alpha = CGFloat(rgba & 0xFF) / 255
        if alpha == 0 {
            layer.borderWidth = 0
        } else {
            layer.borderColor = NSColor(
                srgbRed: CGFloat((rgba >> 24) & 0xFF) / 255,
                green: CGFloat((rgba >> 16) & 0xFF) / 255,
                blue: CGFloat((rgba >> 8) & 0xFF) / 255,
                alpha: alpha
            ).cgColor
            layer.borderWidth = 2
        }
    }
}
#endif
