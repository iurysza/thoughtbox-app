//! Keychain credential lookup and transparent legacy-service migration for Thoughtbox.

#[cfg(test)]
use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::secret_store::SecretStore;
use super::{present, wait_with_deadline};

/// Thoughtbox's login keychain service.
pub const KEYCHAIN_SERVICE: &str = "dev.iurysouza.thoughtbox";
/// Legacy keychain service consulted on read for seamless migration.
pub const LEGACY_KEYCHAIN_SERVICE: &str = "dev.iurysouza.writeon";
pub const DEFAULT_KEYCHAIN_ACCOUNT: &str = "LunaRoute API key";
/// Isolated login keychain account for OpenRouter keys (OAuth PKCE or pasted API key).
pub const OPENROUTER_KEYCHAIN_ACCOUNT: &str = "OPENROUTER_API_KEY";

/// A place keys are saved.
pub trait Keychain: Send + Sync {
    fn find(&self, service: &str, account: &str) -> Option<String>;
    /// Best-effort copy of a migrated key into the canonical service.
    fn copy_to(&self, _service: &str, _account: &str, _key: &str) {}
}

/// No keychain at all.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoKeychain;

impl Keychain for NoKeychain {
    fn find(&self, _service: &str, _account: &str) -> Option<String> {
        None
    }
}

/// Keys held in memory, for tests and scripted runs.
#[cfg(test)]
#[derive(Debug, Clone, Default)]
pub struct MemoryKeychain(pub HashMap<(String, String), String>);

#[cfg(test)]
impl MemoryKeychain {
    pub fn with(service: &str, account: &str, key: &str) -> MemoryKeychain {
        let mut keys = HashMap::new();
        keys.insert((service.to_string(), account.to_string()), key.to_string());
        MemoryKeychain(keys)
    }
}

#[cfg(test)]
impl Keychain for MemoryKeychain {
    fn find(&self, service: &str, account: &str) -> Option<String> {
        self.0
            .get(&(service.to_string(), account.to_string()))
            .cloned()
    }
}

/// The macOS login keychain through `/usr/bin/security`, or [`SecretStore`] on Linux.
/// Never consulted under `cargo test` or with `THOUGHTBOX_KEYCHAIN=off`, so a test can never raise
/// the system's "allow access" prompt. Gives up after ten seconds; the item's own access
/// list decides whether macOS asks.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemKeychain;

impl SystemKeychain {
    pub fn enabled() -> bool {
        let off = std::env::var("THOUGHTBOX_KEYCHAIN")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "off" | "0" | "no"));
        !cfg!(test) && !off
    }
}

impl Keychain for SystemKeychain {
    fn find(&self, service: &str, account: &str) -> Option<String> {
        if !SystemKeychain::enabled() {
            return None;
        }
        if !cfg!(target_os = "macos") {
            return linux_store().find(service, account);
        }
        let child = Command::new("/usr/bin/security")
            .args(["find-generic-password", "-s", service, "-a", account, "-w"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let output = wait_with_deadline(child, Duration::from_secs(10))?;
        present(std::str::from_utf8(&output).ok())
    }

    fn copy_to(&self, service: &str, account: &str, key: &str) {
        if !SystemKeychain::enabled() {
            return;
        }
        if !cfg!(target_os = "macos") {
            if let Err(err) = linux_store().store(service, account, key) {
                eprintln!("thoughtbox: could not migrate a saved key: {err}");
            }
            return;
        }
        let mut child = match Command::new("/usr/bin/security")
            .args([
                "add-generic-password",
                "-U",
                "-s",
                service,
                "-a",
                account,
                "-w",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(err) => {
                eprintln!("thoughtbox: keychain migration spawn failed: {err}");
                return;
            }
        };
        if let Some(mut stdin) = child.stdin.take()
            && let Err(err) = write!(stdin, "{key}\n{key}\n")
        {
            eprintln!("thoughtbox: keychain migration write failed: {err}");
            return;
        }
        if wait_with_deadline(child, Duration::from_secs(10)).is_none() {
            eprintln!("thoughtbox: keychain migration did not complete");
        }
    }
}

/// Where Linux keeps keys.
pub fn linux_store() -> SecretStore {
    SecretStore::new("secret-tool", &crate::storage::config_dir())
}

pub(super) fn find_key_with_migration(
    keychain: &dyn Keychain,
    service: &str,
    account: &str,
) -> Option<String> {
    if let Some(found) = present(keychain.find(service, account).as_deref()) {
        return Some(found);
    }
    if service == KEYCHAIN_SERVICE
        && account == DEFAULT_KEYCHAIN_ACCOUNT
        && let Some(legacy) = present(keychain.find(LEGACY_KEYCHAIN_SERVICE, account).as_deref())
    {
        keychain.copy_to(KEYCHAIN_SERVICE, account, &legacy);
        return Some(legacy);
    }
    None
}
