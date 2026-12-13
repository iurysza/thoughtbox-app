//! The editable shortcut file is the desktop source of truth; hermetic windows never use it.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use gpui::App;

use crate::app::SharedApp;
use crate::prefs::Keybindings;

pub(super) fn path(support: &Path) -> PathBuf {
    support.join("keybindings.json")
}

pub(crate) fn save(support: &Path, bindings: &Keybindings) -> io::Result<()> {
    fs::create_dir_all(support)?;
    let pending = support.join("keybindings.json.tmp");
    fs::write(&pending, bindings.to_json())?;
    fs::rename(pending, path(support))
}

pub(crate) fn load(support: &Path, fallback: &Keybindings) -> io::Result<Keybindings> {
    match fs::read_to_string(path(support)) {
        Ok(raw) => {
            let object =
                serde_json::from_str::<serde_json::Value>(&crate::prefs::plain_json(&raw))?;
            if !object.is_object() {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "keybindings.json must contain an object",
                ));
            }
            let (bindings, problems) = Keybindings::from_json(&raw);
            for problem in problems {
                eprintln!("thoughtbox: {problem}");
            }
            Ok(bindings)
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            save(support, fallback)?;
            Ok(fallback.clone())
        }
        Err(err) => Err(err),
    }
}

pub(crate) fn watch(shared: SharedApp, cx: &mut App) {
    let file = path(&shared.support_dir);
    let background = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let mut last = stamp(&file);
        loop {
            background.timer(Duration::from_secs(1)).await;
            let next = stamp(&file);
            if next == last {
                continue;
            }
            last = next;
            let Ok(mut prefs) = shared.prefs.lock().map(|value| value.clone()) else {
                break;
            };
            match load(&shared.support_dir, &prefs.keybindings) {
                Ok(keys) if prefs.keybindings != keys => {
                    prefs.keybindings = keys;
                    cx.update(|cx| shared.apply_prefs(None, &prefs, cx));
                }
                Ok(_) => {}
                Err(err) => eprintln!("thoughtbox: could not reload keybindings: {err}"),
            }
        }
    })
    .detach();
}

fn stamp(file: &Path) -> Option<(SystemTime, u64)> {
    let metadata = fs::metadata(file).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}
