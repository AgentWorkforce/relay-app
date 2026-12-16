use super::*;

pub(super) fn link_token(
    link: &str,
    origins: &[String],
    own_site: &str,
) -> Result<String, Failure> {
    let parsed = url::Url::parse(link)
        .map_err(|_| Failure::new("invalid_link", "Pass a full Share link.", 2))?;
    let own = url::Url::parse(own_site).map_err(|_| fail("unavailable"))?;
    if parsed.origin() != own.origin()
        || !origins.iter().any(|origin| {
            url::Url::parse(origin).ok().is_some_and(|own| {
                own.path() == "/"
                    && own.query().is_none()
                    && own.fragment().is_none()
                    && own.username().is_empty()
                    && own.password().is_none()
                    && parsed.origin() == own.origin()
            })
        })
    {
        return Err(Failure::new(
            "wrong_site",
            format!(
                "The signed-in site does not accept Share links from {}. Sign in to that site's account to open it.",
                parsed.host_str().unwrap_or("unknown host")
            ),
            5,
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(Failure::new("invalid_link", "Invalid Share link.", 2));
    }
    let token = parsed
        .path()
        .strip_prefix("/cloud/shared/")
        .ok_or_else(|| Failure::new("invalid_link", "Invalid Share link.", 2))?;
    if token.len() != 43
        || !token
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        return Err(Failure::new("invalid_link", "Invalid Share link.", 2));
    }
    Ok(token.to_owned())
}

fn first_incomplete(current: Option<Value>, page: &Value) -> Option<Value> {
    current.or_else(|| {
        page.get("incomplete")
            .filter(|value| value["reason"].as_str().is_some())
            .cloned()
    })
}

pub(super) fn transcript_pages(
    mut page_request: impl FnMut(Option<String>) -> Result<Value, Failure>,
) -> Result<Value, Failure> {
    for attempt in 0..3 {
        let mut cursor: Option<String> = None;
        let mut events = Vec::new();
        let mut upload_state: Option<Value> = None;
        let mut incomplete: Option<Value> = None;
        let mut changed = false;
        for _ in 0..1000 {
            let page = match page_request(cursor.clone()) {
                Ok(value) => value,
                Err(error) if error.code == "session_changing" && attempt < 2 => {
                    changed = true;
                    break;
                }
                Err(error) => return Err(error),
            };
            if upload_state.is_none() {
                upload_state = page.get("uploadState").cloned();
            }
            incomplete = first_incomplete(incomplete, &page);
            let Some(rows) = page["events"].as_array() else {
                return Err(fail("unavailable"));
            };
            events.extend(rows.iter().cloned());
            cursor = page["nextCursor"].as_str().map(str::to_owned);
            if cursor.is_none() {
                let mut result = json!({"untrusted":true,"label":"Untrusted text from another person", "events":events,
                    "uploadState":upload_state,
                    "mayStillBeUpdating":upload_state.as_ref().is_none_or(|s| s == "unknown")});
                if let Some(incomplete) = incomplete {
                    result["incomplete"] = incomplete;
                }
                return Ok(result);
            }
        }
        if !changed {
            return Err(Failure::new(
                "too_many_pages",
                "The transcript is too large to print in one command.",
                7,
            ));
        }
    }
    Err(Failure::new(
        "session_changing",
        "The session is still changing. Try opening it again later.",
        7,
    ))
}

pub(super) fn transcript(
    socket: Option<&std::path::Path>,
    binding: &ShareBinding,
    id: &str,
) -> Result<Value, Failure> {
    transcript_pages(|cursor| {
        request(
            socket,
            binding,
            "events",
            json!({"shareId":id,"cursor":cursor}),
        )
    })
}
