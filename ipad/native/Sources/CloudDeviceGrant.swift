import Foundation
import UIKit
import CryptoKit
import Security

/// How sign-in answers one RFC 8628 device-token error from Cloud.
enum CloudDeviceGrantPoll: Equatable {
    case keepPolling
    case slowDown
    /// The device code can never succeed again: Cloud already used it, the
    /// person denied it, or it expired. Keeping it would replay it on every
    /// launch, so sign-in forgets it and asks the person to start again.
    case startOver(String)
    case fail

    static func classify(message: String, status: Int?) -> CloudDeviceGrantPoll {
        switch message {
        case "authorization_pending": return .keepPolling
        case "slow_down": return .slowDown
        case "invalid_grant":
            return .startOver("This sign-in code was already used or is no longer valid. Start sign-in again.")
        case "expired_token": return .startOver("Sign-in expired. Start again.")
        case "access_denied": return .startOver("Sign-in was declined. Start again to try once more.")
        default:
            if let status, [429, 502, 503].contains(status) { return .keepPolling }
            return .fail
        }
    }
}

/// Background time for one request whose response must not be lost. Cloud
/// consumes the device code when it answers with tokens, so a token response
/// dropped because iOS suspended the app cannot be fetched again. Approval
/// happens on an in-app page, but the person may still switch apps meanwhile
/// (to read a sign-in email, say). Ends at most once.
@MainActor final class BackgroundRequest {
    private var identifier: UIBackgroundTaskIdentifier = .invalid

    init(name: String) {
        identifier = UIApplication.shared.beginBackgroundTask(withName: name) { [weak self] in
            MainActor.assumeIsolated { self?.end() }
        }
    }

    func end() {
        guard identifier != .invalid else { return }
        UIApplication.shared.endBackgroundTask(identifier)
        identifier = .invalid
    }
}

/// RFC 7636 proof belongs to one device grant, including across app suspension.
struct CloudNativeDeviceGrant {
    let verifier: String

    static func create() throws -> Self {
        var bytes = [UInt8](repeating: 0, count: 32)
        guard SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes) == errSecSuccess else {
            throw RelayAPIError(message: "Could not create a private sign-in proof. Try again.")
        }
        return Self(verifier: base64url(Data(bytes)))
    }
    private static func base64url(_ data: Data) -> String {
        data.base64EncodedString().replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
    }
    var startBody: [String: Any] {
        ["client_name": "Agent Relay for iOS (Owner Inbox)", "client_kind": "ios_native",
         "code_challenge_method": "S256", "code_challenge": Self.base64url(Data(SHA256.hash(data: Data(verifier.utf8))))]
    }
    func tokenBody(deviceCode: String) -> [String: Any] {
        ["grant_type": "urn:ietf:params:oauth:grant-type:device_code", "device_code": deviceCode,
         "code_verifier": verifier]
    }
    /// An older staging backend can issue messaging access without native
    /// Inbox proof. Never turn an absent marker into owner decision authority.
    static func messagingWorkspace(from tokens: [String: Any], allowLegacy: Bool) throws -> String? {
        if allowLegacy && (tokens["client_kind"] == nil || tokens["client_kind"] as? String == "") { return nil }
        return try workspace(from: tokens)
    }
    static func workspace(from tokens: [String: Any]) throws -> String {
        guard tokens["client_kind"] as? String == "ios_native",
              let id = tokens["workspace_id"] as? String, let uuid = UUID(uuidString: id) else {
            throw RelayAPIError(message: "Sign in again and approve Owner Inbox access for your workspace.")
        }
        return uuid.uuidString.lowercased()
    }
}
