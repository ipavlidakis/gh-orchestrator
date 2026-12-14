import Foundation

/// The initial GitHub response for a device sign-in.
public struct GitHubDeviceAuthorization: Codable, Equatable, Sendable {
    /// The code the client sends to the token endpoint while polling.
    public let deviceCode: String
    /// The code the caller presents to the user.
    public let userCode: String
    /// The page where the user enters the code.
    public let verificationURI: URL
    /// The lifetime of the device code in seconds.
    public let expiresIn: Int
    /// The initial delay between token requests, in seconds.
    public let interval: Int

    /// Creates a device authorization and clamps the poll interval to at least one second.
    public init(
        deviceCode: String,
        userCode: String,
        verificationURI: URL,
        expiresIn: Int,
        interval: Int
    ) {
        self.deviceCode = deviceCode
        self.userCode = userCode
        self.verificationURI = verificationURI
        self.expiresIn = expiresIn
        self.interval = max(interval, 1)
    }

    /// Calculates when the device code expires from the supplied reference time.
    public func expirationDate(from now: Date) -> Date {
        now.addingTimeInterval(TimeInterval(max(expiresIn, 0)))
    }

    enum CodingKeys: String, CodingKey {
        case deviceCode = "device_code"
        case userCode = "user_code"
        case verificationURI = "verification_uri"
        case expiresIn = "expires_in"
        case interval
    }
}
