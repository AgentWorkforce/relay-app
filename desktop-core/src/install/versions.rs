//! A per-user Windows install keeps every version it installed beside the
//! others (`<root>\<version>\<tree>\bin\agent-relay-probe.exe`, see
//! [`super`]), and the updater leaves the earlier folders in place. Settings
//! a provider kept from the previous version still name that version's core,
//! so they stay ours after an update and the current version can move them
//! to its own core. Nothing else that merely ends in `agent-relay-probe.exe`
//! is ours: ownership is what protects a person's own entries.

use std::path::Path;

/// Whether `helper` is this install's core in any version folder: the same
/// install root as `current` (the parent of `current`'s version folder, under
/// `Programs\AgentRelay`), any one folder below it, then the same tree and
/// `bin\agent-relay-probe.exe` as `current`. Windows compares paths without
/// regard to case and accepts either separator.
#[cfg(windows)]
pub fn same_install_core(helper: &Path, current: &Path) -> bool {
    helper
        .to_str()
        .zip(current.to_str())
        .is_some_and(|(helper, current)| same_install_core_text(helper, current))
}

/// Only Windows keeps one install folder per version beside the others.
#[cfg(not(windows))]
pub fn same_install_core(_helper: &Path, _current: &Path) -> bool {
    false
}

/// [`same_install_core`] on Windows path text, on every platform so tests
/// run everywhere.
#[cfg(any(windows, test))]
fn same_install_core_text(helper: &str, current: &str) -> bool {
    let helper = segments(helper);
    let current = segments(current);
    // `<root>\<version>\<tree>\bin\agent-relay-probe.exe`.
    let Some(version) = current.len().checked_sub(4) else {
        return false;
    };
    prefix(&current).is_some_and(|prefix| version >= prefix + 2)
        && current[version - 2..version] == ["programs", "agentrelay"]
        && current[version + 2..] == ["bin", "agent-relay-probe.exe"]
        && helper.len() == current.len()
        && folder_name(&helper[version])
        && helper
            .iter()
            .zip(&current)
            .enumerate()
            .all(|(index, (helper, current))| index == version || helper == current)
}

#[cfg(any(windows, test))]
fn segments(path: &str) -> Vec<String> {
    path.split(['\\', '/']).map(str::to_lowercase).collect()
}

/// How many segments `C:\…` (one) or `\\server\share\…` (four) begin with;
/// none for a relative path.
#[cfg(any(windows, test))]
fn prefix(segments: &[String]) -> Option<usize> {
    match segments {
        [drive, ..]
            if drive.len() == 2
                && drive.ends_with(':')
                && drive.starts_with(|c: char| c.is_ascii_alphabetic()) =>
        {
            Some(1)
        }
        [empty, unc, server, share, ..]
            if empty.is_empty() && unc.is_empty() && !server.is_empty() && !share.is_empty() =>
        {
            Some(4)
        }
        _ => None,
    }
}

/// One ordinary folder name: never empty, `.`, `..`, a stream (`:`) or a
/// control character.
#[cfg(any(windows, test))]
fn folder_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.chars().any(|c| c == ':' || c.is_control())
}

#[cfg(test)]
mod tests {
    use super::same_install_core_text as ours;

    const ROOT: &str = r"C:\Users\a\AppData\Local\Programs\AgentRelay";
    const CURRENT: &str = r"C:\Users\a\AppData\Local\Programs\AgentRelay\2026.12.13\AgentRelay-Windows-x64\bin\agent-relay-probe.exe";

    fn core(version: &str) -> String {
        format!(r"{ROOT}\{version}\AgentRelay-Windows-x64\bin\agent-relay-probe.exe")
    }

    #[test]
    fn any_version_folder_under_the_same_root_is_ours() {
        for version in ["2026.12.12", "2026.12.13", "2026.11.1-beta.2"] {
            assert!(ours(&core(version), CURRENT), "{version}");
        }
    }

    #[test]
    fn a_core_outside_the_install_root_is_foreign() {
        for helper in [
            r"C:\Other\2026.12.12\bin\agent-relay-probe.exe",
            r"C:\Other\2026.12.12\AgentRelay-Windows-x64\bin\agent-relay-probe.exe",
            r"C:\Users\b\AppData\Local\Programs\AgentRelay\2026.12.12\AgentRelay-Windows-x64\bin\agent-relay-probe.exe",
            r"D:\Users\a\AppData\Local\Programs\AgentRelay\2026.12.12\AgentRelay-Windows-x64\bin\agent-relay-probe.exe",
            r"C:\Users\a\AppData\Local\Programs\Other\2026.12.12\AgentRelay-Windows-x64\bin\agent-relay-probe.exe",
            r"C:\Users\a\AppData\Local\Programs\AgentRelay\2026.12.12\AgentRelay-Windows-arm64\bin\agent-relay-probe.exe",
            r"C:\Users\a\AppData\Local\Programs\AgentRelay\2026.12.12\AgentRelay-Windows-x64\bin\other.exe",
            r"C:\Users\a\AppData\Local\Programs\AgentRelay\2026.12.12\AgentRelay-Windows-x64\lib\agent-relay-probe.exe",
            r"Users\a\AppData\Local\Programs\AgentRelay\2026.12.12\AgentRelay-Windows-x64\bin\agent-relay-probe.exe",
            "agent-relay-probe.exe",
            "",
        ] {
            assert!(!ours(helper, CURRENT), "{helper}");
        }
    }

    #[test]
    fn an_extra_or_missing_component_is_foreign() {
        for helper in [
            format!(r"{ROOT}\2026.12.12\nested\AgentRelay-Windows-x64\bin\agent-relay-probe.exe"),
            format!(r"{ROOT}\AgentRelay-Windows-x64\bin\agent-relay-probe.exe"),
            format!(r"{ROOT}\2026.12.12\bin\agent-relay-probe.exe"),
            format!(r"{ROOT}\2026.12.12\AgentRelay-Windows-x64\bin\bin\agent-relay-probe.exe"),
            format!(r"{ROOT}\\AgentRelay-Windows-x64\bin\agent-relay-probe.exe"),
            format!(r"{ROOT}\..\AgentRelay-Windows-x64\bin\agent-relay-probe.exe"),
            format!(r"{ROOT}\.\AgentRelay-Windows-x64\bin\agent-relay-probe.exe"),
            format!(r"{ROOT}\2026.12.12:x\AgentRelay-Windows-x64\bin\agent-relay-probe.exe"),
            format!(r"{ROOT}\2026.12.12\AgentRelay-Windows-x64\bin\agent-relay-probe.exe\x"),
        ] {
            assert!(!ours(&helper, CURRENT), "{helper}");
        }
    }

    #[test]
    fn case_and_separator_variants_are_ours() {
        for helper in [
            r"c:\users\A\appdata\local\PROGRAMS\agentrelay\2026.12.12\agentrelay-windows-X64\BIN\Agent-Relay-Probe.EXE".to_owned(),
            core("2026.12.12").replace('\\', "/"),
            r"C:/Users\a/AppData\Local/Programs\AgentRelay/2026.12.12\AgentRelay-Windows-x64/bin\agent-relay-probe.exe".to_owned(),
        ] {
            assert!(ours(&helper, CURRENT), "{helper}");
        }
        assert!(ours(&core("2026.12.12"), &CURRENT.to_uppercase()));
        assert!(ours(&core("2026.12.12"), &CURRENT.replace('\\', "/")));
    }

    #[test]
    fn only_a_current_core_in_a_per_user_install_has_versions() {
        for current in [
            r"C:\src\2026.12.13\target\bin\agent-relay-probe.exe",
            r"C:\x\Programs\AgentRelay\2026.12.13\AgentRelay-Windows-x64\bin\agent-relay.exe",
            r"Programs\AgentRelay\2026.12.13\AgentRelay-Windows-x64\bin\agent-relay-probe.exe",
            r"\\host\Programs\AgentRelay\2026.12.13\T\bin\agent-relay-probe.exe",
        ] {
            let helper = current.replace("2026.12.13", "2026.12.12");
            assert!(!ours(&helper, current), "{current}");
        }
        assert!(ours(
            r"\\host\share\Programs\AgentRelay\2026.12.12\T\bin\agent-relay-probe.exe",
            r"\\host\share\Programs\AgentRelay\2026.12.13\T\bin\agent-relay-probe.exe"
        ));
        assert!(!ours(
            r"\\other\share\Programs\AgentRelay\2026.12.12\T\bin\agent-relay-probe.exe",
            r"\\host\share\Programs\AgentRelay\2026.12.13\T\bin\agent-relay-probe.exe"
        ));
    }
}
