import Foundation

struct GitHubDeviceAuthorizationRequest: Sendable {
    let clientID: String
    let scope: String

    init(
        clientID: String,
        scopes: [String]
    ) {
        self.clientID = clientID
        self.scope = scopes.joined(separator: " ")
    }

    func encodedForm() -> Data {
        var queryItems = [URLQueryItem(name: "client_id", value: clientID)]

        if !scope.isEmpty {
            queryItems.append(URLQueryItem(name: "scope", value: scope))
        }

        return OAuthFormEncoder().encode(queryItems)
    }
}
