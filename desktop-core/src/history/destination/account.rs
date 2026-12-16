use super::{account_id, cloud, fail, require, DeliveryFailure, Result};

pub(super) fn check_account(auth: &cloud::StoredAuth, expected: &str) -> Result<()> {
    let org = auth
        .org_id
        .as_deref()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| fail(DeliveryFailure::AuthenticationRequired))?;
    require(
        account_id(org, auth.workspace_id.as_deref()) == expected,
        DeliveryFailure::PermissionDenied,
    )
}
