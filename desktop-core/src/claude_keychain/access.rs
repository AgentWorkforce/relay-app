//! Whether the Claude Code item's access list lets the `security` tool read
//! it without a prompt, and whether its keychain is unlocked: the checks the
//! fallback read runs before it starts the tool (see the parent module).

use super::{decode_hex, SECURITY_TOOL};

/// One entry of the item's access list, as the Security API reports it
/// ([`item_acls`]).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct AclSummary {
    /// `SecACLCopyAuthorizations`: `ACLAuthorizationDecrypt` and the like.
    pub(super) authorizations: Vec<String>,
    /// The trusted applications' paths; `None` when the entry trusts every
    /// application.
    pub(super) applications: Option<Vec<String>>,
    /// The entry's description; the partition entry's is the partition
    /// list as a plist.
    pub(super) description: Option<String>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl AclSummary {
    fn authorizes(&self, any_of: &[&str]) -> bool {
        self.authorizations
            .iter()
            .any(|authorization| any_of.contains(&authorization.as_str()))
    }

    /// Whether this entry lets [`SECURITY_TOOL`] decrypt the item without a
    /// prompt: it authorizes decrypt and trusts the tool, or every
    /// application. The entry's prompt selector is not consulted: the
    /// password prompt it may ask for is shown only to applications the
    /// entry does not trust, and a trusted one is let in without any.
    pub(super) fn lets_the_tool_decrypt(&self) -> bool {
        self.authorizes(&["ACLAuthorizationDecrypt", "ACLAuthorizationAny"])
            && self
                .applications
                .as_ref()
                .map_or(true, |apps| apps.iter().any(|app| app == SECURITY_TOOL))
    }

    /// Whether this is the partition entry and its list holds `apple-tool:`.
    /// A description that is all hex is decoded first; any other is read as
    /// it is.
    pub(super) fn partitions_include_apple_tool(&self) -> bool {
        let Some(description) = &self.description else {
            return false;
        };
        if !self.authorizes(&["ACLAuthorizationPartitionID"]) {
            return false;
        }
        let text = description.trim();
        match decode_hex(text.as_bytes()) {
            Some(bytes) => String::from_utf8_lossy(&bytes).contains("apple-tool:"),
            None => text.contains("apple-tool:"),
        }
    }
}

/// `kSecUnlockStateStatus`: the keychain's status flags say it is unlocked.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) const UNLOCK_STATE_STATUS: u32 = 0x1;

/// Whether `SecKeychainGetStatus` flags say the keychain is unlocked. A
/// readable but locked keychain (0x2) is not.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn keychain_unlocked(status_flags: u32) -> bool {
    status_flags & UNLOCK_STATE_STATUS != 0
}

/// Whether the item's access list lets the `security` tool read it without
/// a prompt: some entry lets the tool decrypt
/// ([`AclSummary::lets_the_tool_decrypt`]) and the partition entry lists
/// `apple-tool:`. Anything less, an empty list included, is no.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn fallback_permitted(acls: &[AclSummary]) -> bool {
    acls.iter().any(AclSummary::lets_the_tool_decrypt)
        && acls.iter().any(AclSummary::partitions_include_apple_tool)
}
