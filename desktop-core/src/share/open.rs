use super::*;
use std::io::{self, Read};

pub(super) fn open(
    socket: Option<&std::path::Path>,
    binding: &ShareBinding,
    link: &str,
) -> Result<Value, Failure> {
    let link = if link == "-" {
        let mut value = String::new();
        io::stdin()
            .take(4096)
            .read_to_string(&mut value)
            .map_err(|_| Failure::new("invalid_link", "Could not read link from stdin.", 2))?;
        value.trim().to_owned()
    } else {
        link.to_owned()
    };
    let capabilities = request(socket, &binding, "capabilities", json!({}))?;
    let origins: Vec<String> = capabilities["capabilities"]["session_share_link_origins"]
        .as_array()
        .ok_or_else(|| fail("unavailable"))?
        .iter()
        .filter_map(|value| value.as_str().map(str::to_owned))
        .collect();
    let token = link_token(&link, &origins, &binding.0)?;
    let claimed = request(socket, &binding, "claim", json!({"token":token}))?;
    let id = claimed["received"]["id"]
        .as_str()
        .ok_or_else(|| fail("unavailable"))?;
    let mut result = transcript(socket, &binding, id)?;
    result["received"] = claimed["received"].clone();
    Ok(result)
}
