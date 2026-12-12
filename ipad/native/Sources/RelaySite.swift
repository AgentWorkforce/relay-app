import Foundation

/// A mobile build signs in to one site. The Alpha build has its own bundle ID,
/// app container, Keychain service and APNs topic.
struct RelaySite: Equatable {
    let origin: String
    let apiOrigin: String
    /// Only older production credentials can omit their saved Relaycast origin.
    let legacyRelaycastFallback: String?

    static let production = RelaySite(
        origin: "https://agentrelay.com",
        apiOrigin: "https://agentrelay.com",
        legacyRelaycastFallback: "https://cast.agentrelay.com")
    static let staging = RelaySite(
        origin: "https://app.public-staging.agentrelay.com",
        apiOrigin: "https://api.public-staging.agentrelay.com",
        legacyRelaycastFallback: nil)

    static let current: RelaySite = {
        #if RELAY_STAGING
        .staging
        #else
        .production
        #endif
    }()

    var cloudAPI: String { apiOrigin + "/cloud/api/v1" }
    var siteHost: String { URL(string: origin)!.host! }

    func acceptsSignIn(_ url: URL) -> Bool {
        guard let components = URLComponents(url: url, resolvingAgainstBaseURL: false),
              components.scheme == "https",
              components.host == siteHost,
              components.port == nil || components.port == 443,
              components.user == nil, components.password == nil else { return false }
        return true
    }
}
