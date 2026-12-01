import Foundation

enum SoundCloudRequest {
    private static let hosts: Set<String> = [
        "api-v2.soundcloud.com", "api.soundcloud.com", "soundcloud.com",
    ]
    private static let maxResponseBytes = 4 * 1024 * 1024

    private static let session: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 10
        config.timeoutIntervalForResource = 15
        config.httpShouldSetCookies = false
        config.httpCookieStorage = nil
        config.urlCredentialStorage = nil
        config.urlCache = nil
        return URLSession(configuration: config, delegate: RedirectGuard(), delegateQueue: nil)
    }()

    static func allows(_ url: URL) -> Bool {
        guard let components = URLComponents(url: url, resolvingAgainstBaseURL: false),
              components.scheme?.lowercased() == "https",
              let host = components.host?.lowercased(), components.fragment == nil,
              components.user == nil, components.password == nil,
              components.port == nil || components.port == 443 else { return false }
        if host == "raw.githubusercontent.com" {
            return components.percentEncodedPath == "/sinkies-gnev/gnevify/main/updates/stable.json" && components.query == nil
        }
        if hosts.contains(host) { return true }
        let path = components.percentEncodedPath
        if host == "open.spotify.com" {
            return path.range(of: #"^/embed/playlist/[A-Za-z0-9]{22}/?$"#, options: .regularExpression) != nil
        }
        if host == "api.music.yandex.ru" {
            let pattern = #"^(?:/playlist/(?:(?:ch|lk|ar)\.)?[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}|/users/(?!\.{1,2}/)[A-Za-z0-9._-]{1,128}/playlists/[1-9][0-9]{0,9})/?$"#
            return path.range(of: pattern, options: .regularExpression) != nil
        }
        return false
    }

    static func response(for url: URL) async throws -> (Int, String) {
        guard Self.allows(url) else { throw URLError(.unsupportedURL) }
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
        request.httpMethod = "GET"
        let (bytes, response) = try await session.bytes(for: request)
        guard let http = response as? HTTPURLResponse, let finalURL = http.url,
              Self.allows(finalURL) else { throw URLError(.badServerResponse) }
        guard http.expectedContentLength <= Int64(Self.maxResponseBytes) else {
            bytes.task.cancel()
            throw URLError(.dataLengthExceedsMaximum)
        }
        var body = Data()
        for try await byte in bytes {
            guard body.count < Self.maxResponseBytes else {
                bytes.task.cancel()
                throw URLError(.dataLengthExceedsMaximum)
            }
            body.append(byte)
        }
        return (http.statusCode, String(decoding: body, as: UTF8.self))
    }

    private final class RedirectGuard: NSObject, URLSessionTaskDelegate {
        func urlSession(
            _ session: URLSession,
            task: URLSessionTask,
            willPerformHTTPRedirection response: HTTPURLResponse,
            newRequest request: URLRequest,
            completionHandler: @escaping (URLRequest?) -> Void
        ) {
            guard request.httpMethod == "GET", let url = request.url, SoundCloudRequest.allows(url) else {
                completionHandler(nil)
                return
            }
            completionHandler(request)
        }
    }
}
