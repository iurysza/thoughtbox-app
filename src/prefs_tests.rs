#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    fn defaults_match_the_user_guide() {
        let p = Prefs::default();
        assert_eq!(DEFAULT_FONT, "Paper Mono");
        assert_eq!(crate::chrome::MONO_FONT, "Paper Mono");
        assert_eq!(p.font, "Paper Mono");
        assert_eq!(p.font_size, 20.0);
        assert_eq!(p.width, 780.0);
        assert_eq!(p.ui_scale, 1.0);
        assert_eq!(p.sidebar_width, 280.0);
        assert_eq!(p.theme, "thoughtbox");
        assert_eq!(p.colors(), (0x050a1c, 0xf5d1c0, 0x817cd4));
        assert_eq!(p.line_height(), 36.0);
        assert!(p.translucent);
        assert!(!p.vim_mode && !p.highlight_current_line && !p.blink_caret && !p.spell_check);
    }

    #[test]
    fn highlight_current_line_and_blink_caret_default_false_and_round_trip() {
        let legacy = Prefs::from_json("{}").unwrap();
        assert!(!legacy.highlight_current_line && !legacy.blink_caret);
        let p = Prefs {
            highlight_current_line: true,
            blink_caret: true,
            ..Default::default()
        };
        let back = Prefs::from_json(&p.to_json()).unwrap();
        assert!(back.highlight_current_line && back.blink_caret && back == p);
    }

    #[test]
    fn twelve_themes_five_light_seven_dark_with_unique_ids() {
        assert_eq!(THEMES.len(), 12);
        assert_eq!(
            THEMES.iter().filter(|t| t.kind == ThemeKind::Light).count(),
            5
        );
        let mut ids: Vec<_> = THEMES.iter().map(|t| t.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 12);
        for t in THEMES {
            assert!(
                t.id.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            );
            assert_eq!(t.license, "MIT");
        }
    }

    #[test]
    fn derived_colors_mix_from_the_ground() {
        let nord = theme_by_id("nord").colors();
        assert_eq!(nord.popover, 0x3b4252);
        // panel = bg + 3% of text
        assert_eq!(nord.panel, mix(0x2e3440, 0xd8dee9, 0.03));
        assert_eq!(nord.hover, 0x88c0d0);
        assert_eq!(nord.paragraph_bar, mix(0x2e3440, 0xd08770, 0.6));
        assert_eq!(theme_by_id("thoughtbox").colors().ring, 0x6c6879);
        assert_eq!(theme_by_id("write-on").id, "thoughtbox");
        assert_eq!(theme_by_id("write-on-light").id, "thoughtbox-light");
        assert_eq!(mix(0x000000, 0xffffff, 0.5), 0x808080);
    }

    #[test]
    fn next_theme_cycles_all_and_records_the_pick() {
        let mut p = Prefs::default();
        p.next_theme();
        assert_eq!(p.theme, "thoughtbox-light");
        assert_eq!(p.light_theme, "thoughtbox-light");
        assert_eq!(p.colors().0, 0xf6f1ea);
        for _ in 0..11 {
            p.next_theme();
        }
        assert_eq!(p.theme, "thoughtbox");
        p.theme = "gone".into();
        p.next_theme();
        assert_eq!(p.theme, "thoughtbox");
    }

    #[test]
    fn appearance_resolves_light_dark_and_system() {
        let mut p = Prefs::default();
        p.set_theme("nord");
        p.set_theme("gruvbox-light");
        p.set_appearance(Appearance::Dark, false);
        assert_eq!(p.theme, "nord");
        p.set_appearance(Appearance::Light, true);
        assert_eq!(p.theme, "gruvbox-light");
        p.set_appearance(Appearance::System, true);
        assert_eq!(p.theme, "nord");
        p.apply_system_look(false);
        assert_eq!(p.theme, "gruvbox-light");
    }

    #[test]
    fn next_font_cycles_curated_list() {
        assert_eq!(
            FONTS,
            &[
                "Paper Mono",
                "Geist Mono",
                "JetBrains Mono",
                "Newsreader",
                "Geist",
                "New York",
                "Charter",
            ]
        );
        let mut p = Prefs::default();
        p.next_font();
        assert_eq!(p.font, "Geist Mono");
        for _ in 0..6 {
            p.next_font();
        }
        assert_eq!(p.font, "Paper Mono");
        p.set_font("Comic Sans");
        assert_eq!(p.font, "Comic Sans");
        p.next_font();
        assert_eq!(p.font, "Paper Mono");
        p.set_font("  ");
        assert_eq!(p.font, DEFAULT_FONT);
        p.set_font("bad\u{7}name");
        assert_eq!(p.font, DEFAULT_FONT);
    }

    #[test]
    fn removed_legacy_fonts_fall_back_gracefully_to_default() {
        for legacy in [
            "IBM Plex Mono",
            "ibm plex mono",
            "SF Mono",
            "Iowan Old Style",
            "SF Pro",
            "Avenir Next",
        ] {
            let json = format!(r#"{{"font":"{legacy}"}}"#);
            let loaded = Prefs::from_json(&json).unwrap();
            assert_eq!(
                loaded.font, "Paper Mono",
                "legacy font {legacy:?} must migrate to Paper Mono"
            );
            assert_eq!(loaded.font, DEFAULT_FONT);
        }
        // Retained and custom system fonts survive prefs load untouched.
        let charter = Prefs::from_json(r#"{"font":"Charter"}"#).unwrap();
        assert_eq!(charter.font, "Charter");
        let custom = Prefs::from_json(r#"{"font":"Menlo"}"#).unwrap();
        assert_eq!(custom.font, "Menlo");
    }

    #[test]
    fn json_round_trips_and_sanitizes() {
        let mut p = Prefs::default();
        p.next_theme();
        p.next_font();
        p.vim_mode = true;
        p.keybindings.set("read", &["F5"]).unwrap();
        let back = Prefs::from_json(&p.to_json()).unwrap();
        assert_eq!(back, p);

        let odd = Prefs::from_json(
        r#"{"font_size":99,"width":800,"ui_scale":2,"theme":"nope","light_theme":"nord","translucent_strength":140,"extra":1}"#,
    )
    .unwrap();
        assert_eq!(odd.font_size, 40.0);
        assert_eq!(odd.width, 780.0);
        assert_eq!(odd.ui_scale, 1.18);
        assert_eq!(odd.theme, "thoughtbox");
        assert_eq!(odd.light_theme, "thoughtbox-light");
        assert_eq!(odd.translucent_strength, 100.0);
        let legacy =
            Prefs::from_json(r#"{"theme":"write-on-light","dark_theme":"write-on"}"#).unwrap();
        assert_eq!(
            (legacy.theme.as_str(), legacy.dark_theme.as_str()),
            ("thoughtbox-light", "thoughtbox")
        );
        assert_eq!(Prefs::from_json("{}").unwrap(), Prefs::default());
        assert!(Prefs::from_json("[]").is_err());
    }

    #[test]
    fn chords_have_one_spelling() {
        assert_eq!(parse_chord("ctrl+shift+r").unwrap(), "Ctrl+Shift+R");
        assert_eq!(parse_chord("Shift+Command+b").unwrap(), "Cmd+Shift+B");
        assert_eq!(parse_chord("Ctrl+?").unwrap(), "Ctrl+Shift+/");
        assert_eq!(parse_chord("Option+left").unwrap(), "Alt+Left");
        assert_eq!(parse_chord("enter").unwrap(), "Return");
        assert_eq!(parse_chord("f5").unwrap(), "F5");
        assert_eq!(parse_chord("Shift+g").unwrap(), "G");
        assert_eq!(parse_chord("$").unwrap(), "$");
        assert_eq!(parse_chord("Cmd++").unwrap(), "Cmd+Shift+=");
        assert_eq!(parse_chord("+").unwrap(), "+");
        assert!(parse_chord("Shift+$").is_err());
        assert!(parse_chord("Hyper+B").is_err());
        assert!(parse_chord("Ctrl+F13").is_err());
        assert!(parse_chord("").is_err());
        assert_eq!(parse_keys(" g  g ").unwrap(), "g g");
        assert_eq!(parse_keys("ctrl+x ctrl+s").unwrap(), "Ctrl+X Ctrl+S");
    }

    #[test]
    fn default_keys_resolve() {
        let k = Keybindings::default();
        assert_eq!(k.command_for("Cmd+Shift+R"), Some("read"));
        assert_eq!(k.command_for("cmd+b"), Some("bold"));
        assert_eq!(k.command_for("Cmd+K"), Some("lab"));
        assert_eq!(k.keys_for("bold"), vec!["Cmd+B"]);
        assert_eq!(k.command_for("Ctrl+B"), None);
        assert_eq!(k.command_for("Ctrl+F1"), None);
        // every default parses to itself
        for d in DEFAULT_COMMANDS {
            for key in d.keys {
                assert_eq!(parse_keys(key).unwrap(), *key, "{}", d.command);
            }
        }
    }

    #[test]
    fn strict_single_slot_defaults_and_zero_unscoped_collisions() {
        let mut seen: std::collections::BTreeMap<&str, Vec<&str>> =
            std::collections::BTreeMap::new();
        for def in DEFAULT_COMMANDS {
            assert!(
                def.keys.len() <= 1,
                "strict single-slot violated by {}: {:?}",
                def.command,
                def.keys
            );
            assert!(
                !matches!(def.command, "text.tab" | "text.tabBack"),
                "internal focus plumbing must not be in DEFAULT_COMMANDS: {}",
                def.command
            );
            for &key in def.keys {
                assert!(
                    !key.contains("Cmd+Alt+"),
                    "zero Cmd+Alt defaults allowed; found {} on {}",
                    key,
                    def.command
                );
                assert_eq!(
                    reserved_reason(key, def.command),
                    None,
                    "default {} for {} must not be reserved",
                    key,
                    def.command
                );
                let owners = seen.entry(key).or_default();
                for &other in owners.iter() {
                    assert!(
                        scopes_compatible(other, def.command),
                        "duplicate default chord {} shared by {} and {}",
                        key,
                        other,
                        def.command
                    );
                }
                owners.push(def.command);
            }
        }
    }

    #[test]
    fn cmd_shift_equals_normalizes_to_zoom_in_and_scoped_commands_resolve() {
        let mut k = Keybindings::default();
        assert_eq!(k.keys_for("view.fontLarger"), vec!["Cmd+="]);
        assert_eq!(k.command_for("Cmd+="), Some("view.fontLarger"));
        assert_eq!(k.command_for("Cmd+Shift+="), Some("view.fontLarger"));
        assert_eq!(k.command_for("Cmd++"), Some("view.fontLarger"));
        // Scoped Cmd+Return resolves cleanly in both Lab and Overflow without colliding.
        assert_eq!(k.command_for_scope("Cmd+Return", "lab"), Some("lab.apply"));
        assert_eq!(k.command_for_scope("Cmd+Return", "overflow"), Some("use"));
        // Rebinding view.fontLarger stops Cmd+Shift+= from matching it.
        k.set("view.fontLarger", &["F8"]).unwrap();
        assert_eq!(k.command_for("Cmd+Shift+="), None);
        assert_eq!(k.command_for("F8"), Some("view.fontLarger"));
    }

    #[test]
    fn phantom_system_reservations_pruned_and_real_macos_kept() {
        assert_eq!(reserved_reason("Cmd+;", "read"), None);
        assert_eq!(reserved_reason("Cmd+Shift+;", "read"), None);
        assert_eq!(reserved_reason("Ctrl+Cmd+F", "read"), None);
        assert_eq!(reserved_reason("Cmd+Shift+`", "codeblock"), None);
        assert!(reserved_reason("Cmd+H", "read").is_some());
        assert!(reserved_reason("Cmd+Alt+H", "read").is_some());
    }

    #[test]
    fn set_refuses_conflicts_reserved_and_typing_keys() {
        let mut k = Keybindings::default();
        assert_eq!(
            k.set("read", &["Cmd+K"]),
            Err(KeyError::Conflict {
                key: "Cmd+K".into(),
                owner: "lab".into()
            })
        );
        assert!(matches!(
            k.set("read", &["Cmd+C"]),
            Err(KeyError::Reserved(_))
        ));
        assert!(matches!(
            k.set("read", &["Cmd+Q"]),
            Err(KeyError::Reserved(_))
        ));
        assert!(matches!(k.set("read", &["r"]), Err(KeyError::Reserved(_))));
        assert!(matches!(
            k.set("read", &["Tab"]),
            Err(KeyError::Reserved(_))
        ));
        assert!(matches!(k.set("quit", &[]), Err(KeyError::MustKeepKey(_))));
        assert!(matches!(
            k.set("nope", &["F5"]),
            Err(KeyError::UnknownCommand(_))
        ));
        assert!(matches!(
            k.set("read", &["Ctrl+Hyper"]),
            Err(KeyError::BadChord(_))
        ));
        k.set("read", &["F5", "cmd+shift+r"]).unwrap();
        assert_eq!(k.command_for("F5"), Some("read"));
        assert_eq!(k.keys_for("read"), vec!["F5", "Cmd+Shift+R"]);
        k.set("source", &[]).unwrap();
        assert!(k.keys_for("source").is_empty());
        assert_eq!(k.command_for("Cmd+Shift+E"), None);
        k.reset("source");
        assert_eq!(k.command_for("Cmd+Shift+E"), Some("source"));
    }

    #[test]
    fn set_replacing_moves_the_key() {
        let mut k = Keybindings::default();
        k.set_replacing("read", &["Cmd+K"]).unwrap();
        assert_eq!(k.command_for("Cmd+K"), Some("read"));
        assert!(k.keys_for("lab").is_empty());
        k.set_replacing("palette", &["Cmd+B"]).unwrap();
        assert!(k.keys_for("bold").is_empty());
        assert_eq!(k.keys_for("palette"), vec!["Cmd+B"]);
        k.reset_all();
        assert_eq!(k, Keybindings::default());
    }

    #[test]
    fn keybindings_file_reads_with_comments_guards_and_ignores_legacy_modes() {
        let text = "\u{feff}// mine\n{\n  \"keys\": {\n    \"bold\": [\"Cmd+B\"], /* only cmd */\n    \"read\": \"F5\",\n    \"post\": [],\n    \"quit\": [],\n    \"lab\": [\"Cmd+W\"],\n    \"ghost\": [\"F5\"],\n    \"nope\": [\"F6\"],\n    \"save\": [\"Wat+S\"],\n  },\n  \"modes\": { \"normal\": { \"vim.wordForward\": [\"f\"] } },\n}\n";
        let (k, problems) = Keybindings::from_json(text);
        assert_eq!(k.keys_for("bold"), vec!["Cmd+B"]);
        assert_eq!(k.command_for("Ctrl+B"), None);
        assert_eq!(k.command_for("F5"), Some("read"));
        assert!(k.keys_for("post").is_empty());
        assert_eq!(k.keys_for("quit"), vec!["Cmd+Q"]);
        assert_eq!(k.keys_for("lab"), vec!["Cmd+K"]);
        assert_eq!(problems.len(), 5, "{problems:#?}");
        // Serde deserialization also ignores legacy unknown `modes` field cleanly.
        let serde_parsed: Keybindings = serde_json::from_str(
            r#"{"keys":{"read":["F5"]},"modes":{"normal":{"vim.wordForward":["f"]}}}"#,
        )
        .unwrap();
        assert_eq!(serde_parsed.keys_for("read"), vec!["F5"]);
        let (again, none) = Keybindings::from_json(&k.to_json());
        assert!(none.is_empty(), "{none:?}");
        assert_eq!(again, k);
        assert!(!k.to_json().contains("\"modes\""));
        let (_, bad) = Keybindings::from_json("{ nope");
        assert_eq!(bad.len(), 1);
        assert_eq!(
            Keybindings::from_json("  // empty\n").0,
            Keybindings::default()
        );
    }

    #[test]
    fn plain_json_keeps_strings_intact() {
        assert_eq!(
            plain_json(r#"{"a":"// not, ]","b":[1,2,],}"#),
            r#"{"a":"// not, ]","b":[1,2]}"#
        );
        assert_eq!(parse_hex("#abc"), Some(0xaabbcc));
        assert_eq!(hex_of(0x050a1c), "#050a1c");
    }

    #[test]
    fn legacy_ai_prefs_migrate_cleanly_without_losing_endpoints_or_models() {
        // Fresh default is Cloud Gemini (never trapped in offline-studio).
        let fresh = Prefs::default();
        assert_eq!(fresh.ai_provider, "gemini");
        assert!(fresh.ai_model.is_empty());

        // Legacy default ("offline" / "offline-studio") migrates to Cloud Gemini cleanly.
        let legacy_offline = Prefs::from_json(
            r#"{"ai_provider":"offline","ai_model":"offline-studio","ai_endpoint":""}"#,
        )
        .unwrap();
        assert_eq!(legacy_offline.ai_provider, "gemini");
        assert!(legacy_offline.ai_model.is_empty());

        // Legacy "offline" with saved Gemini endpoint preserves endpoint & custom model.
        let legacy_gemini = Prefs::from_json(
            r#"{"ai_provider":"offline","ai_model":"gemini-4-hydrogen","ai_endpoint":"https://generativelanguage.googleapis.com/v1beta/openai"}"#,
        )
        .unwrap();
        assert_eq!(legacy_gemini.ai_provider, "gemini");
        assert_eq!(legacy_gemini.ai_model, "gemini-4-hydrogen");
        assert_eq!(
            legacy_gemini.ai_endpoint,
            "https://generativelanguage.googleapis.com/v1beta/openai"
        );

        // Existing LunaRoute gateway config is preserved verbatim.
        let luna = Prefs::from_json(
            r#"{"ai_provider":"gateway","ai_model":"glm-5.3","ai_endpoint":"https://gw.lunaroute.com/v1"}"#,
        )
        .unwrap();
        assert_eq!(luna.ai_provider, "gateway");
        assert_eq!(luna.ai_model, "glm-5.3");
        assert_eq!(luna.ai_endpoint, "https://gw.lunaroute.com/v1");

        // Local loopback endpoint under legacy "offline" maps to "local".
        let local = Prefs::from_json(
            r#"{"ai_provider":"offline","ai_model":"llama3.2:latest","ai_endpoint":"http://127.0.0.1:11434/v1"}"#,
        )
        .unwrap();
        assert_eq!(local.ai_provider, "local");
        assert_eq!(local.ai_model, "llama3.2:latest");
        assert!(
            local.ai_local_fallback,
            "missing ai_local_fallback must default to true for backwards compatibility"
        );

        let disabled = Prefs::from_json(r#"{"ai_local_fallback":false}"#).unwrap();
        assert!(!disabled.ai_local_fallback);
    }
}
