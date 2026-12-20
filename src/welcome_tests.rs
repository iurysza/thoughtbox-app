#[cfg(test)]
mod tests {
    use editor::{BlockKind, Editor, Scope, format};

    const WELCOME: &str = include_str!("welcome.md");

    #[test]
    fn welcome_tour_decodes_cleanly_with_expected_interactive_state() {
        // 1. Parse without reattach drift or warnings.
        let parsed = format::parse(WELCOME);
        assert_eq!(
            parsed.note, None,
            "welcome.md should decode without reattach drift or warnings"
        );

        let doc = Editor::decode(WELCOME);

        // 2. Five pre-seeded alternative groups, all active at index 0.
        let alts = doc.alternatives();
        assert_eq!(alts.len(), 5, "expected 5 alternative groups in welcome.md");
        assert!(
            alts.iter().all(|g| g.active == 0),
            "all alternative groups must start at active index 0"
        );

        let group_of = |id: &str| {
            doc.groups()
                .get(id)
                .unwrap_or_else(|| panic!("missing alternative group {id}"))
        };
        let title = group_of("t1tle01");
        assert_eq!(title.scope, Scope::Sentence);
        assert_eq!(
            title.variants,
            vec![
                "Write it more than one way",
                "Say it more than one way",
                "Keep every version",
            ]
        );

        let keeps = group_of("k33ps01");
        assert_eq!(keeps.scope, Scope::Word);
        assert_eq!(keeps.variants, vec!["keeps", "remembers", "holds on to"]);

        let workbench = group_of("wb3nch1");
        assert_eq!(workbench.scope, Scope::Word);
        assert_eq!(workbench.variants, vec!["workbench", "easel", "sketchpad"]);
        assert!(!workbench.is_ai(0));
        assert!(workbench.is_ai(1), "easel must be marked AI-generated");
        assert!(!workbench.is_ai(2));

        let ghost_para = group_of("gh0stpa");
        assert_eq!(ghost_para.scope, Scope::Paragraph);
        assert_eq!(ghost_para.variants.len(), 3);
        assert!(ghost_para.variants[0].starts_with("Not sure a line belongs?"));
        assert!(ghost_para.variants[0].ends_with("You decide what actually goes."));

        let voice = group_of("n3v3rrw");
        assert_eq!(voice.scope, Scope::Sentence);
        assert_eq!(
            voice.variants,
            vec![
                "It never rewrites your voice.",
                "It never changes a word.",
                "The words stay yours.",
            ]
        );

        // 3. Exactly 1 ghosted span ("You decide what actually goes.") inside paragraph 3.
        let ghost_runs: Vec<(usize, String)> = doc
            .blocks()
            .iter()
            .enumerate()
            .flat_map(|(bi, b)| {
                b.runs
                    .iter()
                    .filter(|r| r.ghost)
                    .map(move |r| (bi, r.text.clone()))
            })
            .collect();
        assert_eq!(ghost_runs.len(), 1, "expected exactly 1 ghosted span");
        assert_eq!(ghost_runs[0].1, "You decide what actually goes.");
        assert_eq!(
            doc.blocks()[ghost_runs[0].0].vid.as_deref(),
            Some("gh0stpa"),
            "ghosted span must live inside the gh0stpa paragraph"
        );

        // Export drops the ghosted sentence automatically.
        let exported = format::plain_text(doc.blocks(), true, true, true);
        assert!(!exported.contains("You decide what actually goes."));

        // 4. Exactly 6 unchecked native checkboxes under `## Try it right here`.
        let tasks: Vec<bool> = doc
            .blocks()
            .iter()
            .filter_map(|b| match b.kind {
                BlockKind::Task(checked) => Some(checked),
                _ => None,
            })
            .collect();
        assert_eq!(tasks, vec![false; 6], "expected 6 unchecked Task blocks");

        // 5. Non-empty Overflow drawer with the pull-in spare line.
        assert!(!doc.overflow().trim().is_empty());
        assert!(doc.overflow().contains("Spare lines wait here."));
        assert!(
            doc.overflow()
                .contains("Every sentence is a choice you made once and can make again.")
        );

        // 6. Zero "Lab" mentions and zero em dashes anywhere in prose or metadata.
        assert!(
            !WELCOME.contains("Lab"),
            "welcome.md must use Lens, not Lab"
        );
        assert!(
            !WELCOME.contains('—'),
            "welcome.md must contain no em dashes"
        );

        // 7. Lossless canonical round-trip through Editor::encode.
        assert_eq!(
            doc.encode(),
            WELCOME,
            "welcome.md must round-trip byte-for-byte through Editor::decode -> Editor::encode"
        );
    }

    #[test]
    fn welcome_tour_paragraph_variant_switching_and_undo_work_cleanly() {
        let mut doc = Editor::decode(WELCOME);

        assert!(doc.activate("gh0stpa", 1));
        assert_eq!(doc.groups().get("gh0stpa").map(|g| g.active), Some(1));
        assert!(doc.text().contains("Unsure about a line?"));

        assert!(doc.activate("gh0stpa", 2));
        assert_eq!(doc.groups().get("gh0stpa").map(|g| g.active), Some(2));
        assert!(doc.text().contains("If a line might not belong,"));

        assert!(doc.activate("gh0stpa", 0));
        assert_eq!(doc.groups().get("gh0stpa").map(|g| g.active), Some(0));
        assert!(doc.text().contains("Not sure a line belongs?"));

        // Undo from initial switch restores the ghosted span cleanly.
        let mut fresh = Editor::decode(WELCOME);
        assert!(fresh.activate("gh0stpa", 1));
        assert!(fresh.undo());
        let has_ghost = fresh
            .blocks()
            .iter()
            .flat_map(|b| b.runs.iter())
            .any(|r| r.ghost && r.text == "You decide what actually goes.");
        assert!(
            has_ghost,
            "undoing switch away from gh0stpa variant 0 should restore the ghosted sentence"
        );
    }

    #[test]
    fn welcome_tour_shortcuts_match_default_commands() {
        use crate::design::keycap::format_chord;
        use crate::prefs::command_def;

        let expected = [
            ("alternatives.next", "⌥]"),
            ("alternatives.previous", "⌥["),
            ("alternatives", "⇧⌘A"),
            ("ai-alternatives", "⇧⌘G"),
            ("ghost", "⌘/"),
            ("stash", "⇧⌘X"),
            ("overflow", "⇧⌘D"),
            ("use", "⌘↩"),
            ("lab", "⌘K"),
            ("review", "⇧⌘C"),
            ("task.toggle", "⇧⌘L"),
            ("format.markdown", "⌥⇧F"),
            ("palette", "⌘P"),
            ("settings", "⌘,"),
            ("source", "⇧⌘E"),
        ];

        for (cmd, keycap) in expected {
            let def = command_def(cmd).unwrap_or_else(|| panic!("unknown command {cmd}"));
            let formatted = format_chord(def.keys[0]);
            assert_eq!(
                formatted, keycap,
                "DEFAULT_COMMANDS shortcut for {cmd} changed"
            );
            let needle = if keycap == "⌘↩" { "⌘↵" } else { keycap };
            assert!(
                WELCOME.contains(needle),
                "welcome.md should mention {needle} for {cmd}"
            );
        }
    }
}
