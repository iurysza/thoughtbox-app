#[cfg(test)]
mod tests {
    use super::super::*;

    /// Decodes a query value as a browser's `URLSearchParams` would (no `+` here).
    fn query_value(url: &str, name: &str) -> Option<String> {
        let query = url.split_once('?')?.1;
        query.split('&').find_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            (k == name).then(|| percent_decode(v))
        })
    }

    #[test]
    fn builds_encoded_compose_urls() {
        let sample = "Hello & welcome: 100% \u{201C}real\u{201D} #rust\nline two \u{1F600}";
        let tw = build_share_url(SharePlatform::Twitter, sample);
        assert!(tw.fits);
        assert!(tw.url.starts_with("https://x.com/intent/post?text="));
        assert_eq!(query_value(&tw.url, "text").as_deref(), Some(sample));
        let th = build_share_url(SharePlatform::Threads, sample);
        assert!(
            th.url
                .starts_with("https://www.threads.net/intent/post?text=")
        );
        assert_eq!(query_value(&th.url, "text").as_deref(), Some(sample));
        let li = build_share_url(SharePlatform::LinkedIn, sample);
        assert!(
            li.url
                .starts_with("https://www.linkedin.com/feed/?shareActive=true&text=")
        );
        assert_eq!(query_value(&li.url, "shareActive").as_deref(), Some("true"));
        assert_eq!(query_value(&li.url, "text").as_deref(), Some(sample));
    }

    #[test]
    fn x_weighted_len_counts_ascii_urls_cjk_and_emoji_accurately() {
        assert_eq!(x_weighted_len(""), 0);
        assert_eq!(x_weighted_len("hello world"), 11);
        // Accented Latin & smart quotes/em-dash count as 1 each.
        assert_eq!(
            x_weighted_len("caf\u{00E9} \u{201C}hi\u{201D} \u{2014}"),
            11
        );
        // CJK counts as 2 per character.
        assert_eq!(x_weighted_len("\u{65E5}\u{672C}\u{8A9E}"), 6);
        // Single emoji counts as 2.
        assert_eq!(x_weighted_len("\u{1F680}"), 2);
        // Variation selector (heart + VS16) counts as 2, not 4.
        assert_eq!(x_weighted_len("\u{2764}\u{FE0F}"), 2);
        // Skin-tone modifier stays part of the emoji (weight 2).
        assert_eq!(x_weighted_len("\u{1F44B}\u{1F3FD}"), 2);
        // ZWJ family sequence counts as 2 as one grapheme.
        assert_eq!(
            x_weighted_len("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}"),
            2
        );
        // Regional indicator flag pair counts as 2.
        assert_eq!(x_weighted_len("\u{1F1E7}\u{1F1F7}"), 2);
        // URL counts as 23 regardless of length; trailing sentence period counts as 1.
        let long_url = "https://example.com/a/very/long/path/with/many/segments?query=12345";
        assert_eq!(x_weighted_len(long_url), x::X_URL_WEIGHT);
        assert_eq!(
            x_weighted_len(&format!("Read {long_url}.")),
            5 + x::X_URL_WEIGHT + 1
        );
        // Short URL also counts as 23.
        assert_eq!(x_weighted_len("https://x.com"), x::X_URL_WEIGHT);
    }

    #[test]
    fn twitter_respects_25000_limit_and_encoded_url_byte_guard() {
        // Short post (<= 2,000 encoded URL bytes) emits a prefilled intent URL.
        let short = "a".repeat(280);
        let res = build_share_url(SharePlatform::Twitter, &short);
        assert!(res.fits);
        assert!(res.url.starts_with("https://x.com/intent/post?text="));
        assert!(res.url.len() <= X_INTENT_MAX_URL_BYTES);

        // Medium post (> 280 chars, still <= 2,000 encoded URL bytes) also emits prefilled URL.
        let medium = "a".repeat(1_500);
        let res_med = build_share_url(SharePlatform::Twitter, &medium);
        assert!(res_med.fits);
        assert!(res_med.url.starts_with("https://x.com/intent/post?text="));
        assert!(res_med.url.len() <= X_INTENT_MAX_URL_BYTES);

        // Long post within 25,000 limit whose encoded URL exceeds 2,000 bytes falls back to
        // bare compose URL (so post_action uses CopyThenOpen without truncating or failing).
        let long_ok = "a".repeat(5_000);
        let res_long_ok = build_share_url(SharePlatform::Twitter, &long_ok);
        assert_eq!(
            res_long_ok,
            ShareUrl {
                url: SharePlatform::Twitter.compose().into(),
                fits: false,
            }
        );

        // 140 CJK chars = 280 weighted chars, encoded length = 31 + 140*9 = 1291 <= 2000 -> fits!
        let cjk_exact = "\u{65E5}".repeat(140);
        assert!(build_share_url(SharePlatform::Twitter, &cjk_exact).fits);

        // Weighted length <= 25,000, but URL-encoded bytes exceed X_INTENT_MAX_URL_BYTES:
        // 100 ZWJ family emojis: 200 weighted chars, each encodes to 75 bytes -> 7500+ URL bytes.
        let emoji_heavy = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}".repeat(100);
        assert!(x_weighted_len(&emoji_heavy) <= X_POST_LIMIT);
        let emoji_res = build_share_url(SharePlatform::Twitter, &emoji_heavy);
        assert!(
            !emoji_res.fits,
            "oversized encoded URL must never be emitted even when weighted len <= limit"
        );
        assert_eq!(emoji_res.url, SharePlatform::Twitter.compose());
        assert!(emoji_res.url.len() <= X_INTENT_MAX_URL_BYTES);

        // Very long URLs: 11 URLs = 263 weighted chars, but encoded length > 2000 bytes.
        let huge_url = format!("https://example.com/{}", "x".repeat(200));
        let many_urls = [huge_url.as_str(); 11].join(" ");
        assert!(x_weighted_len(&many_urls) <= X_POST_LIMIT);
        let urls_res = build_share_url(SharePlatform::Twitter, &many_urls);
        assert!(!urls_res.fits);
        assert_eq!(urls_res.url, SharePlatform::Twitter.compose());
    }

    #[test]
    fn post_action_handles_short_long_and_over_25000_x_posts() {
        for platform in [SharePlatform::Threads, SharePlatform::LinkedIn] {
            let over_chars = "a".repeat(MOST_CHARACTERS + 1);
            assert_eq!(
                build_share_url(platform, &over_chars),
                ShareUrl {
                    url: platform.compose().into(),
                    fits: false
                }
            );
            // 1,400 characters that each take six bytes of link.
            let over_link = "\u{00E9}\u{00E9}".repeat(700);
            assert!(over_link.chars().count() <= MOST_CHARACTERS);
            assert!(!build_share_url(platform, &over_link).fits);
            let exactly = "a".repeat(MOST_CHARACTERS);
            assert!(build_share_url(platform, &exactly).fits);
        }

        // Medium post (500 chars): opens prefilled X intent URL directly.
        let medium = "b".repeat(500);
        assert_eq!(
            post_action(SharePlatform::Twitter, &medium),
            ShareAction::Open {
                url: format!("https://x.com/intent/post?text={medium}"),
            }
        );

        // Long post within 25,000 chars exceeding URL byte guard: copies to clipboard + opens X.
        let exact_limit = "b".repeat(X_POST_LIMIT);
        assert_eq!(
            post_action(SharePlatform::Twitter, &exact_limit),
            ShareAction::CopyThenOpen {
                text: exact_limit,
                url: SharePlatform::Twitter.compose().into(),
                notice: TOO_LONG,
            }
        );

        // Oversized URL under 25,000 weighted chars uses CopyThenOpen cleanly.
        let emoji_heavy = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}".repeat(100);
        assert_eq!(
            post_action(SharePlatform::Twitter, &emoji_heavy),
            ShareAction::CopyThenOpen {
                text: emoji_heavy,
                url: SharePlatform::Twitter.compose().into(),
                notice: TOO_LONG,
            }
        );

        // Over 25,000 weighted chars refuses cleanly with TooLong notice (zero mention of Premium).
        let over_limit = "b".repeat(X_POST_LIMIT + 1);
        match post_action(SharePlatform::Twitter, &over_limit) {
            ShareAction::TooLong { notice } => {
                assert_eq!(notice, "Too long to share on X (25,001 / 25,000 chars)");
                assert!(
                    !notice.to_lowercase().contains("premium"),
                    "X share notice must never mention Premium: {notice}"
                );
            }
            other => panic!("expected TooLong over 25,000 chars, got {other:?}"),
        }

        // 12,501 CJK chars = 25,002 weighted chars -> TooLong.
        let cjk_over = "\u{65E5}".repeat(12_501);
        assert_eq!(
            post_action(SharePlatform::Twitter, &cjk_over),
            ShareAction::TooLong {
                notice: "Too long to share on X (25,002 / 25,000 chars)".into(),
            }
        );

        assert_eq!(
            post_action(SharePlatform::Threads, "hi"),
            ShareAction::Open {
                url: "https://www.threads.net/intent/post?text=hi".into()
            }
        );
    }

    #[test]
    fn encodes_like_javascript() {
        assert_eq!(encode_uri_component("A-z_0.9!~*'()"), "A-z_0.9!~*'()");
        assert_eq!(
            encode_uri_component("a b&c=d/e?f#g+h"),
            "a%20b%26c%3Dd%2Fe%3Ff%23g%2Bh"
        );
        assert_eq!(
            encode_uri_component("\u{E9}\u{1F600}"),
            "%C3%A9%F0%9F%98%80"
        );
        assert_eq!(encode_uri_component("\n"), "%0A");
    }

    #[test]
    fn platforms_and_menu_rows() {
        for p in SharePlatform::ALL {
            assert_eq!(SharePlatform::parse(p.id()), Some(p));
            assert_eq!(SharePlatform::parse(p.command()), Some(p));
        }
        assert_eq!(SharePlatform::Twitter.label(), "Twitter");
        assert_eq!(SharePlatform::LinkedIn.separator(), '&');
        assert_eq!(SharePlatform::parse("mastodon"), None);
        let ids = |items: Vec<ShareMenuItem>| {
            items.into_iter().map(ShareMenuItem::id).collect::<Vec<_>>()
        };
        assert_eq!(ids(menu_items(false, false, false)), ["twitter", "export"]);
        assert_eq!(
            ids(menu_items(true, true, true)),
            ["twitter", "threads", "linkedin", "obsidian", "export"]
        );
        assert_eq!(
            ids(menu_items(false, true, false)),
            ["twitter", "linkedin", "export"]
        );
    }

    #[test]
    fn frontmatter_is_detected_as_the_original() {
        assert!(has_frontmatter("---\ntitle: x\n---\nbody"));
        assert!(has_frontmatter("---\r\ntitle: x\r\n---\r\n"));
        assert!(has_frontmatter("---\na: 1\n---"));
        assert!(has_frontmatter("---\n\n---\n"));
        assert!(!has_frontmatter("---\n---\n"));
        assert!(!has_frontmatter("# Title\n---\na\n---\n"));
        assert!(!has_frontmatter("---\na: 1\n----\n"));
        assert!(!has_frontmatter("---\nno end"));
    }

    #[test]
    fn tags_are_sanitized() {
        assert_eq!(
            sanitize_obsidian_tags(
                &[
                    "#Rust Lang",
                    "rust_lang",
                    "  ##Caf\u{00E9}  \u{00DC}n\u{00EF}code ",
                    "a--b",
                    "/x/y/",
                    "!!!",
                    "four"
                ],
                3
            ),
            ["rust-lang", "caf\u{00E9}-\u{00FC}n\u{00EF}code", "a-b"]
        );
        assert_eq!(sanitize_obsidian_tags(&["/x/y/", "-z-"], 5), ["x/y", "z"]);
        assert!(sanitize_obsidian_tags::<&str>(&[], 3).is_empty());
    }

    #[test]
    fn tags_are_parsed_from_model_answers() {
        assert_eq!(
            parse_obsidian_tags(r#"{"tags":["Writing","AI Tools"]}"#, 3),
            ["writing", "ai-tools"]
        );
        assert_eq!(
            parse_obsidian_tags("```json\n[\"one\", \"two\", 3]\n```", 3),
            ["one", "two"]
        );
        assert_eq!(
            parse_obsidian_tags("```\n- alpha\n* beta\n1. gamma\n2) delta\n```", 3),
            ["alpha", "beta", "gamma"]
        );
        assert_eq!(parse_obsidian_tags("x, y,z", 3), ["x", "y", "z"]);
        assert_eq!(parse_obsidian_tags(r#"{"other":1}"#, 3), ["other1"]);
        assert!(parse_obsidian_tags("   ", 3).is_empty());
    }

    #[test]
    fn notes_get_frontmatter() {
        let date = LocalDate::new(2026, 3, 7);
        assert_eq!(
            format_obsidian_note(
                "Body text.",
                "My \"Big\"\r\nIdea\\",
                date,
                &["Rust", "rust", "Writing", "AI", "Extra"]
            ),
            "---\ntitle: \"My \\\"Big\\\" Idea\\\\\"\ncreated: 2026-03-07\ntags:\n  - rust\n  - writing\n  - ai\n---\n\nBody text."
        );
        assert_eq!(
            format_obsidian_note::<&str>("", "  ", date, &[]),
            "---\ntitle: \"Untitled\"\ncreated: 2026-03-07\ntags: []\n---\n"
        );
        let already = "---\ntitle: kept\n---\nBody";
        assert_eq!(format_obsidian_note(already, "New", date, &["x"]), already);
    }

    #[test]
    fn dates_are_civil() {
        assert_eq!(LocalDate::from_unix(0).iso(), "1970-01-01");
        assert_eq!(LocalDate::from_unix(951_782_400).iso(), "2000-02-29");
        assert_eq!(LocalDate::from_unix(1_797_033_600).iso(), "2026-12-12");
        assert_eq!(LocalDate::from_unix(-86_400).iso(), "1969-12-31");
        let today = LocalDate::today();
        assert!(
            today.year >= 2024 && (1..=12).contains(&today.month) && (1..=31).contains(&today.day)
        );
    }

    #[test]
    fn links_to_notes_become_wikilinks() {
        let md = "See [Other note](Other%20note.md) and [the plan](plans/Plan.md#Next%20steps).\n\
                  Keep [web](https://example.com/a.md), ![img](pic.md), [mail](mailto:a@b.md) and `[code](x.md)`.\n\
                  [Same](Same.md) [anchor](#top) [abs](/x.md) [dot](./Dot.md)\n\
                  ```\n[fenced](F.md)\n```\n";
        assert_eq!(
            wikilinks(md),
            "See [[Other note]] and [[plans/Plan#Next steps|the plan]].\n\
             Keep [web](https://example.com/a.md), ![img](pic.md), [mail](mailto:a@b.md) and `[code](x.md)`.\n\
             [[Same]] [anchor](#top) [abs](/x.md) [[Dot|dot]]\n\
             ```\n[fenced](F.md)\n```\n"
        );
        assert_eq!(
            wikilinks("no links [here] at all ["),
            "no links [here] at all ["
        );
    }

    #[test]
    fn vaults_are_read_from_the_cli() {
        let out = "Work\t/Users/me/Work\n  \nbroken line\nPersonal\t/Users/me/Notes/../Personal\nDup\t/Users/me/Work/\nrel\tnot/absolute\n";
        let vaults = parse_vaults_output(out);
        assert_eq!(
            vaults,
            [
                ObsidianVault {
                    name: "Personal".into(),
                    path: "/Users/me/Personal".into()
                },
                ObsidianVault {
                    name: "Work".into(),
                    path: "/Users/me/Work".into()
                },
            ]
        );
        let nested = vec![
            ObsidianVault {
                name: "Outer".into(),
                path: "/v".into(),
            },
            ObsidianVault {
                name: "Inner".into(),
                path: "/v/inner".into(),
            },
        ];
        assert_eq!(
            matching_vault(Path::new("/v/inner/notes"), &nested)
                .unwrap()
                .name,
            "Inner"
        );
        assert_eq!(
            matching_vault(Path::new("/v/other"), &nested).unwrap().name,
            "Outer"
        );
        assert!(matching_vault(Path::new("/vault2"), &nested).is_none());
        assert_eq!(relative_subfolder(Path::new("/v/a/./b"), &nested[0]), "a/b");
        assert_eq!(relative_subfolder(Path::new("/v"), &nested[0]), "");
        assert_eq!(relative_subfolder(Path::new("/elsewhere"), &nested[0]), "");
    }

    #[test]
    fn export_paths_and_names_are_safe() {
        assert_eq!(sanitize_subfolder(" a\\ b /./../c// "), "a/b/c");
        assert_eq!(sanitize_subfolder(""), "");
        assert_eq!(
            export_path(Path::new("/v/"), DEFAULT_SUBFOLDER),
            PathBuf::from("/v/thoughtbox")
        );
        assert_eq!(
            export_path(Path::new("/v"), "../../etc"),
            PathBuf::from("/v/etc")
        );
        assert_eq!(export_path(Path::new("/v"), ""), PathBuf::from("/v"));
        assert_eq!(safe_export_base_name(Some("a/b:c\\d"), "x"), "a b c d");
        assert_eq!(safe_export_base_name(Some("..hidden.MD"), "x"), "hidden");
        assert_eq!(
            safe_export_base_name(Some("  "), " Fallback.md "),
            "Fallback"
        );
        assert_eq!(safe_export_base_name(None, "..."), "Untitled");
    }

    #[test]
    fn notes_export_into_the_vault() {
        let root = std::env::temp_dir().join(format!("thoughtbox-share-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let vault = root.join("Vault");
        let folder = export_path(&vault, "thoughtbox/drafts");
        let note = format_obsidian_note("Body", "Idea: one", LocalDate::new(2026, 1, 2), &["x"]);
        let file = export_note(&folder, Some("Idea: one"), "Untitled", &note).unwrap();
        assert_eq!(file, vault.join("thoughtbox/drafts/Idea  one.md"));
        assert_eq!(fs::read_to_string(&file).unwrap(), note);
        let again = export_note(&folder, Some("Idea: one"), "Untitled", "new").unwrap();
        assert_eq!(fs::read_to_string(again).unwrap(), "new");
        assert_eq!(
            fs::read_dir(&folder).unwrap().count(),
            1,
            "no stray temp files"
        );

        let vaults = vec![ObsidianVault {
            name: "My Vault".into(),
            path: vault.clone(),
        }];
        assert_eq!(
            obsidian_uri_for(&file, &vaults),
            "obsidian://open?vault=My%20Vault&file=thoughtbox%2Fdrafts%2FIdea%20%20one.md"
        );
        assert_eq!(
            obsidian_uri_for(Path::new("/elsewhere/n.md"), &vaults),
            "obsidian://open?path=%2Felsewhere%2Fn.md"
        );
        assert_eq!(
            obsidian_open_uri("V", "a b"),
            "obsidian://open?vault=V&file=a%20b"
        );
        fs::remove_dir_all(&root).unwrap();
    }
}
