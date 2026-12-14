import Foundation

struct GitHubDeviceAccessTokenPollRequest: Sendable {
    private static let deviceCodeGrantType = "urn:ietf:params:oauth:grant-type:device_code"

    let clientID: String
    let deviceCode: String

    func encodedForm() -> Data {
        let queryItems = [
            URLQueryItem(name: "client_id", value: clientID),
            URLQueryItem(name: "device_code", value: deviceCode),
            URLQueryItem(name: "grant_type", value: Self.deviceCodeGrantType),
        ]

        return OAuthFormEncoder().encode(queryItems)
    }
}
