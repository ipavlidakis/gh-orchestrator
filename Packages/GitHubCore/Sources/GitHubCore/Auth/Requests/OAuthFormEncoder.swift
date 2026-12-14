import Foundation

struct OAuthFormEncoder {
    func encode(_ queryItems: [URLQueryItem]) -> Data {
        var allowed = CharacterSet.urlQueryAllowed
        allowed.remove(charactersIn: ":#[]@!$&'()*+,;=/?")

        let payload = queryItems.map { item in
            let name = item.name.addingPercentEncoding(withAllowedCharacters: allowed) ?? item.name
            let value = item.value ?? ""
            let encodedValue = value.addingPercentEncoding(withAllowedCharacters: allowed) ?? value
            return "\(name)=\(encodedValue)"
        }.joined(separator: "&")

        return Data(payload.utf8)
    }
}
