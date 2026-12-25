//! Where Thoughtbox keeps its files. Std-only, so the app and both CLI binaries share it.
//!
//! macOS keeps everything in `~/Library/Application Support/Thoughtbox`. Linux follows the
//! XDG base directory spec: drafts and the control socket under `$XDG_DATA_HOME/thoughtbox`,
//! settings under `$XDG_CONFIG_HOME/thoughtbox`.

use std::path::{Path, PathBuf};

/// Drafts and runtime state (`~/.local/share/thoughtbox` on Linux).
pub fn data_dir() -> PathBuf {
    app_dir("XDG_DATA_HOME", ".local/share")
}

/// Control socket path: `$THOUGHTBOX_SOCKET` (or legacy `$WRITEON_SOCKET`), else in [`data_dir`].
pub fn default_socket_path() -> PathBuf {
    for key in ["THOUGHTBOX_SOCKET", "WRITEON_SOCKET"] {
        if let Some(path) = std::env::var_os(key).filter(|v| !v.is_empty()) {
            return PathBuf::from(path);
        }
    }
    data_dir().join("control.sock")
}

/// The app's directory under an XDG base, given the base's variable and default.
pub fn app_dir(xdg_var: &str, default: &str) -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    let xdg = std::env::var_os(xdg_var).map(PathBuf::from);
    resolve(cfg!(target_os = "macos"), Path::new(&home), xdg, default)
}

fn resolve(macos: bool, home: &Path, xdg: Option<PathBuf>, default: &str) -> PathBuf {
    if macos {
        return home.join("Library/Application Support/Thoughtbox");
    }
    // The spec says a relative value is invalid and must be ignored.
    xdg.filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(default))
        .join("thoughtbox")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(macos: bool, xdg: Option<&str>, default: &str) -> PathBuf {
        resolve(
            macos,
            Path::new("/home/ada"),
            xdg.map(PathBuf::from),
            default,
        )
    }

    #[test]
    fn macos_ignores_xdg_and_keeps_one_directory() {
        for default in [".local/share", ".config"] {
            assert_eq!(
                at(true, Some("/xdg"), default),
                Path::new("/home/ada/Library/Application Support/Thoughtbox")
            );
        }
    }

    #[test]
    fn linux_uses_absolute_xdg_values_and_falls_back_otherwise() {
        assert_eq!(
            at(false, Some("/xdg"), ".config"),
            Path::new("/xdg/thoughtbox")
        );
        for bad in [None, Some(""), Some("relative/dir")] {
            assert_eq!(
                at(false, bad, ".local/share"),
                Path::new("/home/ada/.local/share/thoughtbox")
            );
        }
    }
}
