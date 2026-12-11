//! Separate ID spaces for frontend requests and owned-child requests. A native
//! Stop/permission cancellation must target the forwarded request, never an
//! unrelated call that happened to use the same numeric ID.
use serde_json::Value;
use std::collections::BTreeMap;

const MAX_PENDING: usize = 128;
const MAX_ID: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Frontend,
    Child,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    Shape,
    Duplicate,
    Full,
    Unmatched,
}
impl std::fmt::Display for Invalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Invalid Devin requests state: {self:?}")
    }
}
impl std::error::Error for Invalid {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub original: Value,
    pub method: String,
    pub session: Option<String>,
}

pub struct Requests {
    side: Side,
    serial: u64,
    pending: BTreeMap<String, Request>,
}
impl Requests {
    pub fn valid_id(id: &Value) -> bool {
        Self::key(id).is_ok()
    }
    pub fn new(side: Side) -> Self {
        Self {
            side,
            serial: 0,
            pending: BTreeMap::new(),
        }
    }
    fn key(id: &Value) -> Result<String, Invalid> {
        match id {
            Value::String(s) if s.len() <= MAX_ID => Ok(id.to_string()),
            Value::Number(n) if n.is_i64() || n.is_u64() => Ok(id.to_string()),
            _ => Err(Invalid::Shape),
        }
    }
    pub fn start(
        &mut self,
        original: Value,
        method: &str,
        session: Option<&str>,
    ) -> Result<String, Invalid> {
        Self::key(&original)?;
        if method.is_empty()
            || method.len() > 128
            || session.is_some_and(|s| s.is_empty() || s.len() > 128)
        {
            return Err(Invalid::Shape);
        }
        if self.pending.values().any(|p| p.original == original) {
            return Err(Invalid::Duplicate);
        }
        if self.pending.len() >= MAX_PENDING {
            return Err(Invalid::Full);
        }
        self.serial = self.serial.checked_add(1).ok_or(Invalid::Full)?;
        let wire = format!(
            "relay:{}:{}",
            match self.side {
                Side::Frontend => "frontend",
                Side::Child => "child",
            },
            self.serial
        );
        self.pending.insert(
            wire.clone(),
            Request {
                original,
                method: method.into(),
                session: session.map(Into::into),
            },
        );
        Ok(wire)
    }
    /// Translate `$/cancel_request` without consuming the pending response.
    pub fn cancellation(&self, original: &Value) -> Result<String, Invalid> {
        Self::key(original)?;
        self.pending
            .iter()
            .find(|(_, r)| r.original == *original)
            .map(|(wire, _)| wire.clone())
            .ok_or(Invalid::Unmatched)
    }
    pub fn response(&mut self, wire: &Value) -> Result<Request, Invalid> {
        let wire = wire.as_str().ok_or(Invalid::Unmatched)?;
        self.pending.remove(wire).ok_or(Invalid::Unmatched)
    }
    /// Retire only this session's permission/RPC work. The caller emits the
    /// matching cancellation or error for every returned request.
    pub fn retire_session(&mut self, session: &str) -> Vec<(String, Request)> {
        let keys: Vec<_> = self
            .pending
            .iter()
            .filter(|(_, p)| p.session.as_deref() == Some(session))
            .map(|(k, _)| k.clone())
            .collect();
        keys.into_iter()
            .filter_map(|k| self.pending.remove(&k).map(|r| (k, r)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn identical_native_and_child_ids_never_share_a_wire_identity() {
        let mut frontend = Requests::new(Side::Frontend);
        let mut child = Requests::new(Side::Child);
        let to_child = frontend
            .start(json!(1), "session/prompt", Some("native"))
            .unwrap();
        let to_frontend = child
            .start(json!(1), "session/request_permission", Some("native"))
            .unwrap();
        assert_ne!(to_child, to_frontend);
        assert_eq!(
            frontend.response(&json!(to_frontend)),
            Err(Invalid::Unmatched)
        );
        assert_eq!(child.response(&json!(to_child)), Err(Invalid::Unmatched));
        assert_eq!(
            child.response(&json!(to_frontend)).unwrap().original,
            json!(1)
        );
        assert_eq!(
            frontend.response(&json!(to_child)).unwrap().original,
            json!(1)
        );
    }
    #[test]
    fn cancellation_translates_the_id_without_accepting_a_response_or_consuming_it() {
        let mut requests = Requests::new(Side::Frontend);
        let wire = requests
            .start(json!("human-id"), "session/prompt", Some("native"))
            .unwrap();
        assert_eq!(requests.cancellation(&json!("human-id")), Ok(wire.clone()));
        assert_eq!(requests.cancellation(&json!(wire)), Err(Invalid::Unmatched));
        assert_eq!(
            requests.response(&json!(wire)).unwrap().method,
            "session/prompt"
        );
        assert_eq!(requests.response(&json!(wire)), Err(Invalid::Unmatched));
        assert_eq!(
            requests.cancellation(&json!("human-id")),
            Err(Invalid::Unmatched)
        );
    }
    #[test]
    fn retiring_permission_requests_does_not_cancel_a_different_chat() {
        let mut requests = Requests::new(Side::Child);
        let old = requests
            .start(json!(1), "session/request_permission", Some("old"))
            .unwrap();
        let current = requests
            .start(json!(2), "session/request_permission", Some("current"))
            .unwrap();
        let retired = requests.retire_session("old");
        assert_eq!(retired.len(), 1);
        assert_eq!(retired[0].0, old);
        assert_eq!(requests.response(&json!(old)), Err(Invalid::Unmatched));
        assert_eq!(
            requests.response(&json!(current)).unwrap().session,
            Some("current".into())
        );
    }
    #[test]
    fn malformed_duplicate_and_over_budget_calls_cannot_replace_live_requests() {
        let mut requests = Requests::new(Side::Frontend);
        assert_eq!(
            requests.start(Value::Null, "initialize", None),
            Err(Invalid::Shape)
        );
        assert_eq!(
            requests.start(json!(1.5), "initialize", None),
            Err(Invalid::Shape)
        );
        let first = requests.start(json!(0), "initialize", None).unwrap();
        assert_eq!(
            requests.start(json!(0), "session/new", None),
            Err(Invalid::Duplicate)
        );
        for id in 1..MAX_PENDING {
            requests.start(json!(id), "session/new", None).unwrap();
        }
        assert_eq!(
            requests.start(json!(MAX_PENDING), "session/new", None),
            Err(Invalid::Full)
        );
        assert_eq!(
            requests.response(&json!(first)).unwrap().method,
            "initialize"
        );
    }
}
