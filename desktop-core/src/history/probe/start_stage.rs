//! The step of starting a collector that failed, for the probe's one stderr
//! line. A start that fails before the collector writes its log used to end
//! in the generic "Probe could not finish" sentence, which named neither the
//! step nor the kind of failure. The line now names both from fixed labels
//! only: the step's name, the I/O error kind and the OS error number, never a
//! path, a message, a credential or session content.
use anyhow::Result;
use std::fmt;

/// A named step of `start`, carried as the error's context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct StartStage(pub(super) &'static str);

impl fmt::Display for StartStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "collector start failed at {}", self.0)
    }
}

/// `result`, its error naming `stage` unless an inner step already named one.
pub(super) fn at_stage<T>(stage: &'static str, result: Result<T>) -> Result<T> {
    result.map_err(|error| {
        if error.downcast_ref::<StartStage>().is_some() {
            error
        } else {
            error.context(StartStage(stage))
        }
    })
}

/// The kind of failure from fixed labels: an I/O error's kind and OS error
/// number, a JSON or SQLite failure by name, else `error`.
fn cause(error: &anyhow::Error) -> String {
    for cause in error.chain() {
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            return match io.raw_os_error() {
                Some(code) => format!("{:?}, os error {code}", io.kind()),
                None => format!("{:?}", io.kind()),
            };
        }
        if cause.downcast_ref::<serde_json::Error>().is_some() {
            return "invalid JSON".to_owned();
        }
        if let Some(sql) = cause.downcast_ref::<rusqlite::Error>() {
            return match sql.sqlite_error_code() {
                Some(code) => format!("SQLite {code:?}"),
                None => "SQLite".to_owned(),
            };
        }
    }
    "error".to_owned()
}

/// The stderr sentence for a failed start that has no safe sentence of its
/// own; None when no start step is named.
pub(super) fn message(error: &anyhow::Error) -> Option<String> {
    let StartStage(stage) = *error.downcast_ref::<StartStage>()?;
    Some(format!(
        "Probe could not start: {stage} failed ({}). Run setup again; if it keeps failing, share this line with support. Credentials and session content were not logged.",
        cause(error)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;

    fn failed(error: anyhow::Error) -> Result<()> {
        Err(error)
    }

    #[test]
    fn a_failed_step_is_named_with_its_io_kind_and_os_error_number() {
        // 32 is Windows' ERROR_SHARING_VIOLATION; the number is only shown,
        // so the line reads the same on every platform.
        let error = at_stage(
            "collector_lock",
            failed(std::io::Error::from_raw_os_error(32).into()),
        )
        .unwrap_err();
        let line = message(&error).unwrap();
        assert!(
            line.starts_with("Probe could not start: collector_lock failed ("),
            "{line}"
        );
        assert!(line.contains("os error 32)"), "{line}");
        assert!(line.ends_with("Credentials and session content were not logged."));
    }

    #[test]
    fn the_line_never_carries_the_error_message_or_a_path() {
        let secret = r"C:\Users\someone\.agentworkforce\probe\token=abc";
        let error = at_stage(
            "install_config",
            failed(
                anyhow::Error::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    secret,
                ))
                .context(format!("reading {secret}")),
            ),
        )
        .unwrap_err();
        let line = message(&error).unwrap();
        assert!(
            !line.contains("someone") && !line.contains("token"),
            "{line}"
        );
        assert!(
            line.contains("install_config failed (PermissionDenied)"),
            "{line}"
        );
    }

    #[test]
    fn json_and_other_failures_have_fixed_labels() {
        let json = serde_json::from_slice::<serde_json::Value>(b"{").unwrap_err();
        let error = at_stage("install_config", failed(json.into())).unwrap_err();
        assert!(message(&error).unwrap().contains("(invalid JSON)"));
        let other = at_stage("collector_startup", failed(anyhow!("raw detail"))).unwrap_err();
        let line = message(&other).unwrap();
        assert!(line.contains("collector_startup failed (error)") && !line.contains("raw detail"));
    }

    #[test]
    fn the_innermost_step_is_kept() {
        let inner = at_stage("collector_launch", failed(anyhow!("x")));
        let outer = at_stage("start", inner).unwrap_err();
        assert_eq!(
            outer.downcast_ref::<StartStage>(),
            Some(&StartStage("collector_launch"))
        );
    }

    #[test]
    fn a_safe_sentence_underneath_is_still_found() {
        // `main` prints a `UserError` before this line, so a step must not hide it.
        let error = at_stage(
            "control_lock",
            failed(super::super::user_error(
                "Another setup or upload change is in progress. Please try again.",
            )),
        )
        .unwrap_err();
        assert!(error.downcast_ref::<super::super::UserError>().is_some());
    }

    #[test]
    fn an_error_from_no_named_step_has_no_line() {
        assert!(message(&anyhow!("elsewhere")).is_none());
    }
}
