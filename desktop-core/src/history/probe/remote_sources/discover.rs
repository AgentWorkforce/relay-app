//! Same-pass source observations and validated display projection.
use super::*;
use history_provider_sources::discover::ShallowSessionProvider;
impl Pass<'_, '_> {
    /// One connector's listing, as source observations.
    pub(super) fn discover(&self, connector: &str) -> Result<Discovered> {
        let home = self.connector_home(connector)?;
        direct(connector, || {
            let typed = (connector == CLAUDE_WEB_CONNECTOR)
                .then(|| {
                    history_provider_sources::remote::claude_web_provider(
                        home,
                        Some(10_000),
                        &self.claude_app_data(connector),
                    )
                })
                .transpose()?;
            let generic = if typed.is_none() {
                Some(
                    history_provider_sources::remote::provider_with_claude_app_data(
                        home,
                        connector,
                        INSTANCE,
                        Some(10_000),
                        &self.claude_app_data(connector),
                    )?,
                )
            } else {
                None
            };
            let provider: &dyn ShallowSessionProvider = match (&typed, &generic) {
                (Some(typed), _) => typed,
                (_, Some(generic)) => generic.as_ref(),
                _ => anyhow::bail!("missing provider"),
            };
            provider.check_available(home)?;
            // Enumeration takes the public engine context; this ephemeral
            // connection cannot touch the catalog.
            let conn = rusqlite::Connection::open_in_memory()?;
            let env = DiscoveryEnv::with_roots(
                &conn,
                home.to_path_buf(),
                home.join("unused-opencode.db"),
            );
            let mut observations = Vec::new();
            for candidate in provider.enumerate(&env, Some(10_000))? {
                if let Some(mut session) = provider.read_shallow(&env.scan(), None, &candidate)? {
                    session.source_stamp = Some(candidate.stamp.clone());
                    session.locations = vec!["remote".into()];
                    observations.push(SourceObservation {
                        session,
                        raw_locator: Some(candidate.locator),
                    });
                }
            }
            Ok(Discovered {
                observations,
                chats: typed
                    .as_ref()
                    .map(|provider| provider.validated_chats())
                    .transpose()?,
            })
        })
    }
}
