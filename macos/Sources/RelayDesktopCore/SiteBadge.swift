import Foundation

/// Which Agent Relay site the signed-in account is on, as the sidebar header
/// and Needs your input name it: "Production", "Staging", or a custom host.
/// Read from the site the core reports for the account, so the window says
/// which environment it is showing. Linux and Windows decide and word it the
/// same way (`gtk/src/models/site.rs`, `SiteBadge`).
///
/// Only a site's host is ever shown: never its path, query or user info.
public enum SiteBadge: Equatable, Sendable {
    case production
    case staging
    /// Any other site, by its host (and port, when it has one); nil when the
    /// site is no URL with a host.
    case custom(host: String?)

    /// The hosts production serves the app and its API from.
    static let productionHosts: Set<String> = ["agentrelay.com", "www.agentrelay.com", "app.agentrelay.com", "api.agentrelay.com"]
    /// The hosts the public staging site serves the app and its API from.
    static let stagingHosts: Set<String> = ["public-staging.agentrelay.com", "app.public-staging.agentrelay.com", "api.public-staging.agentrelay.com"]
    /// The longest host the badge shows.
    static let mostHost = 64

    /// The badge for the account's site (`site_url`).
    public init(siteURL: String?) {
        guard let text = siteURL?.trimmingCharacters(in: .whitespacesAndNewlines),
              let components = URLComponents(string: text),
              let host = components.host?.lowercased(), !host.isEmpty else {
            self = .custom(host: nil)
            return
        }
        let secure = components.scheme?.lowercased() == "https"
        let port = components.port
        if secure, port == nil || port == 443 {
            if Self.productionHosts.contains(host) { self = .production; return }
            if Self.stagingHosts.contains(host) { self = .staging; return }
        }
        let shown = port.map { "\(host):\($0)" } ?? host
        self = .custom(host: shown.count <= Self.mostHost ? shown : String(shown.prefix(Self.mostHost)) + "…")
    }

    /// What the badge says.
    public var label: String {
        switch self {
        case .production: return "Production"
        case .staging: return "Staging"
        case .custom(let host?): return "Custom host (\(host))"
        case .custom(nil): return "Custom host"
        }
    }

    /// Whether the badge stands out: any site but production.
    public var isProduction: Bool { self == .production }

    /// The badge with the workspace beside it: "Production · Acme".
    public static func heading(site: SiteBadge, workspace: String) -> String {
        "\(site.label) · \(workspace)"
    }

    /// Needs your input's hint when its list is empty: which site and
    /// workspace it is showing, since items filed on another site's
    /// account never appear here.
    public static func ownerInboxEmptyHint(site: SiteBadge, workspace: String) -> String {
        "Showing \(heading(site: site, workspace: workspace)). Items filed on another environment won't appear here."
    }
}
