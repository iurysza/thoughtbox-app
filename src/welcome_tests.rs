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
                "A workbench for your ideas",
                "A space to build your ideas",
                "Where your ideas take form",
            ]
        );
        assert!(
            !alts.iter().any(|a| {
                let g = group_of(&a.id);
                g.scope == Scope::Word && g.variants.iter().any(|v| v == "workbench")
            }),
            "welcome.md must not carry a word-level group on workbench"
        );
        assert!(
            doc.text()
                .contains("Click the tiny word count in the top-left corner"),
            "paragraph 2 must say 'Click the tiny word count'"
        );
        assert!(
            WELCOME.contains(
                "Easily export your writing considering the final version of the text with the export feature (`⇧⌘E` to export or share)."
            ),
            "closing line must match Iury's updated copy verbatim"
        );

        let experiment = group_of("exp3r01");
        assert_eq!(experiment.scope, Scope::Word);
        assert_eq!(experiment.variants, vec!["experiment", "play", "tinker"]);

        let swap = group_of("sw4p001");
        assert_eq!(swap.scope, Scope::Word);
        assert_eq!(swap.variants, vec!["swap", "switch", "flip"]);
        assert!(!swap.is_ai(0));
        assert!(swap.is_ai(1), "switch must be marked AI-generated");
        assert!(!swap.is_ai(2));

        let ghost_para = group_of("gh0stpa");
        assert_eq!(ghost_para.scope, Scope::Paragraph);
        assert_eq!(ghost_para.variants.len(), 3);
        assert!(ghost_para.variants[0].starts_with("Not sure a line belongs?"));
        for (i, variant) in ghost_para.variants.iter().enumerate() {
            assert!(
                variant.ends_with("This sentence is ghosted."),
                "gh0stpa variant {i} should end with the ghosted demo sentence"
            );
            assert!(
                !variant.contains("You decide what actually goes."),
                "gh0stpa variant {i} must not retain the removed sentence"
            );
        }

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

        // 3. Exactly 1 ghosted span ("This sentence is ghosted.") inside paragraph 3.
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
        assert_eq!(ghost_runs[0].1, "This sentence is ghosted.");
        assert_eq!(
            doc.blocks()[ghost_runs[0].0].vid.as_deref(),
            Some("gh0stpa"),
            "ghosted span must live inside the gh0stpa paragraph"
        );
        assert!(
            !WELCOME.contains("You decide what actually goes."),
            "welcome.md must not retain the removed sentence"
        );

        // Export drops the ghosted sentence automatically.
        let exported = format::plain_text(doc.blocks(), true, true, true);
        assert!(!exported.contains("This sentence is ghosted."));

        // 4. Exactly 7 unchecked native checkboxes under `## Try it right here`.
        let tasks: Vec<bool> = doc
            .blocks()
            .iter()
            .filter_map(|b| match b.kind {
                BlockKind::Task(checked) => Some(checked),
                _ => None,
            })
            .collect();
        assert_eq!(tasks, vec![false; 7], "expected 7 unchecked Task blocks");

        // 5. Non-empty Overflow drawer with the pull-in spare line.
        assert!(!doc.overflow().trim().is_empty());
        assert!(doc.overflow().contains("Spare lines wait here."));
        assert!(
            doc.overflow()
                .contains("Every sentence is a choice you made once and can make again.")
        );

        // 6. Zero "Lab" or "Premium" mentions and zero em dashes anywhere in prose or metadata.
        assert!(
            !WELCOME.contains("Lab"),
            "welcome.md must use Lens, not Lab"
        );
        assert!(
            !WELCOME.contains("Premium"),
            "welcome.md must not contain the word Premium"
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
    fn welcome_tour_title_cycles_through_all_three_variants_and_round_trips() {
        let mut doc = Editor::decode(WELCOME);

        let title_span = doc
            .spans()
            .into_iter()
            .find(|s| s.group.as_deref() == Some("t1tle01"))
            .expect("expected t1tle01 span in welcome.md");
        assert_eq!(
            &doc.text()[title_span.range.clone()],
            "A workbench for your ideas"
        );
        doc.select(title_span.range);

        assert!(doc.cycle(1));
        assert_eq!(doc.groups().get("t1tle01").map(|g| g.active), Some(1));
        assert!(doc.text().contains("A space to build your ideas"));
        assert!(!doc.text().contains("A workbench for your ideas"));
        assert!(doc.encode().contains("# A space to build your ideas"));

        assert!(doc.cycle(1));
        assert_eq!(doc.groups().get("t1tle01").map(|g| g.active), Some(2));
        assert!(doc.text().contains("Where your ideas take form"));
        assert!(!doc.text().contains("A space to build your ideas"));
        assert!(doc.encode().contains("# Where your ideas take form"));

        assert!(doc.cycle(1));
        assert_eq!(doc.groups().get("t1tle01").map(|g| g.active), Some(0));
        assert!(doc.text().contains("A workbench for your ideas"));
        assert!(!doc.text().contains("Where your ideas take form"));
        assert!(doc.encode().contains("# A workbench for your ideas"));

        // Lossless decode/encode round-trip back to the canonical welcome.md payload.
        let encoded = doc.encode();
        assert_eq!(encoded, WELCOME);
        let redecoded = Editor::decode(&encoded);
        assert_eq!(redecoded.encode(), WELCOME);
    }

    #[test]
    fn welcome_tour_word_cycling_and_ghost_revive_work_cleanly() {
        let mut doc = Editor::decode(WELCOME);

        // Cycle alternatives on both new word groups in paragraph 1 using selection + cycle().
        let exp_span = doc
            .spans()
            .into_iter()
            .find(|s| s.group.as_deref() == Some("exp3r01"))
            .expect("expected exp3r01 span in welcome.md");
        doc.select(exp_span.range);
        assert!(doc.cycle(1));
        assert!(
            doc.text()
                .contains("Thoughtbox lets you play with multiple")
        );
        assert!(doc.cycle(1));
        assert!(
            doc.text()
                .contains("Thoughtbox lets you tinker with multiple")
        );
        assert!(doc.cycle(1));
        assert!(
            doc.text()
                .contains("Thoughtbox lets you experiment with multiple")
        );

        let swap_span = doc
            .spans()
            .into_iter()
            .find(|s| s.group.as_deref() == Some("sw4p001"))
            .expect("expected sw4p001 span in welcome.md");
        doc.select(swap_span.range);
        assert!(doc.cycle(1));
        assert!(doc.text().contains("switch between them"));
        assert!(doc.cycle(1));
        assert!(doc.text().contains("flip between them"));
        assert!(doc.cycle(1));
        assert!(doc.text().contains("swap between them"));

        // Select the ghosted sentence in paragraph 3 and revive it (Cmd+/).
        let ghost_span = doc
            .spans()
            .into_iter()
            .find(|s| s.ghost)
            .expect("expected a ghosted span in welcome.md");
        assert_eq!(
            &doc.text()[ghost_span.range.clone()],
            "This sentence is ghosted."
        );
        doc.select(ghost_span.range);
        assert!(doc.toggle_ghost());
        assert!(
            !doc.spans().iter().any(|s| s.ghost),
            "reviving the ghosted sentence should clear its ghost state"
        );
        let exported = format::plain_text(doc.blocks(), true, true, true);
        assert!(
            exported.contains("This sentence is ghosted."),
            "revived sentence should appear in exported text"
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
            .any(|r| r.ghost && r.text == "This sentence is ghosted.");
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
