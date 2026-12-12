use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Identity {
    device: u64,
    inode: u64,
}

#[cfg(unix)]
pub(super) fn identity(path: &Path) -> Result<Identity> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::symlink_metadata(path).map_err(|_| Refusal::MetadataFailed)?;
    if !meta.is_file()
        || meta.file_type().is_symlink()
        || meta.nlink() != 1
        || meta.uid() != nix::unistd::geteuid().as_raw()
    {
        return Err(Refusal::UnsafeSource);
    }
    Ok(Identity {
        device: meta.dev(),
        inode: meta.ino(),
    })
}
#[cfg(not(unix))]
pub(super) fn identity(_: &Path) -> Result<Identity> {
    Err(Refusal::UnsupportedPlatform)
}

pub(super) fn existing_file(path: &Path, write: bool) -> Result<File> {
    let expected = identity(path)?;
    let mut options = OpenOptions::new();
    options.read(true).write(write);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC | nix::libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|_| Refusal::UnsafeSource)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = file.metadata().map_err(|_| Refusal::MetadataFailed)?;
        if !meta.is_file()
            || expected
                != (Identity {
                    device: meta.dev(),
                    inode: meta.ino(),
                })
        {
            return Err(Refusal::SourceChanged);
        }
    }
    Ok(file)
}

fn private_directory(path: &Path) -> Result<()> {
    absolute_without_links(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::metadata(path).map_err(|_| Refusal::UnsafePath)?;
        if meta.mode() & 0o077 != 0 || meta.uid() != nix::unistd::geteuid().as_raw() {
            return Err(Refusal::UnsafePath);
        }
    }
    Ok(())
}

pub(super) fn stage_path(args: &Options) -> Result<PathBuf> {
    let name = args.output_dir.file_name().ok_or(Refusal::UnsafePath)?;
    let mut staged = name.to_os_string();
    staged.push(".incomplete");
    Ok(args.output_dir.with_file_name(staged))
}

pub(super) fn validate_output(args: &Options) -> Result<PathBuf> {
    let parent = args.output_dir.parent().ok_or(Refusal::UnsafePath)?;
    private_directory(parent)?;
    if !args.output_dir.is_absolute()
        || args
            .output_dir
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        || args.output_dir.starts_with(&args.reset_root)
        || args.reset_root.starts_with(&args.output_dir)
        || args.output_dir.starts_with(&args.source_dir)
        || args.source_dir.starts_with(&args.output_dir)
    {
        return Err(Refusal::UnsafePath);
    }
    let stage = stage_path(args)?;
    for path in [&stage, &args.output_dir] {
        match fs::symlink_metadata(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Ok(_) => return Err(Refusal::WorkExists),
            Err(_) => return Err(Refusal::MetadataFailed),
        }
    }
    Ok(stage)
}

fn bounded_bytes(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut file = existing_file(path, false)?;
    if file.metadata().map_err(|_| Refusal::MetadataFailed)?.len() > limit {
        return Err(Refusal::MetadataFailed);
    }
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Refusal::MetadataFailed)?;
    if bytes.len() as u64 > limit {
        return Err(Refusal::MetadataFailed);
    }
    Ok(bytes)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Metadata {
    pub config_sha256: String,
    pub runtime_sha256: String,
    pub reset_baseline_sha256: Option<String>,
}

fn optional_digest(path: &Path) -> Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Ok(_) => Ok(Some(digest(&bounded_bytes(path, 1024 * 1024)?))),
        Err(_) => Err(Refusal::MetadataFailed),
    }
}

pub(super) fn metadata(
    args: &Options,
) -> Result<(Metadata, crate::history::delivery_status::Config)> {
    for name in [
        "sharing-change.json",
        "session-reset-pending.json",
        "signed-out.json",
        "stop.json",
    ] {
        match fs::symlink_metadata(args.source_dir.join(name)) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Ok(_) => return Err(Refusal::SourcePending),
            Err(_) => return Err(Refusal::MetadataFailed),
        }
    }
    let bytes = bounded_bytes(&args.source_dir.join("config.json"), 64 * 1024)?;
    let config = serde_json::from_slice(&bytes).map_err(|_| Refusal::ScopeMismatch)?;
    let config = crate::history::delivery_status::validate_config(config)
        .map_err(|_| Refusal::ScopeMismatch)?;
    // Bind scope using the production-validated configuration; unknown JSON and
    // display fields are never copied into the receipt or treated as authority.
    let scope = serde_json::json!({"version":config.version,"site_url":config.site_url,
        "account_id":config.account_id,"workspace_id":config.workspace_id,"org_id":config.org_id,
        "history_url":config.history_url,"delivery_account":config.delivery_account,"job_id":config.job_id});
    let hash = digest(&serde_json::to_vec(&scope).map_err(|_| Refusal::ScopeMismatch)?);
    if hash != args.expected_scope_sha256 {
        return Err(Refusal::ScopeMismatch);
    }
    let runtime = bounded_bytes(&args.source_dir.join("runtime.json"), 64 * 1024)?;
    let value: serde_json::Value =
        serde_json::from_slice(&runtime).map_err(|_| Refusal::MetadataFailed)?;
    for name in ["startup_id", "version", "revision"] {
        if value
            .get(name)
            .and_then(serde_json::Value::as_str)
            .is_none_or(str::is_empty)
        {
            return Err(Refusal::MetadataFailed);
        }
    }
    Ok((
        Metadata {
            config_sha256: digest(&bytes),
            runtime_sha256: digest(&runtime),
            reset_baseline_sha256: optional_digest(
                &args.reset_root.join("session-reset-baseline.json"),
            )?,
        },
        config,
    ))
}

pub(super) struct Input {
    pub expected: Vec<(PathBuf, Identity)>,
    pub metadata: Metadata,
    pub config: crate::history::delivery_status::Config,
}

impl Input {
    pub fn admit(args: &Options) -> Result<Self> {
        platform_supported()?;
        if args.max_source_bytes == 0
            || args.max_wal_bytes == 0
            || args.min_free_bytes == 0
            || args.max_steps == 0
            || args.max_duration_ms == 0
            || !valid_hash(&args.expected_scope_sha256)
        {
            return Err(Refusal::InvalidArguments);
        }
        validate_output(args)?;
        private_directory(&args.reset_root)?;
        private_directory(&args.source_dir)?;
        // The installed app's `probe`, or beside a development reset root
        // (`~/.agentworkforce/dev`) its build's `probe.dev`.
        let roots = crate::history::build_scope::collector_roots_of_state(&args.reset_root);
        if !args
            .source_dir
            .parent()
            .is_some_and(|parent| roots.iter().any(|root| root == parent))
        {
            return Err(Refusal::UnsafePath);
        }
        let mut paths = vec![
            args.source_dir.join("desktop.lock"),
            args.source_dir.join("collector.lock"),
            args.source_dir.join("delivery-queue.migration-lock"),
            args.reset_root.join("session-reset-intent.lock"),
            args.reset_root.join("session-reset.lock"),
        ];
        let mut bytes = 0u64;
        for name in [HISTORY, QUEUE] {
            let path = args.source_dir.join(name);
            bytes = bytes
                .checked_add(
                    fs::symlink_metadata(&path)
                        .map_err(|_| Refusal::MetadataFailed)?
                        .len(),
                )
                .ok_or(Refusal::ByteLimit)?;
            paths.push(path.clone());
            // Conservative admission requires existing supported WAL context.
            // SQLite can still do normal auxiliary bookkeeping after opening.
            paths.push(path.with_file_name(format!("{name}-wal")));
            paths.push(path.with_file_name(format!("{name}-shm")));
        }
        if bytes > args.max_source_bytes {
            return Err(Refusal::ByteLimit);
        }
        let expected = paths
            .into_iter()
            .map(|path| Ok((path.clone(), identity(&path)?)))
            .collect::<Result<Vec<_>>>()?;
        let (metadata, config) = metadata(args)?;
        Ok(Self {
            expected,
            metadata,
            config,
        })
    }
    pub fn recheck(&self, args: &Options) -> Result<()> {
        private_directory(&args.reset_root)?;
        private_directory(&args.source_dir)?;
        private_directory(args.output_dir.parent().ok_or(Refusal::UnsafePath)?)?;
        for (path, expected) in &self.expected {
            if &identity(path)? != expected {
                return Err(Refusal::SourceChanged);
            }
        }
        if metadata(args)?.0 != self.metadata {
            return Err(Refusal::LifecycleChanged);
        }
        Ok(())
    }
    pub fn wal_bytes(&self, args: &Options) -> Result<u64> {
        let mut bytes = 0u64;
        for name in [HISTORY, QUEUE] {
            let path = args.source_dir.join(format!("{name}-wal"));
            identity(&path)?;
            bytes = bytes
                .checked_add(
                    fs::metadata(path)
                        .map_err(|_| Refusal::MetadataFailed)?
                        .len(),
                )
                .ok_or(Refusal::WalBudget)?;
        }
        Ok(bytes)
    }
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
