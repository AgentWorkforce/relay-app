//! Private, bounded persistence and structural validation for the completion journal.
use super::{
    reason_code, safe_id, safe_result, CallIds, Error, Inner, Journal, Notice, Record, Stage,
    State, MAX_NOTICE_ATTEMPTS, MAX_RECORDS,
};
use agent_relay_node::platform::fs as private_fs;
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs::OpenOptions, io::Read, path::Path, sync::Mutex};

const MAX_BYTES: usize = 1 << 20;

impl Journal {
    pub fn open(app_data_path: &Path) -> Result<Self, Error> {
        let root = app_data_path.join("native-chat-completions-v1");
        private_fs::create_private_dir_all(&root).map_err(|_| Error::Unavailable)?;
        check_private(&root, true)?;
        let lock_path = root.join("journal.lock");
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        let lock = private_fs::no_follow(private_fs::private(&mut options))
            .open(&lock_path)
            .map_err(|_| Error::Unavailable)?;
        check_private(&lock_path, false)?;
        fs2::FileExt::try_lock_exclusive(&lock).map_err(|_| Error::Unavailable)?;
        let path = root.join("journal.json");
        let mut state = match std::fs::symlink_metadata(&path) {
            Ok(_) => {
                check_private(&path, false)?;
                let mut options = OpenOptions::new();
                options.read(true);
                let file = private_fs::no_follow(&mut options)
                    .open(&path)
                    .map_err(|_| Error::Unavailable)?;
                let mut bytes = Vec::new();
                file.take((MAX_BYTES + 1) as u64)
                    .read_to_end(&mut bytes)
                    .map_err(|_| Error::Unavailable)?;
                if bytes.len() > MAX_BYTES {
                    return Err(Error::Invalid);
                }
                let state: State = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
                validate(&state)?;
                state
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => State {
                v: 1,
                records: BTreeMap::new(),
            },
            Err(_) => return Err(Error::Unavailable),
        };
        // There is no safe send/re-injection replay after a process died between
        // its durable barrier and observing the effect's outcome.
        for record in state.records.values_mut() {
            match record.stage {
                Stage::Pending => {
                    record.stage = Stage::NoDispatch {
                        reason: "verification_interrupted".into(),
                    };
                }
                Stage::Dispatching => {
                    record.stage = Stage::Result;
                    record.result = Some(json!({"state":"unconfirmed"}));
                    record.notice = Notice::Ready;
                }
                _ => {}
            }
            // A recovered journal provides status, never authority to replay a
            // completion. Legacy Retry may hide an accepted provider turn.
            if matches!(
                record.notice,
                Notice::Ready | Notice::Retry { .. } | Notice::Attempting
            ) {
                record.notice = Notice::InDoubt;
            }
        }
        save(&path, &state)?;
        let mut incarnation = [0; 32];
        getrandom::getrandom(&mut incarnation).map_err(|_| Error::Unavailable)?;
        Ok(Self {
            path,
            _lock: lock,
            incarnation,
            inner: Mutex::new(Inner {
                state,
                failed: false,
            }),
        })
    }
}

pub(super) fn save(path: &Path, state: &State) -> Result<(), Error> {
    let bytes = serde_json::to_vec(state).map_err(|_| Error::Invalid)?;
    if bytes.len() > MAX_BYTES {
        return Err(Error::Capacity);
    }
    private_fs::write_atomic(path, &bytes).map_err(|_| Error::Unavailable)
}

fn check_private(path: &Path, directory: bool) -> Result<(), Error> {
    let metadata = std::fs::symlink_metadata(path).map_err(|_| Error::Unavailable)?;
    if metadata.file_type().is_symlink()
        || (directory && !metadata.is_dir())
        || (!directory && !metadata.is_file())
        || !private_fs::private_to_owner(&metadata, 0o077)
        || !private_fs::owned_by_current_user(&metadata)
    {
        return Err(Error::Unavailable);
    }
    Ok(())
}

fn validate(state: &State) -> Result<(), Error> {
    if state.v != 1 || state.records.len() > MAX_RECORDS {
        return Err(Error::Invalid);
    }
    for (key, record) in &state.records {
        validate_record(key, record)?;
    }
    Ok(())
}

fn validate_record(key: &str, record: &Record) -> Result<(), Error> {
    if !digest_id(key) || !digest_id(&record.scope) || record.attempts > MAX_NOTICE_ATTEMPTS {
        return Err(Error::Invalid);
    }
    if let Stage::NoDispatch { reason } = &record.stage {
        if !reason_code(reason) {
            return Err(Error::Invalid);
        }
    }
    validate_stage(record)?;
    validate_call_ids(record.witness.as_ref())?;
    validate_result(record.result.as_ref())
}

fn digest_id(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn validate_stage(record: &Record) -> Result<(), Error> {
    let valid = match record.stage {
        Stage::Pending | Stage::NoDispatch { .. } => unwitnessed(record),
        Stage::Dispatching => dispatching(record),
        Stage::Result => completed(record),
    };
    if valid {
        Ok(())
    } else {
        Err(Error::Invalid)
    }
}

fn unwitnessed(record: &Record) -> bool {
    record.witness.is_none()
        && record.result.is_none()
        && record.notice == Notice::None
        && record.attempts == 0
}

fn dispatching(record: &Record) -> bool {
    record.witness.is_some()
        && record.result.is_none()
        && record.notice == Notice::None
        && record.attempts == 0
}

fn completed(record: &Record) -> bool {
    record.witness.is_some()
        && record.result.is_some()
        && record.notice != Notice::None
        && valid_notice_attempts(record)
}

fn valid_notice_attempts(record: &Record) -> bool {
    match record.notice {
        Notice::Attempting | Notice::Retry { .. } | Notice::Delivered | Notice::Refused => {
            record.attempts > 0
        }
        _ => true,
    }
}

fn validate_call_ids(ids: Option<&CallIds>) -> Result<(), Error> {
    if let Some(ids) = ids {
        if [&ids.tool_use_id, &ids.request_id, &ids.call_id]
            .iter()
            .any(|id| !safe_id(id))
        {
            return Err(Error::Invalid);
        }
    }
    Ok(())
}

fn validate_result(result: Option<&Value>) -> Result<(), Error> {
    if let Some(result) = result {
        if safe_result(result) != *result {
            return Err(Error::Invalid);
        }
    }
    Ok(())
}
