//! Installation lookup only. Delivery still requires the core's independent
//! signed-process and native held-session proof.
use super::*;

pub(super) fn candidates(vscode: &Path, snap: Option<&Path>) -> Vec<PathBuf> {
    let resolved = fs::canonicalize(vscode).unwrap_or_else(|_| vscode.to_owned());
    let mut paths = Vec::new();
    if vscode.ends_with("snap/bin/code") || resolved.file_name().is_some_and(|name| name == "snap")
    {
        paths.extend(snap.map(Path::to_owned));
    }
    for executable in [vscode, resolved.as_path()] {
        if let Some(app) = executable
            .ancestors()
            .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        {
            paths.push(app.join("Contents/Resources/app/extensions/copilot"));
        } else if let Some(parent) = executable.parent() {
            paths.push(parent.join("resources/app/extensions/copilot"));
            paths.extend(
                versioned(parent)
                    .into_iter()
                    .map(|dir| dir.join("resources/app/extensions/copilot")),
            );
            if let Some(base) = parent.parent() {
                paths.push(base.join("resources/app/extensions/copilot"));
                paths.push(base.join("extensions/copilot"));
            }
        }
    }
    let mut unique = Vec::new();
    for path in paths {
        if !unique.contains(&path) {
            unique.push(path);
        }
    }
    unique
}
/// Entries read from the executable's folder when looking for versioned
/// resource folders. A VS Code install folder holds a few dozen entries.
const VERSIONED_SCAN_LIMIT: usize = 512;
/// Versioned resource folders kept, newest first.
const VERSIONED_KEEP: usize = 8;

/// VS Code on Windows can keep its resources in a folder named for the build's
/// commit beside `Code.exe`: `<install>\<commit>\resources\app\...`. This is
/// the same rule the core's proof uses: resources live beside the executable
/// or exactly one folder below it. Only immediate children that contain a
/// `resources` folder count; nothing deeper is searched. Several matches are
/// ordered newest modification time first, then by name, so an update that
/// leaves the previous build's folder behind prefers the current one. Errors
/// are ignored.
fn versioned(install: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(install) else {
        return Vec::new();
    };
    let mut found: Vec<(Option<std::time::SystemTime>, PathBuf)> = entries
        .take(VERSIONED_SCAN_LIMIT)
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|dir| dir.join("resources").is_dir())
        .map(|dir| (fs::metadata(&dir).and_then(|m| m.modified()).ok(), dir))
        .collect();
    found.sort_by(|(left_time, left), (right_time, right)| {
        right_time.cmp(left_time).then_with(|| left.cmp(right))
    });
    found
        .into_iter()
        .take(VERSIONED_KEEP)
        .map(|(_, dir)| dir)
        .collect()
}
pub(super) fn is_chat_extension(path: &Path) -> bool {
    let package = path.join("package.json");
    if !fs::metadata(&package).is_ok_and(|m| m.is_file() && m.len() <= 2 * 1024 * 1024) {
        return false;
    }
    fs::read(&package)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|value| value["publisher"] == "GitHub" && value["name"] == "copilot-chat")
}
