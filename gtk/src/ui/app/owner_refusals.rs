//! Replay account-scoped Cloud owner refusals until the OS accepts them.

use super::*;
use agent_relay_desktop_core::contract::method::{
    OwnerRefusalsAcknowledge, OwnerRefusalsPending,
};
use agent_relay_desktop_core::contract::owner_refusals::{
    OwnerRefusalAcknowledgeParams, OwnerRefusalNotice,
};

type Context = (u64, u64, Option<String>, Option<String>, Option<String>);

impl App {
    fn owner_refusal_context(&self) -> Option<Context> {
        self.with_state(|state| {
            let account = state.account();
            state.core_connected.then_some((
                state.generation,
                state.request_identity_revision,
                account.site_url,
                account.workspace_id,
                account.person.and_then(|person| person.id),
            ))
        })
    }

    pub(super) fn poll_owner_refusals(&self) {
        if !self.inner.bridge.offers(OwnerRefusalsPending::NAME) {
            return;
        }
        let Some(context) = self.owner_refusal_context() else {
            return;
        };
        if self.inner.owner_refusal_polling.replace(true) {
            self.inner.owner_refusal_again.set(true);
            return;
        }
        self.call::<OwnerRefusalsPending>(NoParams {}, move |app, result| {
            let app = app.clone();
            glib::spawn_future_local(async move {
                if let Ok(result) = result {
                    app.deliver_owner_refusals(result.notices, &context).await;
                }
                app.finish_owner_refusal_poll();
            });
        });
    }

    async fn deliver_owner_refusals(&self, notices: Vec<OwnerRefusalNotice>, context: &Context) {
        for notice in notices {
            if !self.deliver_owner_refusal(notice, context).await {
                break;
            }
        }
    }

    async fn deliver_owner_refusal(&self, notice: OwnerRefusalNotice, context: &Context) -> bool {
        if self.owner_refusal_context().as_ref() != Some(context) {
            return false;
        }
        let id = notice.id.clone();
        if !self.submit_owner_refusal(notice).await
            || self.owner_refusal_context().as_ref() != Some(context)
        {
            return false;
        }
        let bridge = self.inner.bridge.clone();
        let receipt = id.clone();
        let acknowledged = self
            .inner
            .runtime
            .spawn(async move {
                bridge
                    .call::<OwnerRefusalsAcknowledge>(OwnerRefusalAcknowledgeParams {
                        id: receipt,
                    })
                    .await
            })
            .await
            .is_ok_and(|result| result.is_ok());
        if acknowledged {
            self.inner.owner_refusal_submitted.borrow_mut().remove(&id);
        }
        true
    }

    async fn submit_owner_refusal(&self, notice: OwnerRefusalNotice) -> bool {
        if self.inner.owner_refusal_submitted.borrow().contains(&notice.id) {
            return true;
        }
        let submitted = self
            .inner
            .desktop
            .notify_owner_refusal(
                CoreNotification {
                    title: notice.title,
                    body: notice.body,
                    link: Some(notice.link),
                },
                notice.id.clone(),
            )
            .await;
        if submitted {
            self.inner.owner_refusal_submitted.borrow_mut().insert(notice.id);
        }
        submitted
    }

    fn finish_owner_refusal_poll(&self) {
        self.inner.owner_refusal_polling.set(false);
        if self.inner.owner_refusal_again.replace(false) {
            self.poll_owner_refusals();
        }
    }
}
