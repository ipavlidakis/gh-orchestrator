import AppKit

/// Shared configuration and edit delivery for hosted AppKit fields.
@MainActor
final class DesignTextBinding: NSObject, NSSearchFieldDelegate {
    let field: NSTextField
    private var lastValue: String
    private var revision = 0
    private var replacing = false
    private let deferred: Bool
    private let edited: (String) -> Void
    private let dispose: (@Sendable () -> Void)?

    init(
        search: Bool, hostedField: NSSearchField? = nil, label: String, placeholder: String, value: String,
        immediateSearch: Bool = false, deferred: Bool = false,
        dispose: (@Sendable () -> Void)? = nil,
        edited: @escaping (String) -> Void
    ) {
        let field = hostedField ?? (search ? NSSearchField() : NSTextField())
        self.field = field
        self.lastValue = value
        self.dispose = dispose
        self.deferred = deferred
        self.edited = edited
        super.init()
        if hostedField == nil {
            field.isEditable = true
            field.isSelectable = true
            field.isBezeled = true
            field.drawsBackground = true
        }
        field.placeholderString = placeholder
        field.setAccessibilityLabel(label)
        field.setAccessibilityRole(.textField)
        if field is NSSearchField { field.setAccessibilitySubrole(.searchField) }
        field.stringValue = value
        field.delegate = self
        if let search = field as? NSSearchField, immediateSearch {
            search.sendsSearchStringImmediately = true
            search.target = self
            search.action = #selector(deliverEdit)
        }
    }

    deinit { dispose?() }

    @discardableResult
    func setValue(_ value: String) -> Bool {
        guard value != lastValue else { return false }
        revision += 1
        replacing = true
        defer { replacing = false }
        lastValue = value
        if let editor = field.currentEditor() as? NSTextView {
            let selection = editor.selectedRange()
            if editor.hasMarkedText() { editor.unmarkText() }
            field.stringValue = value
            editor.string = value
            let length = value.utf16.count
            let start = min(selection.location, length)
            editor.setSelectedRange(NSRange(location: start, length: min(selection.length, length - start)))
        } else {
            field.stringValue = value
        }
        return true
    }

    func owns(_ responder: NSResponder?) -> Bool {
        guard let responder else { return false }
        return responder === field || responder === field.currentEditor()
    }

    func controlTextDidChange(_ notification: Notification) { deliverEdit() }
    func controlTextDidEndEditing(_ notification: Notification) { deliverEdit() }

    @objc private func deliverEdit() {
        guard !replacing else { return }
        if let editor = field.currentEditor() as? NSTextView, editor.hasMarkedText() { return }
        let value = field.stringValue
        guard value != lastValue else { return }
        lastValue = value
        if deferred {
            let revision = revision
            DispatchQueue.main.async { [weak self] in
                guard let self, self.revision == revision else { return }
                self.edited(value)
            }
        } else {
            edited(value)
        }
    }
}

/// A callback retained by the field binding and invoked only on the main queue.
private struct DesignEditCallback: @unchecked Sendable {
    let context: UnsafeMutableRawPointer
    let invoke: @convention(c) (UnsafeMutableRawPointer, UnsafePointer<UInt8>?, Int) -> Void
    let dispose: @convention(c) (UnsafeMutableRawPointer) -> Void
}

@_cdecl("gh_design_field_create")
@MainActor
func ghDesignFieldCreate(
    _ search: Bool, _ label: UnsafePointer<UInt8>, _ labelLength: Int,
    _ placeholder: UnsafePointer<UInt8>, _ placeholderLength: Int,
    _ value: UnsafePointer<UInt8>, _ valueLength: Int,
    _ context: UnsafeMutableRawPointer,
    _ edited: @escaping @convention(c) (UnsafeMutableRawPointer, UnsafePointer<UInt8>?, Int) -> Void,
    _ dispose: @escaping @convention(c) (UnsafeMutableRawPointer) -> Void,
    _ view: UnsafeMutablePointer<UnsafeMutableRawPointer?>
) -> UnsafeMutableRawPointer {
    let callback = DesignEditCallback(context: context, invoke: edited, dispose: dispose)
    let binding = DesignTextBinding(
        search: search, label: decode(label, labelLength),
        placeholder: decode(placeholder, placeholderLength), value: decode(value, valueLength),
        immediateSearch: search, deferred: true, dispose: { callback.dispose(callback.context) }
    ) { value in
        Array(value.utf8).withUnsafeBufferPointer {
            callback.invoke(callback.context, $0.baseAddress, $0.count)
        }
    }
    view.pointee = Unmanaged.passUnretained(binding.field).toOpaque()
    return Unmanaged.passRetained(binding).toOpaque()
}

@_cdecl("gh_design_field_set")
@MainActor
func ghDesignFieldSet(_ owner: UnsafeMutableRawPointer, _ value: UnsafePointer<UInt8>, _ count: Int) {
    Unmanaged<DesignTextBinding>.fromOpaque(owner).takeUnretainedValue().setValue(decode(value, count))
}

@_cdecl("gh_design_field_set_enabled")
@MainActor
func ghDesignFieldSetEnabled(_ owner: UnsafeMutableRawPointer, _ enabled: Bool) {
    Unmanaged<DesignTextBinding>.fromOpaque(owner).takeUnretainedValue().field.isEnabled = enabled
}

@_cdecl("gh_design_field_set_background")
@MainActor
func ghDesignFieldSetBackground(_ owner: UnsafeMutableRawPointer, _ red: Float, _ green: Float, _ blue: Float) {
    let field = Unmanaged<DesignTextBinding>.fromOpaque(owner).takeUnretainedValue().field
    field.wantsLayer = true
    field.layer?.backgroundColor = CGColor(
        srgbRed: CGFloat(red), green: CGFloat(green), blue: CGFloat(blue), alpha: 1
    )
}

@_cdecl("gh_design_field_release")
@MainActor
func ghDesignFieldRelease(_ owner: UnsafeMutableRawPointer) {
    Unmanaged<DesignTextBinding>.fromOpaque(owner).release()
}

private func decode(_ bytes: UnsafePointer<UInt8>, _ count: Int) -> String {
    String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self)
}
