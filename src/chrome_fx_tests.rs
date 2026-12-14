#[cfg(test)]
mod tests {
    use super::super::*;
    use gpui::{point, px, size};

    #[test]
    fn tip_label_covers_all_six_chrome_icons_and_live_rebinds() {
        let bindings = Keybindings::default();
        // WordCount never shows `#tooltip`.
        assert_eq!(ChromeControl::WordCount.tip_label(&bindings), None);
        // Bound chrome icons use primary macOS chord from live prefs.keybindings.
        assert_eq!(
            ChromeControl::Lab.tip_label(&bindings),
            bindings.keys_for("lab").into_iter().next()
        );
        assert_eq!(
            ChromeControl::Alternates.tip_label(&bindings),
            bindings.keys_for("alternates").into_iter().next()
        );
        assert_eq!(
            ChromeControl::Review.tip_label(&bindings),
            bindings.keys_for("review").into_iter().next()
        );
        assert_eq!(
            ChromeControl::Overflow.tip_label(&bindings),
            bindings.keys_for("overflow").into_iter().next()
        );
        // Unbound Share and Shortcuts fall back to their names until bound.
        assert_eq!(
            ChromeControl::Share.tip_label(&bindings).as_deref(),
            Some("Share")
        );
        assert_eq!(
            ChromeControl::Shortcuts.tip_label(&bindings).as_deref(),
            Some("Shortcuts")
        );

        // Live rebinds immediately surface on all icons including Share & Shortcuts.
        let mut custom = Keybindings::default();
        custom
            .set("shortcuts", &["Cmd+Alt+/"])
            .expect("bind shortcuts");
        custom.set("share", &["Cmd+Alt+S"]).expect("bind share");
        custom.set("lab", &["Cmd+Alt+L"]).expect("rebind lab");
        assert_eq!(
            ChromeControl::Shortcuts.tip_label(&custom).as_deref(),
            Some("Cmd+Alt+/")
        );
        assert_eq!(
            ChromeControl::Share.tip_label(&custom).as_deref(),
            Some("Cmd+Alt+S")
        );
        assert_eq!(
            ChromeControl::Lab.tip_label(&custom).as_deref(),
            Some("Cmd+Alt+L")
        );

        // Unbinding a non-Share/Shortcuts control yields None (no redundant fallback).
        custom.set("lab", &[]).expect("unbind lab");
        assert_eq!(ChromeControl::Lab.tip_label(&custom), None);
    }

    #[test]
    fn tooltip_state_waits_chrome_delay_resets_on_target_change_and_cancels_on_leave() {
        let bindings = Keybindings::default();
        let t0 = Instant::now();
        let mut tip = TooltipState::new(t0);

        assert!(tip.attend_enter(ChromeControl::Share, &bindings, t0));
        assert_eq!(tip.pending_delay(t0), Some(CHROME_TOOLTIP_DELAY));
        assert_eq!(tip.next_wake_at(t0), Some(t0 + CHROME_TOOLTIP_DELAY));
        assert!(!tip.is_animating(t0));
        let just_before = CHROME_TOOLTIP_DELAY - Duration::from_millis(1);
        assert!(
            tip.visible_tooltip(false, false, &bindings, t0 + just_before)
                .is_none(),
            "hover tooltip must stay hidden before CHROME_TOOLTIP_DELAY"
        );

        // Early wake (1 ms before show_at) must NOT drop the pending wake deadline.
        assert!(!tip.tick(t0 + just_before));
        assert_eq!(
            tip.next_wake_at(t0 + just_before),
            Some(t0 + CHROME_TOOLTIP_DELAY),
            "early OS timer wake must keep next_wake_at armed for reschedule"
        );

        // Moving to another control before delay resets the dwell timer cleanly.
        let t1 = t0 + Duration::from_millis(300);
        assert!(tip.attend_leave(ChromeControl::Share, t1));
        assert_eq!(tip.pending_delay(t1), None);
        assert_eq!(tip.next_wake_at(t1), None);
        let t1_enter = t1 + Duration::from_millis(50);
        assert!(tip.attend_enter(ChromeControl::Lab, &bindings, t1_enter));
        assert_eq!(tip.pending_delay(t1_enter), Some(CHROME_TOOLTIP_DELAY));
        assert!(
            tip.visible_tooltip(false, false, &bindings, t1_enter + just_before)
                .is_none(),
            "switching controls before delay must reset the dwell and never instant-sweep"
        );

        // Leaving before delay cancels cleanly so it never appears even after delay elapses.
        let t2 = t1_enter + Duration::from_millis(200);
        assert!(tip.attend_leave(ChromeControl::Lab, t2));
        assert_eq!(tip.pending_delay(t2), None);
        assert!(
            tip.visible_tooltip(false, false, &bindings, t2 + Duration::from_secs(5))
                .is_none(),
            "cancelled hover must stay hidden"
        );

        // Fresh hover shows after CHROME_TOOLTIP_DELAY via tick().
        let t3 = t2 + Duration::from_secs(1);
        assert!(tip.attend_enter(ChromeControl::Share, &bindings, t3));
        assert!(!tip.tick(t3 + just_before));
        assert!(tip.tick(t3 + CHROME_TOOLTIP_DELAY));
        let shown = tip
            .visible_tooltip(false, false, &bindings, t3 + CHROME_TOOLTIP_DELAY)
            .expect("tooltip shows after CHROME_TOOLTIP_DELAY");
        assert_eq!(shown.text, "Share");
        assert!(!shown.instant);
    }

    #[test]
    fn out_of_order_leave_from_icon_a_never_drops_icon_b_tooltip() {
        let bindings = Keybindings::default();
        let t0 = Instant::now();
        let mut tip = TooltipState::new(t0);

        // Hover Review, then move directly to Overflow where Overflow enter arrives before Review leave.
        assert!(tip.attend_enter(ChromeControl::Review, &bindings, t0));
        let t1 = t0 + Duration::from_millis(100);
        assert!(tip.attend_enter(ChromeControl::Overflow, &bindings, t1));
        let wake_before_leave = tip.next_wake_at(t1);
        assert!(
            !tip.attend_leave(ChromeControl::Review, t1),
            "stale leave from previous icon must be a no-op"
        );
        assert_eq!(tip.hovered(), Some(ChromeControl::Overflow));
        assert_eq!(
            tip.next_wake_at(t1),
            wake_before_leave,
            "stale leave must never cancel Overflow's wake deadline"
        );
        assert!(tip.tick(t1 + CHROME_TOOLTIP_DELAY));
        let shown = tip
            .visible_tooltip(false, false, &bindings, t1 + CHROME_TOOLTIP_DELAY)
            .expect("Overflow tooltip must appear after stale Review leave");
        assert_eq!(shown.control, ChromeControl::Overflow);
        assert_eq!(shown.text, "Cmd+Shift+D");
    }

    #[test]
    fn status_note_expiry_schedules_wake_and_resumes_active_hover() {
        let bindings = Keybindings::default();
        let t0 = Instant::now();
        let mut tip = TooltipState::new(t0);

        let note_dur = Duration::from_secs(4);
        tip.say(ChromeControl::Share, "Too long", note_dur, t0);
        assert_eq!(tip.next_wake_at(t0), Some(t0 + note_dur));

        // User hovers Lab while the note is showing -> note stays visible until expiry.
        let t_hover = t0 + Duration::from_secs(1);
        assert!(tip.attend_enter(ChromeControl::Lab, &bindings, t_hover));
        assert_eq!(tip.next_wake_at(t_hover), Some(t0 + note_dur));

        // At note expiry, tick() prunes the note and arms a fresh CHROME_TOOLTIP_DELAY for Lab.
        let t_exp = t0 + note_dur;
        assert!(tip.tick(t_exp));
        assert_eq!(tip.next_wake_at(t_exp), Some(t_exp + CHROME_TOOLTIP_DELAY));
        assert!(
            tip.visible_tooltip(false, false, &bindings, t_exp)
                .is_none()
        );

        // After CHROME_TOOLTIP_DELAY, Lab's keybinding tooltip appears reliably.
        let t_lab = t_exp + CHROME_TOOLTIP_DELAY;
        assert!(tip.tick(t_lab));
        let shown = tip
            .visible_tooltip(false, false, &bindings, t_lab)
            .expect("Lab tooltip must appear once note expires and hover dwell completes");
        assert_eq!(shown.control, ChromeControl::Lab);
        assert_eq!(shown.text, "Cmd+K");
        assert!(!shown.is_note);
    }

    #[test]
    fn ten_second_error_note_wakes_at_deadline_and_dismiss_note_resumes_hover() {
        let bindings = Keybindings::default();
        let t0 = Instant::now();
        let mut tip = TooltipState::new(t0);

        let err_ttl = crate::status_note::ERROR_NOTE_TTL;
        assert_eq!(err_ttl, Duration::from_secs(10));
        tip.say(ChromeControl::Share, "Too long for X", err_ttl, t0);
        assert_eq!(tip.next_wake_at(t0), Some(t0 + err_ttl));

        // Still active at 5 s and 9 s.
        for secs in [5, 9] {
            let t = t0 + Duration::from_secs(secs);
            assert!(!tip.tick(t));
            let visible = tip
                .visible_tooltip(false, false, &bindings, t)
                .expect("error note must remain visible before 10 s");
            assert!(visible.is_note);
            assert_eq!(visible.text, "Too long for X");
            assert_eq!(tip.next_wake_at(t), Some(t0 + err_ttl));
        }

        // Hover Lab while note is active, then dismiss_note early -> hover resumes after delay.
        let t_hover = t0 + Duration::from_secs(2);
        assert!(tip.attend_enter(ChromeControl::Lab, &bindings, t_hover));
        let t_dismiss = t0 + Duration::from_secs(3);
        assert!(tip.dismiss_note(t_dismiss));
        assert!(!tip.dismiss_note(t_dismiss));
        assert_eq!(
            tip.next_wake_at(t_dismiss),
            Some(t_dismiss + CHROME_TOOLTIP_DELAY)
        );
        let t_lab = t_dismiss + CHROME_TOOLTIP_DELAY;
        assert!(tip.tick(t_lab));
        let shown = tip
            .visible_tooltip(false, false, &bindings, t_lab)
            .expect("Lab tooltip must resume after early note dismissal");
        assert_eq!(shown.control, ChromeControl::Lab);
        assert!(!shown.is_note);
    }

    #[test]
    fn dismiss_for_click_hides_tooltip_without_desyncing_hover_and_reenter_works() {
        let bindings = Keybindings::default();
        let t0 = Instant::now();
        let mut tip = TooltipState::new(t0);

        tip.attend_enter(ChromeControl::Alternates, &bindings, t0);
        let t_shown = t0 + CHROME_TOOLTIP_DELAY;
        assert!(tip.tick(t_shown));
        assert!(
            tip.visible_tooltip(false, false, &bindings, t_shown)
                .is_some()
        );

        // Click dismisses the tooltip immediately while preserving hovered target for GPUI sync.
        let t_click = t_shown + Duration::from_millis(50);
        tip.dismiss_for_click(t_click);
        assert_eq!(tip.hovered(), Some(ChromeControl::Alternates));
        assert_eq!(tip.next_wake_at(t_click), None);
        assert!(
            tip.visible_tooltip(false, false, &bindings, t_click)
                .is_none()
        );

        // Leaving clears hover; re-entering triggers a fresh non-instant tooltip.
        let t_leave = t_click + Duration::from_millis(20);
        assert!(tip.attend_leave(ChromeControl::Alternates, t_leave));
        assert_eq!(tip.hovered(), None);
        let t_reenter = t_leave + Duration::from_millis(20);
        assert!(tip.attend_enter(ChromeControl::Alternates, &bindings, t_reenter));
        assert!(
            tip.visible_tooltip(false, false, &bindings, t_reenter)
                .is_none(),
            "re-enter after click dismissal must not instant-sweep"
        );
        assert!(tip.tick(t_reenter + CHROME_TOOLTIP_DELAY));
        let shown = tip
            .visible_tooltip(false, false, &bindings, t_reenter + CHROME_TOOLTIP_DELAY)
            .expect("tooltip must reappear on re-hover after click");
        assert_eq!(shown.text, "Cmd+Shift+M");
        assert!(!shown.instant);
    }

    #[test]
    fn tooltip_state_instant_sweep_expiry_and_suppression() {
        let bindings = Keybindings::default();
        let t0 = Instant::now();
        let mut tip = TooltipState::new(t0);

        tip.attend_enter(ChromeControl::Share, &bindings, t0);
        assert!(tip.visible_tooltip(false, false, &bindings, t0).is_none());
        let t_shown = t0 + CHROME_TOOLTIP_DELAY;
        assert!(tip.tick(t_shown));
        let v1 = tip
            .visible_tooltip(false, false, &bindings, t_shown)
            .expect("hover tooltip");
        assert!(!v1.instant);

        // Leave a visible tooltip and re-enter another control within 200 ms -> instant sweep.
        tip.attend_leave(ChromeControl::Share, t_shown + Duration::from_millis(20));
        tip.attend_enter(
            ChromeControl::Lab,
            &bindings,
            t_shown + Duration::from_millis(100),
        );
        let v2 = tip
            .visible_tooltip(
                false,
                false,
                &bindings,
                t_shown + Duration::from_millis(100),
            )
            .expect("sweep tooltip");
        assert!(v2.instant);

        // Suppressed in Read Mode & Share menu, while status notes show immediately and survive both.
        assert!(
            tip.visible_tooltip(true, false, &bindings, t_shown + Duration::from_millis(110))
                .is_none()
        );
        assert!(
            tip.visible_tooltip(false, true, &bindings, t_shown + Duration::from_millis(110))
                .is_none()
        );
        tip.say(
            ChromeControl::Share,
            "Too long",
            Duration::from_secs(4),
            t_shown + Duration::from_millis(120),
        );
        let note = tip
            .visible_tooltip(true, true, &bindings, t_shown + Duration::from_millis(130))
            .expect("status note shows immediately and survives read mode and share menu");
        assert!(note.is_note);
        assert_eq!(note.text, "Too long");

        // After note expires, a new hover must wait the full CHROME_TOOLTIP_DELAY and NOT be forced instant.
        tip.clear_hover(t_shown + Duration::from_millis(140));
        let after_expiry = t_shown + Duration::from_secs(5);
        tip.attend_enter(ChromeControl::Lab, &bindings, after_expiry);
        assert!(
            tip.visible_tooltip(false, false, &bindings, after_expiry)
                .is_none()
        );
        let v3 = tip
            .visible_tooltip(false, false, &bindings, after_expiry + CHROME_TOOLTIP_DELAY)
            .expect("fresh hover after note expiry");
        assert!(!v3.instant);
    }

    #[test]
    fn clear_hover_control_only_clears_matching_control() {
        let bindings = Keybindings::default();
        let t0 = Instant::now();
        let mut tip = TooltipState::new(t0);

        tip.attend_enter(ChromeControl::Review, &bindings, t0);
        assert!(!tip.clear_hover_control(ChromeControl::Shortcuts, t0));
        assert_eq!(tip.hovered(), Some(ChromeControl::Review));

        tip.attend_leave(ChromeControl::Review, t0);
        tip.attend_enter(ChromeControl::Shortcuts, &bindings, t0);
        assert!(tip.clear_hover_control(ChromeControl::Shortcuts, t0));
        assert_eq!(tip.hovered(), None);
    }

    #[test]
    fn linkedin_gag_flees_six_times_then_blows_up_and_respects_reduced_motion() {
        let t0 = Instant::now();
        let vp = size(px(1280.0), px(807.0));
        let mut li = LinkedInGag::new(true, t0);
        assert!(li.is_visible(false));
        assert!(!li.is_visible(true));
        // Home slot sits right next to Share (21..41) at left=56, bottom=22.
        assert_eq!(
            li.position(vp, t0),
            Some((LINKEDIN_DEFAULT_CENTER_X - 10.0, LINKEDIN_DEFAULT_UP - 10.0))
        );

        let mut now = t0;
        for step in 0..LINKEDIN_ESCAPES {
            let (left, bottom) = li.position(vp, now).expect("visible before blowup");
            let pt = point(px(left + 10.0), px(807.0 - bottom - 10.0));
            let ev = li.on_mouse_move(pt, vp, false, false, now);
            assert_eq!(ev, LinkedInEvent::Fled, "escape #{step}");
            assert!(li.is_animating(now));
            now += Duration::from_millis(320);
        }
        let (left, bottom) = li.position(vp, now).expect("visible on final approach");
        let pt = point(px(left + 10.0), px(807.0 - bottom - 10.0));
        assert_eq!(
            li.on_mouse_move(pt, vp, false, false, now),
            LinkedInEvent::BlownUp
        );
        assert!(!li.is_visible(false));

        // Reduced motion snaps position without starting a hop tween.
        let mut li_rm = LinkedInGag::new(true, t0);
        let (left, bottom) = li_rm.position(vp, t0).expect("visible");
        let pt = point(px(left + 10.0), px(807.0 - bottom - 10.0));
        assert_eq!(
            li_rm.on_mouse_move(pt, vp, false, true, t0),
            LinkedInEvent::Fled
        );
        assert!(!li_rm.is_animating(t0));
    }

    fn reference_count(doc: &editor::Editor) -> (usize, usize, bool) {
        let sel = doc.selection();
        if !sel.is_empty() {
            let slice = &doc.text()[sel];
            let words = slice.split_whitespace().count();
            let chars = slice.chars().filter(|&c| c != '\n').count();
            (words, chars, true)
        } else {
            let words: usize = doc
                .blocks()
                .iter()
                .map(|b| b.text().split_whitespace().count())
                .sum();
            let chars: usize = doc
                .blocks()
                .iter()
                .map(|b| b.text().chars().filter(|&c| c != '\n').count())
                .sum();
            (words, chars, false)
        }
    }

    #[test]
    fn word_count_cache_matches_reference_across_split_runs_edits_and_selections() {
        let mut cache = WordCountCache::default();
        let mut doc = editor::Editor::new(String::new());
        assert_eq!(cache.count(&doc), (0, 0, false));
        assert_eq!(cache.count(&doc), reference_count(&doc));
        assert_eq!(cache.count(&doc), count_document_and_selection(&doc));

        // Multi-paragraph text with a word split mid-word across styled runs ("hel" + bold "lo").
        doc = editor::Editor::new("hello world\nsecond   line — café\n\nlast".into());
        doc.select(3..5);
        assert!(doc.toggle_bold());
        doc.select(0..0);
        let expected = reference_count(&doc);
        assert_eq!(expected, (7, 35, false));
        assert_eq!(cache.count(&doc), expected);
        assert_eq!(count_document_and_selection(&doc), expected);

        // Moving caret without editing hits cache and still matches.
        doc.select(5..5);
        assert_eq!(cache.count(&doc), expected);

        // Multi-line selection excludes '\n' from char count and does not corrupt doc cache.
        doc.select(6..18);
        assert_eq!(cache.count(&doc), reference_count(&doc));
        assert_eq!(cache.count(&doc), count_document_and_selection(&doc));

        // Collapsing selection returns exact whole-document count.
        doc.select(0..0);
        assert_eq!(cache.count(&doc), reference_count(&doc));

        // Edits, enter, backspace, undo, and redo all invalidate cache via text_rev.
        doc.set_time_ms(1_000);
        doc.insert("prefix ");
        assert_eq!(cache.count(&doc), reference_count(&doc));
        doc.set_time_ms(2_000);
        doc.enter();
        assert_eq!(cache.count(&doc), reference_count(&doc));
        doc.set_time_ms(3_000);
        doc.backspace();
        assert_eq!(cache.count(&doc), reference_count(&doc));
        doc.undo();
        assert_eq!(cache.count(&doc), reference_count(&doc));
        doc.redo();
        assert_eq!(cache.count(&doc), reference_count(&doc));
    }
}
