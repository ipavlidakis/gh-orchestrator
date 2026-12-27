import AppKit

/// A round icon button that uses Liquid Glass where the system has it.
final class ViewerActionButton: NSButton {
    static let actionDiameter: CGFloat = 28
    private weak var glassContainer: NSView?
    var actionContainer: NSView { glassContainer ?? self }

    func layoutAction(in frame: NSRect) {
        actionContainer.frame = frame
        if let superview, glassContainer != nil {
            glassContainer?.layoutSubtreeIfNeeded()
            self.frame = superview.bounds
        }
    }

    func updateActionSurface() {
#if compiler(>=6.2)
        var solid = NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency
#if FRONTEND_RENDER_FIXTURE
        solid = solid || ProcessInfo.processInfo.environment["GHO_FRONTEND_FIXTURE_SOLID"] == "1"
#endif
        if #available(macOS 26.0, *), !solid {
            guard glassContainer == nil, let parent = superview else { return }
            let window = self.window
            let focused = window?.firstResponder === self
            let glass = NSGlassEffectView(frame: NSRect(
                origin: frame.origin, size: NSSize(width: Self.actionDiameter, height: Self.actionDiameter)
            ))
            glass.cornerRadius = Self.actionDiameter / 2
            glass.setAccessibilityElement(false)
            parent.addSubview(glass, positioned: .above, relativeTo: self)
            removeFromSuperview()
            isBordered = false
            glassContainer = glass
            let content = NSView(frame: glass.bounds)
            frame = content.bounds
            autoresizingMask = [.width, .height]
            content.addSubview(self)
            glass.contentView = content
            if focused { window?.makeFirstResponder(self) }
            return
        }
        if #available(macOS 26.0, *), let glass = glassContainer as? NSGlassEffectView,
           let parent = glass.superview {
            let window = self.window
            let focused = window?.firstResponder === self
            removeFromSuperview()
            glass.contentView = nil
            glassContainer = nil
            autoresizingMask = []
            frame = glass.frame
            parent.addSubview(self, positioned: .above, relativeTo: glass)
            glass.removeFromSuperview()
            if focused { window?.makeFirstResponder(self) }
        }
#endif
        isBordered = true
        bezelStyle = .circular
    }
}
