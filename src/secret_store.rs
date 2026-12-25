//! API key storage on Linux: the desktop keyring through `secret-tool` (libsecret), else a
//! `0600` file in the config directory for systems without a running keyring.
//!
//! Keys reach `secret-tool` on stdin, never the command line, and are never logged.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use super::{present, wait_with_deadline};

const DEADLINE: Duration = Duration::from_secs(10);

pub struct SecretStore {
    /// `secret-tool`, or a stand-in under test.
    tool: PathBuf,
    file: PathBuf,
    deadline: Duration,
}

enum ToolOutcome {
    /// The tool ran and exited with status 0.
    Ok(Vec<u8>),
    /// The `secret-tool` binary is not installed (`ENOENT`).
    NotInstalled,
    /// The tool failed to start, exited non-zero, timed out, or closed stdin early.
    Failed,
}

impl SecretStore {
    pub fn new(tool: impl Into<PathBuf>, config_dir: &Path) -> Self {
        Self {
            tool: tool.into(),
            file: config_dir.join("credentials.json"),
            deadline: DEADLINE,
        }
    }

    /// Checks the fallback file before the keyring: a successful keyring `store` clears the
    /// file entry, so any key or tombstone in the file is newer than a stale keyring item.
    pub fn find(&self, service: &str, account: &str) -> Option<String> {
        let saved = self.read_file().unwrap_or_else(|err| {
            eprintln!("thoughtbox: could not read saved keys: {err}");
            BTreeMap::new()
        });
        if let Some(val) = saved.get(&entry(service, account)) {
            return present(val.as_deref());
        }
        self.find_in_keyring(service, account)
    }

    /// Saves the key in the keyring, or in the private file when no keyring takes it.
    pub fn store(&self, service: &str, account: &str, key: &str) -> io::Result<()> {
        let in_keyring = matches!(
            self.run(&["store", "--label=Thoughtbox"], service, account, key),
            ToolOutcome::Ok(_)
        );
        self.update_file(|saved| {
            if in_keyring {
                saved.remove(&entry(service, account));
            } else {
                saved.insert(entry(service, account), Some(key.to_owned()));
            }
        })
    }

    pub fn remove(&self, service: &str, account: &str) -> io::Result<()> {
        // Real `secret-tool clear` exits 0 even when no matching item exists and exits non-zero
        // on D-Bus/keyring errors. When clear fails:
        // - If the key is already tracked in `credentials.json` (fallback-file mode, e.g.
        //   Hyprland/Sway/headless with `secret-tool` installed but no daemon), replace it with a
        //   `None` tombstone so the plaintext secret is erased and no stale keyring item can
        //   resurrect later.
        // - If `credentials.json` has no entry (keyring-only or unknown), fail loudly so a
        //   locked keyring cannot hide a surviving secret.
        match self.run(&["clear"], service, account, "") {
            ToolOutcome::Ok(_) | ToolOutcome::NotInstalled => self.update_file(|saved| {
                saved.remove(&entry(service, account));
            }),
            ToolOutcome::Failed => {
                let key = entry(service, account);
                let mut had_entry = false;
                self.update_file(|saved| {
                    if let Some(slot) = saved.get_mut(&key) {
                        had_entry = true;
                        *slot = None;
                    }
                })?;
                if had_entry {
                    Ok(())
                } else {
                    Err(io::Error::other(
                        "could not remove the key from the desktop keyring",
                    ))
                }
            }
        }
    }

    fn find_in_keyring(&self, service: &str, account: &str) -> Option<String> {
        match self.run(&["lookup"], service, account, "") {
            ToolOutcome::Ok(out) => present(std::str::from_utf8(&out).ok()),
            ToolOutcome::NotInstalled | ToolOutcome::Failed => None,
        }
    }

    /// Runs the tool on one item, distinguishing a missing binary from a runtime failure.
    fn run(&self, verb: &[&str], service: &str, account: &str, input: &str) -> ToolOutcome {
        let stdin = if input.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        };
        let mut child = match Command::new(&self.tool)
            .args(verb)
            .args(["service", service, "account", account])
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return ToolOutcome::NotInstalled,
            Err(_) => return ToolOutcome::Failed,
        };
        // A tool that exits without reading breaks the pipe; its exit status decides.
        let written = match child.stdin.take() {
            Some(mut pipe) => pipe.write_all(input.as_bytes()),
            None => Ok(()),
        };
        match wait_with_deadline(child, self.deadline) {
            Some(out) if written.is_ok() => ToolOutcome::Ok(out),
            _ => ToolOutcome::Failed,
        }
    }

    /// Reads fallback keys (`Some(key)`) and deletion tombstones (`None`).
    fn read_file(&self) -> io::Result<BTreeMap<String, Option<String>>> {
        match fs::read(&self.file) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(err) => Err(err),
        }
    }

    fn update_file(
        &self,
        change: impl FnOnce(&mut BTreeMap<String, Option<String>>),
    ) -> io::Result<()> {
        let before = self.read_file()?;
        let mut after = before.clone();
        change(&mut after);
        if after == before {
            return Ok(());
        }
        if let Some(dir) = self.file.parent() {
            fs::create_dir_all(dir)?;
        }
        let pending = self.file.with_extension("json.tmp");
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&pending)?;
        // `mode` only applies to a new file, and a leftover one may be readable by others.
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        file.write_all(&serde_json::to_vec_pretty(&after)?)?;
        file.sync_all()?;
        fs::rename(&pending, &self.file)
    }
}

fn entry(service: &str, account: &str) -> String {
    format!("{service}/{account}")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("tbx-secret-{name}-{}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        /// A `secret-tool` stand-in that keeps one key in a file beside it and matches real
        /// libsecret exit codes (`clear` exits 0 even when absent; `.fail` / `.hang` simulate
        /// a locked or wedged keyring daemon).
        fn fake_tool(&self) -> PathBuf {
            let tool = self.0.join("secret-tool");
            let kept = self.0.join("keyring");
            let kept = kept.display();
            fs::write(
                &tool,
                format!(
                    "#!/bin/sh\necho \"$@\" >> '{kept}.args'\n\
                     if [ -f '{kept}.hang' ]; then exec sleep 10; fi\n\
                     if [ -f '{kept}.fail' ]; then exit 1; fi\n\
                     case $1 in\n\
                     store) cat > '{kept}';;\nlookup) cat '{kept}' 2>/dev/null;;\n\
                     clear) rm -f '{kept}';;\nesac\n"
                ),
            )
            .unwrap();
            fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
            tool
        }

        fn set_keyring_failing(&self, failing: bool) {
            let flag = self.0.join("keyring.fail");
            if failing {
                fs::write(&flag, "").unwrap();
            } else {
                let _ = fs::remove_file(&flag);
            }
        }

        fn set_keyring_hanging(&self, hanging: bool) {
            let flag = self.0.join("keyring.hang");
            if hanging {
                fs::write(&flag, "").unwrap();
            } else {
                let _ = fs::remove_file(&flag);
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn without_a_keyring_keys_go_to_a_private_file() {
        let dir = Scratch::new("file");
        let config = dir.0.join("config");
        let store = SecretStore::new(dir.0.join("missing-tool"), &config);
        assert_eq!(store.find("svc", "a"), None);
        store.store("svc", "a", "key-a").unwrap();
        store.store("svc", "b", "key-b").unwrap();
        assert_eq!(store.find("svc", "a").as_deref(), Some("key-a"));

        let file = config.join("credentials.json");
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        store.remove("svc", "a").unwrap();
        store.remove("svc", "a").unwrap();
        assert_eq!(store.find("svc", "a"), None);
        assert_eq!(store.find("svc", "b").as_deref(), Some("key-b"));
    }

    #[test]
    fn a_leftover_readable_temp_file_does_not_expose_the_key() {
        let dir = Scratch::new("leftover");
        let pending = dir.0.join("credentials.json.tmp");
        fs::write(&pending, "old").unwrap();
        fs::set_permissions(&pending, fs::Permissions::from_mode(0o644)).unwrap();
        let store = SecretStore::new(dir.0.join("missing-tool"), &dir.0);
        store.store("svc", "a", "key-a").unwrap();
        let mode = fs::metadata(dir.0.join("credentials.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_keyring_is_preferred_and_the_key_never_reaches_the_command_line() {
        let dir = Scratch::new("tool");
        let config = dir.0.join("config");
        // A key saved before the keyring worked moves out of the file.
        SecretStore::new(dir.0.join("missing-tool"), &config)
            .store("svc", "a", "old-key")
            .unwrap();
        let store = SecretStore::new(dir.fake_tool(), &config);
        store.store("svc", "a", "new-key").unwrap();
        assert_eq!(store.find("svc", "a").as_deref(), Some("new-key"));
        assert!(store.read_file().unwrap().is_empty());
        let args = fs::read_to_string(dir.0.join("keyring.args")).unwrap();
        assert!(args.contains("service svc account a"));
        assert!(!args.contains("new-key"));
        store.remove("svc", "a").unwrap();
        assert_eq!(store.find("svc", "a"), None);
    }

    #[test]
    fn stale_keyring_item_does_not_shadow_newer_fallback_file_key() {
        let dir = Scratch::new("stale-shadow");
        let config = dir.0.join("config");
        let store = SecretStore::new(dir.fake_tool(), &config);

        store.store("svc", "a", "old-key").unwrap();
        assert_eq!(store.find("svc", "a").as_deref(), Some("old-key"));
        assert!(store.read_file().unwrap().is_empty());

        // Keyring fails temporarily on update, so the newer key lands in credentials.json
        // while the stale key remains in the desktop keyring.
        dir.set_keyring_failing(true);
        store.store("svc", "a", "new-key").unwrap();
        assert_eq!(store.find("svc", "a").as_deref(), Some("new-key"));

        // Once the keyring comes back, find() must still return the newer fallback file key.
        dir.set_keyring_failing(false);
        assert_eq!(
            fs::read_to_string(dir.0.join("keyring")).unwrap(),
            "old-key"
        );
        assert_eq!(store.find("svc", "a").as_deref(), Some("new-key"));

        // A subsequent successful keyring store promotes the new key and clears the file entry.
        store.store("svc", "a", "newest-key").unwrap();
        assert!(store.read_file().unwrap().is_empty());
        assert_eq!(store.find("svc", "a").as_deref(), Some("newest-key"));
    }

    #[test]
    fn remove_fails_when_keyring_only_key_cannot_be_cleared() {
        let dir = Scratch::new("remove-fail");
        let config = dir.0.join("config");
        let mut store = SecretStore::new(dir.fake_tool(), &config);

        store.store("svc", "a", "kept-key").unwrap();
        assert!(store.read_file().unwrap().is_empty());

        // When the keyring daemon is locked/unavailable and there is no fallback file entry,
        // both clear and lookup fail: remove() must return Err while the secret survives.
        dir.set_keyring_failing(true);
        assert!(store.remove("svc", "a").is_err());
        dir.set_keyring_failing(false);

        // A hanging secret-tool clear also fails loudly for a keyring-only key.
        store.deadline = Duration::from_millis(150);
        dir.set_keyring_hanging(true);
        assert!(store.remove("svc", "a").is_err());
        dir.set_keyring_hanging(false);
        store.deadline = DEADLINE;

        // Once the keyring works again, the key is still there until remove() succeeds, and a
        // repeat remove() on the now-absent item succeeds because `secret-tool clear` exits 0.
        assert_eq!(store.find("svc", "a").as_deref(), Some("kept-key"));
        store.remove("svc", "a").unwrap();
        assert_eq!(store.find("svc", "a"), None);
        store.remove("svc", "a").unwrap();

        // When secret-tool is not installed at all, remove() succeeds.
        let no_tool = SecretStore::new(dir.0.join("missing-tool"), &config);
        no_tool.store("svc", "b", "file-only").unwrap();
        no_tool.remove("svc", "b").unwrap();
        no_tool.remove("svc", "b").unwrap();
        assert_eq!(no_tool.find("svc", "b"), None);
    }

    #[test]
    fn fallback_mode_remove_tombstones_key_and_blocks_stale_resurrection() {
        let dir = Scratch::new("fallback-tombstone");
        let config = dir.0.join("config");
        let store = SecretStore::new(dir.fake_tool(), &config);

        // Minimal Linux setup (e.g. Hyprland/Sway/headless): `secret-tool` is installed on PATH
        // but no keyring daemon is running, so every `secret-tool` call fails.
        dir.set_keyring_failing(true);
        store.store("svc", "a", "fallback-secret").unwrap();
        assert_eq!(store.find("svc", "a").as_deref(), Some("fallback-secret"));

        // Removing in fallback mode succeeds, erases the plaintext secret from disk, and leaves
        // a tombstone (`None`) so a repeat remove is idempotent.
        store.remove("svc", "a").unwrap();
        let raw = fs::read_to_string(config.join("credentials.json")).unwrap();
        assert!(!raw.contains("fallback-secret"));
        assert_eq!(store.read_file().unwrap().get("svc/a"), Some(&None));
        assert_eq!(store.find("svc", "a"), None);
        store.remove("svc", "a").unwrap();

        // Even if a keyring later appears holding a stale secret, the tombstone blocks it from
        // resurrecting in find().
        fs::write(dir.0.join("keyring"), "stale-secret").unwrap();
        dir.set_keyring_failing(false);
        assert_eq!(store.find("svc", "a"), None);

        // Once the keyring is healthy again, remove() clears the stale keyring item and cleans
        // up the tombstone entry from credentials.json.
        store.remove("svc", "a").unwrap();
        assert!(store.read_file().unwrap().is_empty());
        assert_eq!(store.find("svc", "a"), None);

        // A new store() also clears a tombstone once the keyring works again.
        store.store("svc", "a", "older-key").unwrap();
        dir.set_keyring_failing(true);
        store.store("svc", "a", "temp-file-key").unwrap();
        store.remove("svc", "a").unwrap();
        dir.set_keyring_failing(false);
        assert_eq!(store.find("svc", "a"), None);
        store.store("svc", "a", "fresh-key").unwrap();
        assert!(store.read_file().unwrap().is_empty());
        assert_eq!(store.find("svc", "a").as_deref(), Some("fresh-key"));
    }
}
