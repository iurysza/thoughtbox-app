//! Blocking work that window commands start: each helper runs its I/O on GPUI's
//! background executor and returns the status line the window shows, so the
//! foreground task only awaits and never blocks the UI thread.

use std::path::PathBuf;

use gpui::BackgroundExecutor;

use crate::status_note::StatusNoteKind;
use crate::updates::{self, UpdateState};

/// Asks `feed` for the latest release off the UI thread and words the answer.
pub(crate) async fn check_updates_message(
    executor: BackgroundExecutor,
    feed: String,
    current: String,
) -> (String, StatusNoteKind) {
    let version = current.clone();
    let state = executor
        .spawn(async move { updates::check_updates(&feed, &version) })
        .await;
    update_message(&state, &current)
}

/// The status line and severity for a finished update check.
pub(crate) fn update_message(state: &UpdateState, current: &str) -> (String, StatusNoteKind) {
    match state {
        UpdateState::UpToDate => (
            format!("Thoughtbox {current} is up to date."),
            StatusNoteKind::Brief,
        ),
        UpdateState::Available { version, .. } => (
            format!("Update {version} available on GitHub Releases."),
            StatusNoteKind::Brief,
        ),
        UpdateState::Failed(err) => (format!("Update check: {err}"), StatusNoteKind::Error),
        UpdateState::Idle | UpdateState::Checking => {
            ("Update check complete.".into(), StatusNoteKind::Brief)
        }
    }
}

/// Writes an export off the UI thread and words the result.
pub(crate) async fn export_message(
    executor: BackgroundExecutor,
    dest: PathBuf,
    content: String,
) -> (String, StatusNoteKind) {
    let result = executor
        // arch:allow-blocking-io: runs on the background executor, never the UI thread.
        .spawn(async move { std::fs::write(dest, content) })
        .await;
    match result {
        Ok(()) => ("Exported".into(), StatusNoteKind::Brief),
        Err(err) => (format!("Export failed: {err}"), StatusNoteKind::Error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("thoughtbox-window-io-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[gpui::test]
    fn update_check_failure_reports_without_network(cx: &mut TestAppContext) {
        // Plain http to a public host is refused before any request goes out.
        let task = cx.foreground_executor().spawn(check_updates_message(
            cx.background_executor.clone(),
            "http://example.com/releases/latest".into(),
            "0.1.0".into(),
        ));
        cx.run_until_parked();
        let (msg, kind) = cx.foreground_executor().block_test(task);
        assert_eq!(kind, StatusNoteKind::Error);
        assert!(msg.starts_with("Update check: "), "{msg}");
        assert!(msg.contains("only over https"), "{msg}");
    }

    #[gpui::test]
    fn update_check_stays_pending_until_background_work_runs(cx: &mut TestAppContext) {
        let task = cx.foreground_executor().spawn(check_updates_message(
            cx.background_executor.clone(),
            "http://example.com/feed".into(),
            "0.1.0".into(),
        ));
        // Spawning returns at once: nothing ran on the caller yet.
        assert!(!task.is_ready());
        cx.run_until_parked();
        assert!(task.is_ready());
    }

    #[test]
    fn update_messages_cover_every_outcome() {
        assert_eq!(
            update_message(&UpdateState::UpToDate, "1.2.3"),
            (
                "Thoughtbox 1.2.3 is up to date.".into(),
                StatusNoteKind::Brief
            )
        );
        assert_eq!(
            update_message(
                &UpdateState::Available {
                    version: "2.0.0".into(),
                    url: String::new(),
                    notes: Vec::new(),
                },
                "1.2.3"
            ),
            (
                "Update 2.0.0 available on GitHub Releases.".into(),
                StatusNoteKind::Brief,
            )
        );
        assert_eq!(
            update_message(&UpdateState::Failed("offline".into()), "1.2.3"),
            ("Update check: offline".into(), StatusNoteKind::Error)
        );
    }

    #[gpui::test]
    fn export_writes_file_in_background(cx: &mut TestAppContext) {
        let scratch = Scratch::new("ok");
        let dest = scratch.0.join("Note.md");
        let task = cx.foreground_executor().spawn(export_message(
            cx.background_executor.clone(),
            dest.clone(),
            "# Hello".into(),
        ));
        assert!(!dest.exists(), "write must not happen on the caller");
        cx.run_until_parked();
        assert_eq!(
            cx.foreground_executor().block_test(task),
            ("Exported".into(), StatusNoteKind::Brief)
        );
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "# Hello");
    }

    #[gpui::test]
    fn export_reports_write_errors(cx: &mut TestAppContext) {
        let scratch = Scratch::new("err");
        let dest = scratch.0.join("missing-dir").join("Note.md");
        let task = cx.foreground_executor().spawn(export_message(
            cx.background_executor.clone(),
            dest,
            "x".into(),
        ));
        cx.run_until_parked();
        let (msg, kind) = cx.foreground_executor().block_test(task);
        assert_eq!(kind, StatusNoteKind::Error);
        assert!(msg.starts_with("Export failed: "), "{msg}");
    }
}
