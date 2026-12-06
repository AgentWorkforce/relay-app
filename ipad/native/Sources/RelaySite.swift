import Foundation

/// A mobile build signs in to one site. The Alpha build has its own bundle ID,
/// app container, Keychain service and APNs topic.
struct RelaySite: Equatable {
    let origin: String
    let defaultRelaycast: String

    static let production = RelaySite(
        origin: "https://agentrelay.com",
        defaultRelaycast: "https://cast.agentrelay.com")
    static let staging = RelaySite(
        origin: "https://app.public-staging.agentrelay.com",
        defaultRelaycast: "https://cast.public-staging.agentrelay.com")

    static let current: RelaySite = {
        #if RELAY_STAGING
        .staging
        #else
        .production
        #endif
    }()

    var cloudAPI: String { origin + "/cloud/api/v1" }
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
