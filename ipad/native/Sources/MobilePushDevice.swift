import Foundation

/// APNs registrations and deletions address the same app/environment tuple.
struct MobilePushDeviceRequest {
    let method: String
    let body: [String: Any]
    init(token: String, environment: String, registering: Bool, topic: String = Bundle.main.bundleIdentifier ?? "") {
        method = registering ? "PUT" : "DELETE"
        body = ["device_token": token, "environment": environment, "apns_topic": topic]
    }
}
