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
}

impl SecretStore {
    pub fn new(tool: impl Into<PathBuf>, config_dir: &Path) -> Self {
        Self {
            tool: tool.into(),
            file: config_dir.join("credentials.json"),
        }
    }

    pub fn find(&self, service: &str, account: &str) -> Option<String> {
        self.find_in_keyring(service, account).or_else(|| {
            let saved = self.read_file().unwrap_or_else(|err| {
                eprintln!("thoughtbox: could not read saved keys: {err}");
                BTreeMap::new()
            });
            present(saved.get(&entry(service, account)).map(String::as_str))
        })
    }

    /// Saves the key in the keyring, or in the private file when no keyring takes it.
    pub fn store(&self, service: &str, account: &str, key: &str) -> io::Result<()> {
        let in_keyring = self
            .run(&["store", "--label=Thoughtbox"], service, account, key)
            .is_some();
        self.update_file(|saved| {
            if in_keyring {
                saved.remove(&entry(service, account));
            } else {
                saved.insert(entry(service, account), key.to_owned());
            }
        })
    }

    pub fn remove(&self, service: &str, account: &str) -> io::Result<()> {
        // `clear` also fails when there is nothing to clear, so ask whether the key is gone.
        if self.run(&["clear"], service, account, "").is_none()
            && self.find_in_keyring(service, account).is_some()
        {
            return Err(io::Error::other("the keyring refused to remove it"));
        }
        self.update_file(|saved| {
            saved.remove(&entry(service, account));
        })
    }

    fn find_in_keyring(&self, service: &str, account: &str) -> Option<String> {
        let out = self.run(&["lookup"], service, account, "")?;
        present(std::str::from_utf8(&out).ok())
    }

    /// Runs the tool on one item; `None` when it is missing, fails or does not answer.
    fn run(&self, verb: &[&str], service: &str, account: &str, input: &str) -> Option<Vec<u8>> {
        let mut child = Command::new(&self.tool)
            .args(verb)
            .args(["service", service, "account", account])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        // A tool that exits without reading breaks the pipe; its exit status decides.
        let written = child.stdin.take()?.write_all(input.as_bytes());
        let out = wait_with_deadline(child, DEADLINE)?;
        (input.is_empty() || written.is_ok()).then_some(out)
    }

    fn read_file(&self) -> io::Result<BTreeMap<String, String>> {
        match fs::read(&self.file) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(err) => Err(err),
        }
    }

    fn update_file(&self, change: impl FnOnce(&mut BTreeMap<String, String>)) -> io::Result<()> {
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

        /// A `secret-tool` that keeps one key in a file beside it.
        fn fake_tool(&self) -> PathBuf {
            let tool = self.0.join("secret-tool");
            let kept = self.0.join("keyring");
            let kept = kept.display();
            fs::write(
                &tool,
                format!(
                    "#!/bin/sh\necho \"$@\" >> '{kept}.args'\ncase $1 in\n\
                     store) cat > '{kept}';;\nlookup) cat '{kept}' 2>/dev/null;;\n\
                     clear) rm '{kept}' 2>/dev/null;;\nesac\n"
                ),
            )
            .unwrap();
            fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
            tool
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
}
