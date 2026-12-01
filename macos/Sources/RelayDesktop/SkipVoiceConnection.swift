import Foundation
import WebRTC

/// The audio side of a call with Skip, behind a protocol so the call's logic
/// is tested without a microphone.
@MainActor
protocol SkipVoiceTransport: AnyObject {
    var onEvent: (([String: Any]) -> Void)? { get set }
    var onDisconnect: (() -> Void)? { get set }
    /// The WebRTC offer: the microphone track and the `oai-events` channel.
    func makeOffer() async throws -> String
    func accept(answer: String) async throws
    /// True when the data channel took `event`.
    func send(_ event: [String: Any]) -> Bool
    /// Closes the connection; nothing is sent or heard after it.
    func tearDown()
}

/// A GPT-Live call over WebRTC, as the Skip app makes it: the microphone and
/// speaker stay on media tracks, and GPT-Live's events travel as JSON on the
/// `oai-events` data channel.
@MainActor
final class SkipVoiceConnection: NSObject, SkipVoiceTransport {
    private struct SendableDescription: @unchecked Sendable {
        let value: RTCSessionDescription
    }

    enum Failure: LocalizedError {
        case setup(String)
        var errorDescription: String? {
            switch self { case .setup(let message): return message }
        }
    }

    var onEvent: (([String: Any]) -> Void)?
    var onDisconnect: (() -> Void)?

    private static let factory: RTCPeerConnectionFactory = {
        RTCInitializeSSL()
        return RTCPeerConnectionFactory()
    }()
    private var peer: RTCPeerConnection?
    private var channel: RTCDataChannel?
    private var microphone: RTCAudioTrack?
    private var gathering: CheckedContinuation<Void, Never>?
    private var closing = false

    func makeOffer() async throws -> String {
        let configuration = RTCConfiguration()
        configuration.sdpSemantics = .unifiedPlan
        let constraints = RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil)
        guard let peer = Self.factory.peerConnection(with: configuration, constraints: constraints, delegate: self)
        else { throw Failure.setup("The call could not be set up.") }
        self.peer = peer
        let track = Self.factory.audioTrack(with: Self.factory.audioSource(with: constraints), trackId: "microphone")
        microphone = track
        peer.add(track, streamIds: ["call"])
        channel = peer.dataChannel(forLabel: "oai-events", configuration: RTCDataChannelConfiguration())
        channel?.delegate = self
        let wrapped: SendableDescription = try await withCheckedThrowingContinuation { continuation in
            peer.offer(for: constraints) { description, error in
                if let description {
                    continuation.resume(returning: SendableDescription(value: description))
                } else {
                    continuation.resume(throwing: error ?? Failure.setup("The call could not be set up."))
                }
            }
        }
        let offer = wrapped.value
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            peer.setLocalDescription(offer) { error in
                if let error { continuation.resume(throwing: error) } else { continuation.resume() }
            }
        }
        // Up to two seconds for the network candidates to gather.
        if peer.iceGatheringState != .complete {
            await withCheckedContinuation { continuation in
                gathering = continuation
                DispatchQueue.main.asyncAfter(deadline: .now() + 2) { self.finishGathering() }
            }
        }
        return peer.localDescription?.sdp ?? offer.sdp
    }

    func accept(answer: String) async throws {
        guard let peer else { throw Failure.setup("The call ended.") }
        let description = RTCSessionDescription(type: .answer, sdp: answer)
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            peer.setRemoteDescription(description) { error in
                if let error { continuation.resume(throwing: error) } else { continuation.resume() }
            }
        }
    }

    func send(_ event: [String: Any]) -> Bool {
        guard let channel, channel.readyState == .open,
              let data = try? JSONSerialization.data(withJSONObject: event) else { return false }
        return channel.sendData(RTCDataBuffer(data: data, isBinary: false))
    }

    func tearDown() {
        closing = true
        finishGathering()
        channel?.delegate = nil
        channel?.close()
        channel = nil
        microphone = nil
        peer?.close()
        peer = nil
    }

    private func finishGathering() {
        let continuation = gathering
        gathering = nil
        continuation?.resume()
    }
}

extension SkipVoiceConnection: RTCPeerConnectionDelegate {
    nonisolated func peerConnection(_ peerConnection: RTCPeerConnection, didChange stateChanged: RTCSignalingState) {}
    nonisolated func peerConnection(_ peerConnection: RTCPeerConnection, didAdd stream: RTCMediaStream) {}
    nonisolated func peerConnection(_ peerConnection: RTCPeerConnection, didRemove stream: RTCMediaStream) {}
    nonisolated func peerConnectionShouldNegotiate(_ peerConnection: RTCPeerConnection) {}
    nonisolated func peerConnection(_ peerConnection: RTCPeerConnection, didGenerate candidate: RTCIceCandidate) {}
    nonisolated func peerConnection(_ peerConnection: RTCPeerConnection, didRemove candidates: [RTCIceCandidate]) {}
    nonisolated func peerConnection(_ peerConnection: RTCPeerConnection, didOpen dataChannel: RTCDataChannel) {}
    nonisolated func peerConnection(_ peerConnection: RTCPeerConnection, didChange newState: RTCIceConnectionState) {
        // `.disconnected` can recover on its own; only these end the call.
        if newState == .failed || newState == .closed {
            Task { @MainActor in if !closing { onDisconnect?() } }
        }
    }
    nonisolated func peerConnection(_ peerConnection: RTCPeerConnection, didChange newState: RTCIceGatheringState) {
        if newState == .complete { Task { @MainActor in finishGathering() } }
    }
}

extension SkipVoiceConnection: RTCDataChannelDelegate {
    nonisolated func dataChannelDidChangeState(_ dataChannel: RTCDataChannel) {
        if dataChannel.readyState == .closed {
            Task { @MainActor in if !closing { onDisconnect?() } }
        }
    }
    nonisolated func dataChannel(_ dataChannel: RTCDataChannel, didReceiveMessageWith buffer: RTCDataBuffer) {
        guard !buffer.isBinary,
              let event = (try? JSONSerialization.jsonObject(with: buffer.data)) as? [String: Any] else { return }
        Task { @MainActor in onEvent?(event) }
    }
}
