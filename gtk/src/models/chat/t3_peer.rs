use agent_relay_node::relay::contract::directory::Recipient;
use agent_relay_node::relay::people::{RosterAgent, RosterWhere};

/// A Relay address can be reassigned, so keep the displayed T3 thread and
/// owner with the selection and require the same identity before a send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct T3ChatPeer {
    pub address: String,
    session_id: String,
    owner_hash: String,
}

impl T3ChatPeer {
    pub(super) fn from_roster(agent: &RosterAgent) -> Option<Self> {
        if agent.kind != "agent"
            || agent.where_runs != RosterWhere::OtherDesktop
            || agent.provider.as_deref() != Some("t3")
        {
            return None;
        }
        let address = agent.address.as_ref().filter(|address| {
            address.trim() == address.as_str()
                && address
                    .rsplit_once('@')
                    .is_some_and(|(name, host)| !name.is_empty() && !host.is_empty())
        })?;
        let session_id = agent.session_id.as_ref().filter(|id| {
            id.split_once('/').is_some_and(|(environment, thread)| {
                [environment, thread].into_iter().all(|part| {
                    (1..=128).contains(&part.len())
                        && part.bytes().all(|byte| {
                            byte.is_ascii_alphanumeric()
                                || matches!(byte, b'-' | b'_' | b'.' | b':')
                        })
                })
            })
        })?;
        let owner_hash = agent.owner_hash.as_ref().filter(|hash| !hash.is_empty())?;
        Some(Self {
            address: address.clone(),
            session_id: session_id.clone(),
            owner_hash: owner_hash.clone(),
        })
    }

    pub fn key(&self) -> String {
        format!(
            "t3-peer:{}:{}:{}:{}:{}",
            self.address.len(),
            self.address,
            self.owner_hash.len(),
            self.owner_hash,
            self.session_id
        )
    }

    pub fn is_available_in(&self, recipient: &Recipient) -> bool {
        recipient.known
            && recipient.agent.as_ref().is_some_and(|agent| {
                agent.liveness.is_running() && Self::from_roster(agent).as_ref() == Some(self)
            })
    }
}
