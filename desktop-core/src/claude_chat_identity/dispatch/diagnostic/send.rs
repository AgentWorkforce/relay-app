//! Static post-dispatch diagnostics; never format caller/provider error values.
use agent_relay_node::relay::outbound::OutboundError;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy)]
enum Reason {
    NativeProof,
    NativeAuthority,
    NativeRequest,
    NotRegistered,
    InvalidRecipient,
    InvalidAddress,
    InvalidText,
    InvalidReply,
    ReplyMismatch,
    ReplyUnknown,
    ReplyUnverified,
    ReplyNotDirect,
    RateLimited,
    SaveFailed,
    Other,
}

impl Reason {
    fn of(code: &str) -> Self {
        match code {
            "claude_chat_native_unavailable" => Self::NativeProof,
            "native_send_authority_changed" => Self::NativeAuthority,
            "native_send_request_unsupported" => Self::NativeRequest,
            "not_a_relay_session" => Self::NotRegistered,
            "invalid_recipient" => Self::InvalidRecipient,
            "invalid_address" => Self::InvalidAddress,
            "invalid_text" => Self::InvalidText,
            "invalid_reply_target" => Self::InvalidReply,
            "reply_target_mismatch" => Self::ReplyMismatch,
            "reply_target_unknown" => Self::ReplyUnknown,
            "reply_target_unverified" => Self::ReplyUnverified,
            "reply_target_not_direct" => Self::ReplyNotDirect,
            "rate_limited" => Self::RateLimited,
            "save_failed" => Self::SaveFailed,
            _ => Self::Other,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::NativeProof => "native_proof_unavailable",
            Self::NativeAuthority => "native_authority_changed",
            Self::NativeRequest => "native_request_unsupported",
            Self::NotRegistered => "not_registered",
            Self::InvalidRecipient => "invalid_recipient",
            Self::InvalidAddress => "invalid_address",
            Self::InvalidText => "invalid_text",
            Self::InvalidReply => "invalid_reply_target",
            Self::ReplyMismatch => "reply_target_mismatch",
            Self::ReplyUnknown => "reply_target_unknown",
            Self::ReplyUnverified => "reply_target_unverified",
            Self::ReplyNotDirect => "reply_target_not_direct",
            Self::RateLimited => "rate_limited",
            Self::SaveFailed => "save_failed",
            Self::Other => "other",
        }
    }
}

fn line(error: &OutboundError, digest: &[u8; 32]) -> String {
    // OutboundError no longer carries the original RpcError/ErrorKind. These
    // are coarse status classes, never a reconstruction of a lost typed kind.
    let kind = match error.status {
        400 => "invalid_params",
        401 => "unauthorized",
        403 => "refused",
        404 => "not_found",
        409 => "conflict",
        429 => "rate_limited",
        500 => "internal",
        503 => "unavailable",
        _ => "other",
    };
    let correlation_hash =
        super::super::super::completion::correlation_id(&Sha256::digest(digest).into());
    format!(
        "[claude-native] dispatch phase=core_err kind={kind} reason={} correlation_hash={correlation_hash}",
        Reason::of(&error.code).name()
    )
}

/// Existing owner-local rotated Core diagnostics and stderr mirror only.
/// The raw code, message, request, result and public correlation capability
/// never enter the line; correlation_hash is SHA256 of the raw 32-byte digest.
pub(in super::super) fn error(error: &OutboundError, digest: &[u8; 32]) {
    agent_relay_node::relay::diagnostics::write(format_args!("{}", line(error, digest)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_error_values_never_enter_the_line() {
        let error = OutboundError::new(409, "synthetic-private-code", "synthetic-private-body");
        let text = line(&error, &[7; 32]);
        assert!(text.starts_with(
            "[claude-native] dispatch phase=core_err kind=conflict reason=other correlation_hash="
        ));
        assert!(!text.contains("synthetic-private"));
        assert!(!text.contains(&"07".repeat(32)));
        assert_eq!(text.rsplit('=').next().unwrap().len(), 64);
    }

    #[test]
    fn native_proof_refusal_has_a_static_reason() {
        let error = OutboundError::new(409, "claude_chat_native_unavailable", "synthetic-secret");
        assert!(line(&error, &[8; 32])
            .contains("phase=core_err kind=conflict reason=native_proof_unavailable "));
    }
}
