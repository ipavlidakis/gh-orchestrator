import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// A bounded response to one Actions log request.
public struct ActionsLogHTTPResponse: Sendable {
    public let response: HTTPURLResponse
    public let bytes: Data
    public let isTruncated: Bool

    /// Creates a response containing no more than the transport's requested byte limit.
    public init(response: HTTPURLResponse, bytes: Data = Data(), isTruncated: Bool = false) {
        self.response = response
        self.bytes = bytes
        self.isTruncated = isTruncated
    }
}
