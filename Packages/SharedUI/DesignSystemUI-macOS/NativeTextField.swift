import AppKit

/// Shared configuration and edit delivery for hosted AppKit fields.
@MainActor
final class DesignTextBinding: NSObject, NSSearchFieldDelegate {
    let field: NSTextField
    private var lastValue: String
    private let deferred: Bool
    private let edited: (String) -> Void
    private let dispose: (@Sendable () -> Void)?

    init(
        field: NSTextField, label: String, placeholder: String, value: String,
        immediateSearch: Bool = false, deferred: Bool = false,
        dispose: (@Sendable () -> Void)? = nil,
        edited: @escaping (String) -> Void
    ) {
        self.field = field
        self.lastValue = value
        self.dispose = dispose
        self.deferred = deferred
        self.edited = edited
        super.init()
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

    func setValue(_ value: String) {
        lastValue = value
        if field.stringValue != value { field.stringValue = value }
    }

    func controlTextDidChange(_ notification: Notification) { deliverEdit() }
    func controlTextDidEndEditing(_ notification: Notification) { deliverEdit() }

    @objc private func deliverEdit() {
        if let editor = field.currentEditor() as? NSTextView, editor.hasMarkedText() { return }
        let value = field.stringValue
        guard value != lastValue else { return }
        lastValue = value
        if deferred {
            DispatchQueue.main.async { [weak self] in self?.edited(value) }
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
    let field = search ? NSSearchField() : NSTextField()
    field.isEditable = true
    field.isSelectable = true
    field.isBezeled = true
    field.drawsBackground = true
    let binding = DesignTextBinding(
        field: field, label: decode(label, labelLength),
        placeholder: decode(placeholder, placeholderLength), value: decode(value, valueLength),
        immediateSearch: search, deferred: true, dispose: { callback.dispose(callback.context) }
    ) { value in
        Array(value.utf8).withUnsafeBufferPointer {
            callback.invoke(callback.context, $0.baseAddress, $0.count)
        }
    }
    view.pointee = Unmanaged.passUnretained(field).toOpaque()
    return Unmanaged.passRetained(binding).toOpaque()
}

@_cdecl("gh_design_field_set")
@MainActor
func ghDesignFieldSet(_ owner: UnsafeMutableRawPointer, _ value: UnsafePointer<UInt8>, _ count: Int) {
    Unmanaged<DesignTextBinding>.fromOpaque(owner).takeUnretainedValue().setValue(decode(value, count))
}

@_cdecl("gh_design_field_release")
@MainActor
func ghDesignFieldRelease(_ owner: UnsafeMutableRawPointer) {
    Unmanaged<DesignTextBinding>.fromOpaque(owner).release()
}

private func decode(_ bytes: UnsafePointer<UInt8>, _ count: Int) -> String {
    String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self)
}
