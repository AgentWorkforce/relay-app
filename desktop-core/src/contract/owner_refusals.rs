//! Owner-refusal notices are held by Desktop until a connected app reports
//! that it submitted each notice to the operating system.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct OwnerRefusals {
    pub notices: Vec<OwnerRefusalNotice>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct OwnerRefusalNotice {
    /// Opaque receipt scoped to the current account and this registration.
    pub id: String,
    pub title: String,
    pub body: String,
    pub link: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct OwnerRefusalAcknowledgeParams {
    pub id: String,
}
