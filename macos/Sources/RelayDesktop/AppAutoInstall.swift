import Foundation
import RelayDesktopCore

/// What an automatic install decides, for the build profiles in
/// `profiles` only; every other build offers updates as before. The GTK
/// counterpart is `gtk/src/ui/auto_update/policy.rs` and must read the
/// same, word for word.
enum AppAutoInstall {
    /// The build profiles that install a published stable release by
    /// themselves, by profile id.
    /// The second is its replica, for proving the automatic path on a signed
    /// test build. GTK's list is identical.
    static let profiles: Set<String> = ["m5lxqm2osk", "aae2e"]
    /// How often those builds read the release feed, whatever the person
    /// chose for automatic checks.
    static let checkInterval: TimeInterval = 2 * 60 * 60
    /// How long the notice shows before the install starts.
    static let noticeSeconds: UInt64 = 60
    /// How often a held install looks again.
    static let recheckSeconds: UInt64 = 60
    /// The longest a spawn or an upload handover holds the install. Both are
    /// recovered after a restart, so this only avoids interrupting them.
    static let handoverWait: TimeInterval = 10 * 60
    /// Installs tried per version before automatic installs stop for it.
    static let maxAttempts = 3
    static let attemptsKey = "automaticAppInstallAttempts"

    static func enabled(profileID: String) -> Bool { profiles.contains(profileID) }

    /// The automatic installs tried for one version, kept across restarts.
    struct Attempts: Codable, Equatable {
        var version: String
        var count: Int
        var error: String?

        static func read(_ defaults: UserDefaults) -> Attempts? {
            guard let data = defaults.data(forKey: AppAutoInstall.attemptsKey) else { return nil }
            return try? JSONDecoder().decode(Attempts.self, from: data)
        }

        func save(_ defaults: UserDefaults) {
            guard let data = try? JSONEncoder().encode(self) else { return }
            defaults.set(data, forKey: AppAutoInstall.attemptsKey)
        }

        /// Counted before the install starts, so a crash during it counts.
        static func begin(_ previous: Attempts?, version: String) -> Attempts {
            guard let previous, previous.version == version else { return Attempts(version: version, count: 1) }
            return Attempts(version: version, count: previous.count + 1, error: previous.error)
        }

        func failed(_ error: String) -> Attempts {
            Attempts(version: version, count: count, error: error)
        }
    }

    enum Plan: Equatable {
        case off
        case refused(String)
        /// Updating here would stop the agents, for this reason: the release
        /// is downloaded and verified, then the person chooses Update now.
        case manual(String)
        case gaveUp(String)
        case install
    }

    /// Only a strictly newer stable release from the signed release feed is
    /// ever installed. `restartStopsAgents` says why updating here would
    /// stop agents, or nil when it would not.
    static func plan(enabled: Bool, version: String, installed: String, signedFeed: Bool,
                     restartStopsAgents: String?, attempts: Attempts?) -> Plan {
        guard enabled, !version.contains("-"), AppUpdateMetadata.isNewer(version, than: installed) else { return .off }
        guard signedFeed else {
            return .refused("Version \(version) was not installed automatically: it did not come from the signed release feed.")
        }
        if let attempts, attempts.version == version, attempts.count >= maxAttempts {
            let reason = (attempts.error ?? "it did not finish").trimmingCharacters(in: CharacterSet(charactersIn: "."))
            return .gaveUp("Automatic update to \(version) stopped after \(maxAttempts) attempts (\(reason)). This version keeps running; choose Update to try again.")
        }
        if let why = restartStopsAgents { return .manual(why) }
        return .install
    }

    /// Quitting stops the core when the person turned off keeping agents
    /// connected after quitting (`AppModel.shutdown`).
    static let agentsStopOnQuit = "Agent Relay is set to disconnect your agents when it quits, so updating would stop them"

    /// The link the notification carries: the app opens Software updates in
    /// Settings for it instead of a browser.
    static let settingsLink = "agent-relay-desktop-internal:settings/software-updates"
    /// The notification's category and actions.
    static let category = "automatic-update"
    static let scheduledCategory = "automatic-update-scheduled"
    static let laterAction = "later"
    static let updateNowAction = "update-now"

    /// "Automatically check for updates" in a build that installs updates by
    /// itself: on, and not the person's to turn off.
    static let settingDetail = "Agent Relay checks every 2 hours and installs a new stable version by itself after a 1-minute notice, once you are not using it. Where it cannot restart without stopping your agents, it downloads the update and you choose when to install it."

    /// A manual install's release while it downloads.
    static func manual(version: String, why: String) -> String {
        "Version \(version) is available and is being downloaded. It is not installed automatically: \(why)."
    }

    /// A manual install's release once it is downloaded and verified.
    static func ready(version: String, why: String) -> String {
        "Version \(version) is downloaded and verified. It is not installed automatically: \(why). Choose Update now to install it."
    }

    /// The notification for `ready`.
    static func readyNotice(version: String) -> String {
        "Agent Relay \(version) is downloaded and verified. Choose Update now to install it."
    }

    /// A manual install's release that could not be downloaded ahead.
    static func notReady(version: String, why: String, error: String) -> String {
        let error = error.trimmingCharacters(in: CharacterSet(charactersIn: "."))
        return "Version \(version) is available but could not be downloaded ahead (\(error)). It is not installed automatically: \(why). Choose Update now to try again."
    }

    static func notice(version: String) -> String {
        "Agent Relay will update to \(version) in 1 minute. Choose Later to wait, or Update to install now."
    }

    static func held(version: String, hold: Hold) -> String {
        "Agent Relay will update to \(version) once \(hold.reason). Choose Update to install now."
    }

    static func later(version: String) -> String {
        "Agent Relay will offer to update to \(version) again at its next check. Choose Update to install it now."
    }

    enum Hold: Equatable {
        case window, spawn, upload

        var reason: String {
            switch self {
            case .window: return "you are not using it"
            case .spawn: return "the agent being started is running"
            case .upload: return "the upload in progress is handed over"
            }
        }
    }

    /// What holds an install that is due, or nil to install now. The person
    /// using the window holds it until they leave; a spawn or an upload in
    /// flight holds it at most `handoverWait`.
    static func hold(windowActive: Bool, spawning: Bool, uploading: Bool, waited: TimeInterval) -> Hold? {
        if windowActive { return .window }
        guard waited < handoverWait else { return nil }
        if spawning { return .spawn }
        if uploading { return .upload }
        return nil
    }

    /// Whether the core's `spawn-intents.json` lists a spawn in flight.
    static func spawning(dataDirectory: URL) -> Bool {
        guard let data = try? Data(contentsOf: dataDirectory.appendingPathComponent("spawn-intents.json")),
              let intents = try? JSONSerialization.jsonObject(with: data) as? [Any] else { return false }
        return !intents.isEmpty
    }
}
