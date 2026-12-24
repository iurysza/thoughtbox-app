#[cfg(test)]
mod tests {
    use super::super::*;

    /// A fresh directory under this repo's `target/`, removed afterwards.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let base = option_env!("CARGO_MANIFEST_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| std::env::current_dir().unwrap());
            let dir = base.join("target").join("storage-tests").join(format!(
                "{name}-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("docs")).unwrap();
            Scratch(dir)
        }

        fn root(&self) -> PathBuf {
            self.0.join("state")
        }

        fn doc(&self, name: &str) -> PathBuf {
            self.0.join("docs").join(name)
        }

        fn drafts(&self) -> Vec<PathBuf> {
            let mut files: Vec<_> = match fs::read_dir(self.root().join(DRAFTS_DIR)) {
                Ok(entries) => entries.map(|e| e.unwrap().path()).collect(),
                Err(_) => Vec::new(),
            };
            files.sort();
            files
        }

        fn stray_temps(&self) -> Vec<PathBuf> {
            let mut found = Vec::new();
            for dir in [self.0.join("docs"), self.root().join(DRAFTS_DIR)] {
                if let Ok(entries) = fs::read_dir(dir) {
                    for e in entries {
                        let path = e.unwrap().path();
                        if path.to_string_lossy().ends_with(".tmp") {
                            found.push(path);
                        }
                    }
                }
            }
            found
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn open(s: &Scratch, path: Option<PathBuf>) -> (Storage, Option<String>) {
        Storage::open(path, s.root()).unwrap()
    }

    fn refusal(result: io::Result<()>) -> SaveRefusal {
        SaveRefusal::of(&result.unwrap_err()).expect("a save refusal")
    }

    #[test]
    fn a_draft_lock_excludes_other_holders_until_dropped() {
        let dir = std::env::temp_dir().join(format!("tbx-draft-lock-{}", std::process::id()));
        let draft = dir.join("untitled-1.draft");
        let held = lock_draft(&draft).unwrap();
        assert!(held.is_some());
        assert!(lock_draft(&draft).unwrap().is_none());
        assert!(lock_draft(&dir.join("untitled-2.draft")).unwrap().is_some());
        drop(held);
        assert!(lock_draft(&draft).unwrap().is_some());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn opens_and_saves_an_existing_file() {
        let s = Scratch::new("existing");
        let doc = s.doc("a.md");
        fs::write(&doc, "# Hello\n").unwrap();
        let (mut store, text) = open(&s, Some(doc.clone()));
        assert_eq!(text.as_deref(), Some("# Hello\n"));
        store.save("# Hello\n\nMore.").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "# Hello\n\nMore.");
        store.save("Again").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "Again");
        assert!(s.drafts().is_empty());
        assert!(s.stray_temps().is_empty());
    }

    #[test]
    fn creates_a_new_named_file() {
        let s = Scratch::new("new");
        let doc = s.doc("new.md");
        let (mut store, text) = open(&s, Some(doc.clone()));
        assert_eq!(text, None);
        store.save("fresh").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "fresh");
        assert_eq!(store.path(), Some(doc.as_path()));
    }

    #[test]
    fn recovers_a_named_draft_after_a_crash() {
        let s = Scratch::new("named-recover");
        let doc = s.doc("a.md");
        fs::write(&doc, "saved").unwrap();
        let (mut store, _) = open(&s, Some(doc.clone()));
        store.draft("saved plus edits").unwrap();
        assert!(store.draft_path().exists());
        drop(store);

        let (mut store, text) = open(&s, Some(doc.clone()));
        assert_eq!(text.as_deref(), Some("saved plus edits"));
        assert_eq!(fs::read_to_string(&doc).unwrap(), "saved");
        store.save("saved plus edits").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "saved plus edits");
        assert!(s.drafts().is_empty());
    }

    #[test]
    fn discards_a_draft_that_matches_the_disk() {
        let s = Scratch::new("named-match");
        let doc = s.doc("a.md");
        fs::write(&doc, "one").unwrap();
        let (mut store, _) = open(&s, Some(doc.clone()));
        store.draft("two").unwrap();
        drop(store);
        fs::write(&doc, "two").unwrap();
        let (_store, text) = open(&s, Some(doc));
        assert_eq!(text.as_deref(), Some("two"));
        assert!(s.drafts().is_empty());
    }

    #[test]
    fn a_draft_equal_to_the_disk_is_removed() {
        let s = Scratch::new("named-undo");
        let doc = s.doc("a.md");
        fs::write(&doc, "base").unwrap();
        let (mut store, _) = open(&s, Some(doc));
        store.draft("edited").unwrap();
        assert_eq!(s.drafts().len(), 1);
        store.draft("base").unwrap();
        assert!(s.drafts().is_empty());
    }

    #[test]
    fn refuses_to_overwrite_an_externally_changed_file() {
        let s = Scratch::new("conflict");
        let doc = s.doc("a.md");
        fs::write(&doc, "mine").unwrap();
        let (mut store, _) = open(&s, Some(doc.clone()));
        fs::write(&doc, "theirs").unwrap();

        assert_eq!(refusal(store.save("mine, edited")), SaveRefusal::Changed);
        assert_eq!(fs::read_to_string(&doc).unwrap(), "theirs");
        assert_eq!(s.drafts().len(), 1);
        drop(store);

        // The recovered draft remembers what the disk held when it was kept.
        let (mut store, text) = open(&s, Some(doc.clone()));
        assert_eq!(text.as_deref(), Some("mine, edited"));
        assert_eq!(refusal(store.save("mine, edited")), SaveRefusal::Changed);
        assert_eq!(fs::read_to_string(&doc).unwrap(), "theirs");

        store.save_replacing("mine, edited").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "mine, edited");
        assert!(s.drafts().is_empty());
        store.save("later").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "later");
    }

    #[test]
    fn refuses_to_recreate_a_deleted_file() {
        let s = Scratch::new("missing");
        let doc = s.doc("a.md");
        fs::write(&doc, "here").unwrap();
        let (mut store, _) = open(&s, Some(doc.clone()));
        fs::remove_file(&doc).unwrap();
        let error = store.save("edits").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(SaveRefusal::of(&error), Some(SaveRefusal::Missing));
        assert!(!doc.exists());
        drop(store);
        let (_store, text) = open(&s, Some(doc));
        assert_eq!(text.as_deref(), Some("edits"));
    }

    #[test]
    fn refuses_a_file_created_by_someone_else() {
        let s = Scratch::new("appeared");
        let doc = s.doc("a.md");
        let (mut store, _) = open(&s, Some(doc.clone()));
        fs::write(&doc, "theirs").unwrap();
        assert_eq!(refusal(store.save("mine")), SaveRefusal::Changed);
        assert_eq!(fs::read_to_string(&doc).unwrap(), "theirs");
    }

    #[test]
    fn leaves_read_only_files_alone() {
        let s = Scratch::new("readonly");
        let doc = s.doc("a.md");
        fs::write(&doc, "locked").unwrap();
        let mut perms = fs::metadata(&doc).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&doc, perms.clone()).unwrap();

        let (mut store, _) = open(&s, Some(doc.clone()));
        assert_eq!(refusal(store.save("changed")), SaveRefusal::ReadOnly);
        assert_eq!(
            refusal(store.save_replacing("changed")),
            SaveRefusal::ReadOnly
        );
        assert_eq!(fs::read_to_string(&doc).unwrap(), "locked");
        assert_eq!(s.drafts().len(), 1);

        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        fs::set_permissions(&doc, perms).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn keeps_permissions_and_symlinks() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let s = Scratch::new("links");
        let real = s.doc("real.md");
        let link = s.doc("link.md");
        fs::write(&real, "before").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
        symlink(&real, &link).unwrap();

        let (mut store, text) = open(&s, Some(link.clone()));
        assert_eq!(text.as_deref(), Some("before"));
        store.save("after").unwrap();

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&real).unwrap(), "after");
        assert_eq!(
            fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert!(s.stray_temps().is_empty());
    }

    #[test]
    fn recovers_an_untitled_draft() {
        let s = Scratch::new("untitled");
        let (mut store, text) = open(&s, None);
        assert_eq!(text, None);
        assert_eq!(store.path(), None);
        store.draft("a thought").unwrap();
        drop(store);

        let (_store, text) = open(&s, None);
        assert_eq!(text.as_deref(), Some("a thought"));
    }

    #[test]
    fn untitled_drafts_go_to_one_window_each() {
        let s = Scratch::new("untitled-claim");
        let (mut first, _) = open(&s, None);
        first.draft("first").unwrap();
        let (mut second, _) = open(&s, None);
        second.draft("second").unwrap();
        drop(first);
        drop(second);

        let (_a, a) = open(&s, None);
        let (_b, b) = open(&s, None);
        let (_c, c) = open(&s, None);
        let mut got = [a.unwrap(), b.unwrap()];
        got.sort();
        assert_eq!(got, ["first".to_owned(), "second".to_owned()]);
        assert_eq!(c, None);
    }

    #[test]
    fn blank_untitled_drafts_are_dropped() {
        let s = Scratch::new("untitled-blank");
        let (mut store, _) = open(&s, None);
        store.draft("words").unwrap();
        assert_eq!(s.drafts().len(), 1);
        store.draft("  \n").unwrap();
        assert!(s.drafts().is_empty());
        drop(store);

        let blank = Record {
            key: None,
            base: None,
            text: "\n\t ".to_owned(),
        };
        fs::write(
            s.root().join(DRAFTS_DIR).join("untitled-0.draft"),
            blank.encode(),
        )
        .unwrap();
        let (_store, text) = open(&s, None);
        assert_eq!(text, None);
        assert!(s.drafts().is_empty());
    }

    #[test]
    fn untitled_save_keeps_a_draft_until_save_as() {
        let s = Scratch::new("save-as");
        let (mut store, _) = open(&s, None);
        let error = store.save("draft text").unwrap_err();
        assert_eq!(SaveRefusal::of(&error), Some(SaveRefusal::Untitled));
        assert_eq!(s.drafts().len(), 1);

        let doc = s.doc("chosen.md");
        store.save_as(doc.clone(), "draft text").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "draft text");
        assert!(s.drafts().is_empty());
        assert_eq!(store.path(), Some(doc.as_path()));

        store.save("more").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "more");
        drop(store);
        let (_store, text) = open(&s, None);
        assert_eq!(text, None, "the untitled draft no longer exists");
    }

    #[test]
    fn ignores_unreadable_draft_files() {
        let s = Scratch::new("corrupt");
        let drafts = s.root().join(DRAFTS_DIR);
        fs::create_dir_all(&drafts).unwrap();
        fs::write(drafts.join("untitled-bad.draft"), "not a draft").unwrap();
        let doc = s.doc("a.md");
        fs::write(&doc, "disk").unwrap();
        let key = path_key(&std::path::absolute(&doc).unwrap());
        fs::write(
            drafts.join(format!("file-{:016x}.draft", fnv(key.as_bytes()))),
            [0xff, 0xfe],
        )
        .unwrap();

        let (_u, text) = open(&s, None);
        assert_eq!(text, None);
        let (mut store, text) = open(&s, Some(doc.clone()));
        assert_eq!(text.as_deref(), Some("disk"));
        store.draft("edit").unwrap();
        assert_ne!(
            store.draft_path(),
            drafts.join(format!("file-{:016x}.draft", fnv(key.as_bytes())))
        );
        drop(store);
        let (_store, text) = open(&s, Some(doc));
        assert_eq!(text.as_deref(), Some("edit"));
    }

    #[test]
    fn records_round_trip() {
        let named = Record {
            key: Some("2f61".to_owned()),
            base: Some(Disk::Content(7)),
            text: "a\n\nb\n".to_owned(),
        };
        let absent = Record {
            key: Some("2f62".to_owned()),
            base: Some(Disk::Absent),
            text: String::new(),
        };
        let untitled = Record {
            key: None,
            base: None,
            text: "path x\nbase y\n".to_owned(),
        };
        for record in [named, absent, untitled] {
            assert_eq!(Record::decode(record.encode().into_bytes()), Some(record));
        }
    }

    #[test]
    fn background_draft_target_aborts_when_superseded_by_save() {
        let s = Scratch::new("bg-draft-stale");
        let doc = s.doc("note.md");
        fs::write(&doc, "v0").unwrap();
        let (mut store, _) = open(&s, Some(doc.clone()));

        let stale = store.draft_target();
        assert!(stale.is_current());
        // Explicit save supersedes any in-flight background draft target.
        store.save("v1").unwrap();
        assert!(!stale.is_current());
        assert!(!stale.write_draft_if_current("stale v0.5").unwrap());
        assert!(
            s.drafts().is_empty(),
            "stale background draft must not resurrect a draft file after save"
        );

        // Fresh target after edit writes cleanly and recovers on reopen.
        let fresh = store.draft_target();
        assert!(fresh.write_draft_if_current("v2 draft").unwrap());
        assert!(store.draft_path().exists());
        drop(store);

        let (_reopened, text) = open(&s, Some(doc));
        assert_eq!(text.as_deref(), Some("v2 draft"));
    }

    /// Finder's tag list as Finder writes it: a binary property list holding an
    /// array of `name\ncolour` strings (short ASCII only, which is all tests need).
    #[cfg(target_os = "macos")]
    fn finder_tags_plist(tags: &[&str]) -> Vec<u8> {
        assert!(tags.len() < 15 && tags.iter().all(|t| t.is_ascii() && t.len() < 15));
        let mut out = b"bplist00".to_vec();
        let mut offsets = vec![out.len()];
        out.push(0xA0 | tags.len() as u8);
        out.extend((1..=tags.len()).map(|r| r as u8));
        for tag in tags {
            offsets.push(out.len());
            out.push(0x50 | tag.len() as u8);
            out.extend_from_slice(tag.as_bytes());
        }
        let table = out.len();
        out.extend(offsets.iter().map(|&o| u8::try_from(o).unwrap()));
        out.extend_from_slice(&[0, 0, 0, 0, 0, 0, 1, 1]);
        out.extend_from_slice(&(offsets.len() as u64).to_be_bytes());
        out.extend_from_slice(&0u64.to_be_bytes());
        out.extend_from_slice(&(table as u64).to_be_bytes());
        out
    }

    #[cfg(target_os = "macos")]
    fn attribute(path: &Path, name: &str) -> Option<Vec<u8>> {
        extended_attributes(path)
            .unwrap()
            .into_iter()
            .find_map(|(n, v)| (n == name).then_some(v))
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn keeps_finder_tags_and_custom_attributes_across_saves() {
        let s = Scratch::new("xattrs");
        let doc = s.doc("tagged.md");
        fs::write(&doc, "before").unwrap();
        let tags = finder_tags_plist(&["Red\n6", "Work"]);
        let big: Vec<u8> = (0..20_000u32).map(|i| (i % 251) as u8).collect();
        set_extended_attribute(&doc, FINDER_TAGS, &tags).unwrap();
        set_extended_attribute(&doc, "com.thoughtbox.test", b"kept").unwrap();
        set_extended_attribute(&doc, "com.thoughtbox.big", &big).unwrap();
        set_extended_attribute(&doc, "com.thoughtbox.empty", b"").unwrap();

        let (mut store, _) = open(&s, Some(doc.clone()));
        store.save("after").unwrap();
        store.save("after again").unwrap();

        assert_eq!(fs::read_to_string(&doc).unwrap(), "after again");
        assert_eq!(attribute(&doc, FINDER_TAGS), Some(tags));
        assert_eq!(
            attribute(&doc, "com.thoughtbox.test").as_deref(),
            Some(&b"kept"[..])
        );
        assert_eq!(attribute(&doc, "com.thoughtbox.big"), Some(big));
        assert_eq!(attribute(&doc, "com.thoughtbox.empty"), Some(Vec::new()));
        assert!(s.stray_temps().is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn keeps_attributes_through_a_symlink_and_a_confirmed_replace() {
        use std::os::unix::fs::symlink;
        let s = Scratch::new("xattr-links");
        let real = s.doc("real.md");
        let link = s.doc("link.md");
        fs::write(&real, "one").unwrap();
        symlink(&real, &link).unwrap();
        let tags = finder_tags_plist(&["Blue\n4"]);
        set_extended_attribute(&real, FINDER_TAGS, &tags).unwrap();

        let (mut store, _) = open(&s, Some(link.clone()));
        fs::write(&real, "changed elsewhere").unwrap();
        assert_eq!(refusal(store.save("two")), SaveRefusal::Changed);
        assert_eq!(attribute(&real, FINDER_TAGS), Some(tags.clone()));
        store.save_replacing("two").unwrap();

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&real).unwrap(), "two");
        assert_eq!(attribute(&real, FINDER_TAGS), Some(tags));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn saves_files_without_attributes_and_new_files() {
        let s = Scratch::new("xattr-none");
        let plain = s.doc("plain.md");
        fs::write(&plain, "x").unwrap();
        let (mut store, _) = open(&s, Some(plain.clone()));
        store.save("y").unwrap();
        assert!(attribute(&plain, "com.thoughtbox.test").is_none());

        let fresh = s.doc("fresh.md");
        let (mut store, _) = open(&s, Some(fresh.clone()));
        store.save("new").unwrap();
        assert_eq!(fs::read_to_string(&fresh).unwrap(), "new");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn rejects_names_with_nul_bytes() {
        let s = Scratch::new("xattr-nul");
        let doc = s.doc("a.md");
        fs::write(&doc, "x").unwrap();
        let error = set_extended_attribute(&doc, "bad\0name", b"v").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(extended_attributes(&s.doc("missing.md")).is_err());
    }

    #[test]
    fn migrate_legacy_support_dir_copies_prefs_keys_and_drafts_losslessly() {
        let s = Scratch::new("migrate-lossless");
        let legacy = s.root().join("Thoughtbox RS");
        let target = s.root().join("Thoughtbox");
        fs::create_dir_all(legacy.join("Drafts")).unwrap();
        fs::write(legacy.join("prefs.json"), "{\"theme\":\"write-on\"}").unwrap();
        fs::write(legacy.join("keybindings.json"), "{\"keys\":{}}").unwrap();
        fs::write(
            legacy.join("Drafts/untitled-1.draft"),
            "thoughtbox-draft 1\n\nhello",
        )
        .unwrap();
        fs::write(legacy.join("control.sock.lock"), "pid").unwrap();
        #[cfg(unix)]
        {
            let _sock = std::os::unix::net::UnixListener::bind(legacy.join("control.sock"));
        }

        let outcome = migrate_legacy_support_dir(&legacy, &target).unwrap();
        assert_eq!(outcome, MigrationOutcome::Migrated { files_copied: 3 });
        assert_eq!(
            fs::read_to_string(target.join("prefs.json")).unwrap(),
            "{\"theme\":\"write-on\"}"
        );
        assert_eq!(
            fs::read_to_string(target.join("keybindings.json")).unwrap(),
            "{\"keys\":{}}"
        );
        assert_eq!(
            fs::read_to_string(target.join("Drafts/untitled-1.draft")).unwrap(),
            "thoughtbox-draft 1\n\nhello"
        );
        // Transient runtime files are never copied.
        assert!(!target.join("control.sock").exists());
        assert!(!target.join("control.sock.lock").exists());
        // Legacy directory remains untouched as a safety net.
        assert!(legacy.join("prefs.json").is_file());
        assert!(legacy.join("Drafts/untitled-1.draft").is_file());

        // Subsequent runs are idempotent and never overwrite newer target edits.
        fs::write(target.join("prefs.json"), "{\"theme\":\"thoughtbox\"}").unwrap();
        let second = migrate_legacy_support_dir(&legacy, &target).unwrap();
        assert_eq!(second, MigrationOutcome::AlreadyPopulated);
        assert_eq!(
            fs::read_to_string(target.join("prefs.json")).unwrap(),
            "{\"theme\":\"thoughtbox\"}"
        );
    }

    #[test]
    fn migrate_legacy_support_dir_handles_missing_legacy_and_empty_target() {
        let s = Scratch::new("migrate-edge");
        let missing = s.root().join("NoLegacy");
        let target = s.root().join("Thoughtbox");
        assert_eq!(
            migrate_legacy_support_dir(&missing, &target).unwrap(),
            MigrationOutcome::NoLegacyDir
        );

        // Even if the target dir already exists empty (e.g. created for a socket),
        // migration still copies legacy drafts when no user data is present yet.
        let legacy = s.root().join("Thoughtbox RS");
        fs::create_dir_all(legacy.join("Drafts")).unwrap();
        fs::create_dir_all(&target).unwrap();
        fs::write(legacy.join("Drafts/untitled-2.draft"), "saved draft").unwrap();
        assert_eq!(
            migrate_legacy_support_dir(&legacy, &target).unwrap(),
            MigrationOutcome::Migrated { files_copied: 1 }
        );
        assert_eq!(
            fs::read_to_string(target.join("Drafts/untitled-2.draft")).unwrap(),
            "saved draft"
        );
    }
}
