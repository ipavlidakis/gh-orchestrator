import Foundation

/// An editable Markdown task marker in a pull request description.
public struct PRDescriptionTask: Encodable, Sendable {
    /// The UTF-16 offset of the checkbox marker character in the original Markdown.
    public let offset: Int
    public let checked: Bool

    /// Finds editable Markdown tasks in source order, skipping comments and fenced code blocks.
    ///
    /// Descriptions containing HTML inputs return an empty array.
    public static func items(in body: String) -> [Self] {
        // shortcut: ambiguous HTML stays read-only; use a full Markdown parser if those descriptions need editing.
        guard body.range(of: "<input", options: .caseInsensitive) == nil else { return [] }
        let task = try! NSRegularExpression(pattern: #"^[ \t]*(?:>[ \t]*)*(?:[-+*]|[0-9]{1,9}[.)])[ \t]+\[([ xX])\](?:[ \t]|$)"#)
        let fence = try! NSRegularExpression(pattern: #"^[ \t]*(?:>[ \t]*)*(?:(?:[-+*]|[0-9]{1,9}[.)])[ \t]+)?(`{3,}|~{3,})(.*)$"#)
        let comments = try! NSRegularExpression(pattern: #"<!--[\s\S]*?(?:-->|$)"#)
        let hidden = comments.matches(in: body, range: NSRange(body.startIndex..., in: body)).map(\.range)
        var activeFence: (String, Int)?
        var result: [Self] = []
        body.enumerateSubstrings(in: body.startIndex..., options: .byLines) { line, range, _, _ in
            guard let line else { return }
            let lineRange = NSRange(range, in: body)
            if hidden.contains(where: { NSIntersectionRange($0, lineRange).length > 0 }) { return }
            let full = NSRange(line.startIndex..., in: line)
            if let match = fence.firstMatch(in: line, range: full) {
                let marker = (line as NSString).substring(with: match.range(at: 1))
                let tail = (line as NSString).substring(with: match.range(at: 2))
                let character = String(marker.prefix(1))
                if let current = activeFence {
                    if character == current.0 && marker.count >= current.1 && tail.trimmingCharacters(in: .whitespaces).isEmpty { activeFence = nil }
                } else { activeFence = (character, marker.count) }
                return
            }
            guard activeFence == nil, let match = task.firstMatch(in: line, range: full) else { return }
            let marker = match.range(at: 1)
            result.append(Self(offset: lineRange.location + marker.location, checked: (line as NSString).substring(with: marker) != " "))
        }
        return result
    }
}
