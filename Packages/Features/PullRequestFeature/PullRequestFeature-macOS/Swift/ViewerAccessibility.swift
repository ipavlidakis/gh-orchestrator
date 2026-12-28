import AppKit
import ObjectiveC

/// AccessKit answers for the content view of a GPUI window and names only the elements that GPUI draws.
/// This adds the AppKit views in the window: the comment cards, the Conversation page and the file filter.
@MainActor
enum ViewerAccessibility {
    private static var extended: Set<ObjectIdentifier> = []

    static func includeNativeViews(in window: NSWindow) {
        // AccessKit gives the view a class of its own, which all windows share.
        guard let content = window.contentView, let type = object_getClass(content),
              NSStringFromClass(type).hasPrefix("AccessKit"), extended.insert(ObjectIdentifier(type)).inserted else { return }
        let children = #selector(NSView.accessibilityChildren)
        if let method = class_getInstanceMethod(type, children) {
            typealias Function = @convention(c) (NSView, Selector) -> NSArray?
            let original = unsafeBitCast(method_getImplementation(method), to: Function.self)
            let combined: @convention(block) (NSView) -> NSArray? = { view in
                let drawn = original(view, children) as? [Any] ?? []
                return MainActor.assumeIsolated { drawn + nativeElements(in: view) } as NSArray
            }
            method_setImplementation(method, imp_implementationWithBlock(combined))
        }
        let hitTest = #selector(NSView.accessibilityHitTest(_:))
        if let method = class_getInstanceMethod(type, hitTest) {
            typealias Function = @convention(c) (NSView, Selector, NSPoint) -> AnyObject?
            let original = unsafeBitCast(method_getImplementation(method), to: Function.self)
            let combined: @convention(block) (NSView, NSPoint) -> AnyObject? = { view, point in
                let native: Any? = MainActor.assumeIsolated {
                    for case let element as any NSAccessibilityProtocol in nativeElements(in: view)
                    where element.accessibilityFrame().contains(point) { return (element as? NSObject)?.accessibilityHitTest(point) }
                    return nil
                }
                return native as AnyObject? ?? original(view, hitTest, point)
            }
            method_setImplementation(method, imp_implementationWithBlock(combined))
        }
    }

    private static func nativeElements(in view: NSView) -> [Any] {
        NSAccessibility.unignoredChildren(from: view.subviews.filter { !$0.isHidden })
    }
}
