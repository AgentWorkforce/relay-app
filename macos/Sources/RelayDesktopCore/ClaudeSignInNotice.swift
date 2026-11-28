import Foundation

/// The one notification posted when Claude Code cloud sessions stop for a
/// reason Claude Code's own sign-in fixes (`claude_code_sign_in`). Linux and
/// Windows keep the same words and rule in `models::claude_sign_in_notice`.
public enum ClaudeSignInNotice {
    public static let title = "Claude Code cloud sessions stopped"
    public static let body = "Sign in to Claude Code to resume them."
    /// The notification's button; it runs the same sign-in as Settings'
    /// *Sign in to Claude Code*.
    public static let actionLabel = "Sign in"

    /// The notification category and its button's identifier.
    public static let categoryID = "claude-code-sign-in"
    public static let signInActionID = "claude-code-sign-in.sign-in"

    /// The UserDefaults key that remembers this episode was notified, so a
    /// relaunch while it lasts posts nothing.
    public static let notifiedKey = "claudeCodeSignInNotified.v1"

    /// What to do with the latest health: post or not, and the flag to keep.
    public struct Decision: Equatable, Sendable {
        public let notify: Bool
        public let notified: Bool

        public init(notify: Bool, notified: Bool) {
            self.notify = notify
            self.notified = notified
        }
    }

    /// What answering the notification does.
    public enum Response: Equatable, Sendable {
        /// Its Sign in button: the same sign-in as Settings' button.
        case signIn
        /// A click on the notification itself: Claude Code's settings page.
        case openSettings
    }

    /// What answering a notification of `category` with `action` does;
    /// `nil` for another notification or a dismissal. `defaultAction` is
    /// the system's identifier for a click on the notification itself.
    public static func response(category: String, action: String, defaultAction: String) -> Response? {
        guard category == categoryID else { return nil }
        if action == signInActionID { return .signIn }
        return action == defaultAction ? .openSettings : nil
    }

    /// Whether a refusal of an earlier sign-in should stop showing: the
    /// core reports health that no longer offers the sign-in.
    public static func clearsRefusal(_ health: ClaudeCloudHealth?) -> Bool {
        guard let health else { return false }
        return !ClaudeCloudHealthCopy.offersSignIn(health)
    }

    /// The flag kept in `defaults` under `notifiedKey`, applied to each
    /// health the core reports.
    public struct Store {
        private let defaults: UserDefaults

        public init(defaults: UserDefaults) {
            self.defaults = defaults
        }

        public var notified: Bool { defaults.bool(forKey: ClaudeSignInNotice.notifiedKey) }

        /// Keeps the flag `decide` returns; whether to post now.
        public func note(_ health: ClaudeCloudHealth?) -> Bool {
            let decision = ClaudeSignInNotice.decide(health, notified: notified)
            if decision.notified != notified { defaults.set(decision.notified, forKey: ClaudeSignInNotice.notifiedKey) }
            return decision.notify
        }
    }

    /// One notification per episode: posted when the sign-in is first
    /// offered, never again while it stays offered, and allowed again once
    /// the core reports health without it. No health (not reported yet,
    /// signed out, cloud sessions off) changes nothing.
    public static func decide(_ health: ClaudeCloudHealth?, notified: Bool) -> Decision {
        guard let health else { return Decision(notify: false, notified: notified) }
        guard ClaudeCloudHealthCopy.offersSignIn(health) else { return Decision(notify: false, notified: false) }
        return Decision(notify: !notified, notified: true)
    }
}
