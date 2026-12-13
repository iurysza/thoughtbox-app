#[cfg(test)]
mod suite {
    use super::super::*;

    #[test]
    fn bed_envelope_fades_in_sustains_and_fades_out_smoothly() {
        let mut env = BedEnvelope::new(100, 120);
        assert_eq!(env.phase(), BedFadePhase::Stopped);
        assert_eq!(env.gain(), 0.0);
        assert_eq!(env.next_gain(), 0.0);

        env.start_fade_in(None);
        assert_eq!(env.phase(), BedFadePhase::FadingIn);
        let mut prev = 0.0;
        for _ in 0..100 {
            let g = env.next_gain();
            assert!(g >= prev - 1e-6, "fade-in must be monotonic");
            assert!((0.0..=1.0).contains(&g));
            prev = g;
        }
        assert_eq!(env.phase(), BedFadePhase::Sustaining);
        assert!((prev - 1.0).abs() < 1e-5);
        assert_eq!(env.next_gain(), 1.0);

        env.start_fade_out();
        assert_eq!(env.phase(), BedFadePhase::FadingOut);
        let mut prev = 1.0;
        for _ in 0..120 {
            let g = env.next_gain();
            assert!(g <= prev + 1e-6, "fade-out must be monotonic");
            assert!((0.0..=1.0).contains(&g));
            prev = g;
        }
        assert_eq!(env.phase(), BedFadePhase::Stopped);
        assert!(prev <= 1e-5);
        assert!(!env.is_active());
    }

    #[test]
    fn bed_envelope_mid_fade_reversal_has_no_click() {
        let mut env = BedEnvelope::new(100, 100);
        env.start_fade_in(None);
        let mut at_half = 0.0;
        for _ in 0..50 {
            at_half = env.next_gain();
        }
        assert!((at_half - 0.5).abs() < 0.05);
        env.start_fade_out();
        let next = env.next_gain();
        assert!(
            (at_half - next).abs() < 0.03,
            "mid-fade reversal jumped from {at_half} to {next}"
        );
        for _ in 0..60 {
            env.next_gain();
        }
        assert_eq!(env.phase(), BedFadePhase::Stopped);
    }

    #[test]
    fn bed_envelope_preview_auto_fades_out_after_sustain() {
        let mut env = BedEnvelope::new(20, 20);
        env.start_fade_in(Some(15));
        for _ in 0..20 {
            env.next_gain();
        }
        assert_eq!(env.phase(), BedFadePhase::Sustaining);
        for _ in 0..16 {
            env.next_gain();
        }
        assert_eq!(env.phase(), BedFadePhase::FadingOut);
        for _ in 0..20 {
            env.next_gain();
        }
        assert_eq!(env.phase(), BedFadePhase::Stopped);
    }

    #[test]
    fn mixer_core_loops_bed_crossfades_and_mixes_one_shots() {
        // Constant 0.5 stereo loop of 100 frames.
        let bed_clip = Arc::new(PcmClip {
            samples: vec![0.5; 200],
        });
        let hit_clip = Arc::new(PcmClip {
            samples: vec![0.25; 20],
        });
        let mut mixer = MixerCore::new();
        mixer.start_bed(Arc::clone(&bed_clip), 1.0, None);
        mixer.push_voice(hit_clip, 1.0, 1.0);

        let mut buf = vec![0.0_f32; 512];
        assert!(mixer.render_into(&mut buf));
        // First sample has hit (0.25) + tiny bed fade-in.
        assert!(buf[0] > 0.24 && buf[0] < 0.30);

        // Render past the 250ms fade-in (12,000 frames) -> bed wraps smoothly and hits 0.5.
        let mut block = vec![0.0_f32; 2048];
        for _ in 0..14 {
            assert!(mixer.render_into(&mut block));
        }
        assert!((block[block.len() - 1] - 0.5).abs() < 1e-4);

        // Stop bed -> fades out to complete silence within ~300ms (14,400 frames).
        mixer.stop_bed();
        let mut still = true;
        for _ in 0..20 {
            still = mixer.render_into(&mut block);
        }
        assert!(!still, "mixer should become idle after bed fade-out");
    }

    #[test]
    fn sound_pack_asset_selection_is_cohesive() {
        assert_eq!(
            StudioAsset::for_cycle(SoundPack::Classic, Tone::High).0,
            StudioAsset::ClassicTickHigh
        );
        assert_eq!(
            StudioAsset::for_cycle(SoundPack::Classic, Tone::Low).0,
            StudioAsset::ClassicTickLow
        );
        assert_eq!(
            StudioAsset::for_ghost(SoundPack::Classic),
            StudioAsset::ClassicGhost
        );
        assert_eq!(
            StudioAsset::for_revive(SoundPack::Classic),
            StudioAsset::ClassicRevive
        );

        let (mech_hi, hi_rate, _) = StudioAsset::for_cycle(SoundPack::Mechanical, Tone::High);
        let (mech_lo, lo_rate, _) = StudioAsset::for_cycle(SoundPack::Mechanical, Tone::Low);
        assert_eq!(mech_hi, StudioAsset::CycleMechTick);
        assert_eq!(mech_lo, StudioAsset::CycleMechTick);
        assert!(hi_rate > lo_rate, "High cadence must be pitched above Low");

        assert_eq!(
            StudioAsset::for_ghost(SoundPack::Mechanical),
            StudioAsset::GhostPaperBrush
        );
        assert_eq!(
            StudioAsset::for_revive(SoundPack::Mechanical),
            StudioAsset::RevivePaperBrush
        );
        assert_eq!(
            StudioAsset::for_scan_bed(ResolvedScanSound::AirySilk),
            StudioAsset::BeamAirySilk
        );
        assert_eq!(
            StudioAsset::for_scan_bed(ResolvedScanSound::PrismCrystal),
            StudioAsset::BeamPrismCrystal
        );
        assert_eq!(
            StudioAsset::for_scan_bed(ResolvedScanSound::WarmFilament),
            StudioAsset::BeamWarmFilament
        );
        assert_eq!(
            StudioAsset::for_scan_bed(ResolvedScanSound::TactileScanner),
            StudioAsset::BeamTactileScanner
        );
        assert_eq!(
            StudioAsset::for_scan_reveal(ResolvedScanSound::AirySilk),
            StudioAsset::RevealAirySilk
        );
        assert_eq!(
            StudioAsset::for_scan_reveal(ResolvedScanSound::PrismCrystal),
            StudioAsset::RevealPrismCrystal
        );
        assert_eq!(
            StudioAsset::for_scan_reveal(ResolvedScanSound::WarmFilament),
            StudioAsset::RevealWarmFilament
        );
        assert_eq!(
            StudioAsset::for_scan_reveal(ResolvedScanSound::TactileScanner),
            StudioAsset::RevealTactileScanner
        );
    }

    #[test]
    fn embedded_wav_hits_decode_cleanly() {
        let wav_assets = [StudioAsset::CycleMechTick];
        for asset in wav_assets {
            let clip = decode_asset(asset).expect("embedded WAV decodes");
            assert!(clip.frames() >= 1000, "{asset:?} has non-trivial length");
            assert!(clip.samples.iter().all(|s| s.is_finite()));
            let peak = clip.samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.1 && peak <= 1.0, "{asset:?} peak={peak}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn embedded_m4a_assets_decode_in_memory_without_hardware() {
        let m4a_assets = [
            StudioAsset::BeamAirySilk,
            StudioAsset::BeamPrismCrystal,
            StudioAsset::BeamWarmFilament,
            StudioAsset::BeamTactileScanner,
            StudioAsset::RevealAirySilk,
            StudioAsset::RevealPrismCrystal,
            StudioAsset::RevealWarmFilament,
            StudioAsset::RevealTactileScanner,
            StudioAsset::GhostPaperBrush,
            StudioAsset::RevivePaperBrush,
        ];
        for asset in m4a_assets {
            let clip = decode_asset(asset).expect("embedded M4A decodes via ExtAudioFile");
            assert!(
                clip.frames() >= 10_000,
                "{asset:?} decoded frames={}",
                clip.frames()
            );
            assert!(clip.samples.iter().all(|s| s.is_finite()));
            let peak = clip.samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.05 && peak <= 1.05, "{asset:?} peak={peak}");
        }
    }

    #[test]
    fn seam_smooth_loop_preserves_phase_and_amplitude_on_tonal_sine() {
        // 65 Hz stereo sine at 48 kHz: exact integer-cycle loop (100 cycles = 73,846 frames).
        let hz = 65.0_f64;
        let frames = (100.0 * f64::from(MIXER_RATE) / hz).round() as usize;
        let mut samples = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let s =
                (std::f64::consts::TAU * hz * i as f64 / f64::from(MIXER_RATE)).sin() as f32 * 0.5;
            samples.push(s);
            samples.push(s);
        }
        let mut clip = PcmClip { samples };
        seam_smooth_loop(&mut clip, LOOP_SEAM_FRAMES);

        assert_eq!(clip.frames(), frames, "must not truncate loop length");
        let n = clip.frames();
        let win = 800;
        let rms_head =
            (clip.samples[..win * 2].iter().map(|x| x * x).sum::<f32>() / (win * 2) as f32).sqrt();
        let mid_start = (n / 2) * 2;
        let rms_mid = (clip.samples[mid_start..mid_start + win * 2]
            .iter()
            .map(|x| x * x)
            .sum::<f32>()
            / (win * 2) as f32)
            .sqrt();
        let db_diff = (20.0 * (rms_head / rms_mid).log10()).abs();
        assert!(
            db_diff < 0.35,
            "seam_smooth_loop altered tonal amplitude by {db_diff:.3} dB"
        );
        let wrap_jump = (clip.samples[0] - clip.samples[(n - 1) * 2]).abs();
        let max_step = (std::f32::consts::TAU * 65.0 / MIXER_RATE as f32) * 0.5;
        assert!(
            wrap_jump <= max_step * 2.0,
            "wrap discontinuity {wrap_jump:.5} exceeded expected step {max_step:.5}"
        );
    }

    #[test]
    fn mixer_core_rapid_bed_switches_retire_smoothly_without_hard_cut() {
        let a = Arc::new(PcmClip {
            samples: vec![0.4; 2000],
        });
        let b = Arc::new(PcmClip {
            samples: vec![0.4; 2000],
        });
        let c = Arc::new(PcmClip {
            samples: vec![0.4; 2000],
        });
        let mut mixer = MixerCore::new();
        mixer.start_bed(a, 1.0, None);
        let mut block = vec![0.0_f32; 1024];
        for _ in 0..30 {
            mixer.render_into(&mut block);
        }
        let before = block[block.len() - 2];
        // Rapidly switch A -> B -> C while A is still fading out; A must stay retiring, not drop.
        mixer.start_bed(b, 1.0, None);
        mixer.render_into(&mut block);
        mixer.start_bed(c, 1.0, None);
        mixer.render_into(&mut block);
        let after = block[0];
        assert!(
            (after - before).abs() < 0.05,
            "rapid switch caused hard discontinuity: before={before} after={after}"
        );
        assert_eq!(mixer.retiring_beds.len(), 2);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn decoded_beam_loops_have_clean_48khz_continuity_zero_dc_and_smooth_startup() {
        let beams = [
            (
                "beam_airy_silk",
                StudioAsset::BeamAirySilk,
                StudioAsset::RevealAirySilk,
            ),
            (
                "beam_prism_crystal",
                StudioAsset::BeamPrismCrystal,
                StudioAsset::RevealPrismCrystal,
            ),
            (
                "beam_warm_filament",
                StudioAsset::BeamWarmFilament,
                StudioAsset::RevealWarmFilament,
            ),
            (
                "beam_tactile_scanner",
                StudioAsset::BeamTactileScanner,
                StudioAsset::RevealTactileScanner,
            ),
        ];

        for (label, asset, reveal_asset) in beams {
            let clip = decode_asset(asset).expect("beam asset decodes at 48 kHz");
            let reveal_clip = decode_asset(reveal_asset).expect("reveal asset decodes at 48 kHz");
            let n = clip.frames();
            assert!(
                n >= MIXER_RATE as usize * 2,
                "{label} must be >= 2.0s at 48 kHz, got {n} frames"
            );
            assert!(
                clip.samples.iter().all(|s| s.is_finite()),
                "{label} contains non-finite sample"
            );
            assert!(
                reveal_clip.samples.iter().all(|s| s.is_finite()),
                "{label} reveal contains non-finite sample"
            );

            // Near-zero DC offset per channel.
            let mut sum_l = 0.0_f64;
            let mut sum_r = 0.0_f64;
            for f in clip.samples.as_chunks::<2>().0 {
                sum_l += f64::from(f[0]);
                sum_r += f64::from(f[1]);
            }
            let dc_l = (sum_l / n as f64).abs();
            let dc_r = (sum_r / n as f64).abs();
            assert!(
                dc_l < 1e-4 && dc_r < 1e-4,
                "{label} residual DC offset too high: L={dc_l:.2e} R={dc_r:.2e}"
            );

            // Frame-to-frame continuity at start, end, and wrap seam vs interior derivative.
            let mut max_interior_step = 0.0_f32;
            for i in 128..(n - 128) {
                let dl = (clip.samples[i * 2] - clip.samples[(i - 1) * 2]).abs();
                let dr = (clip.samples[i * 2 + 1] - clip.samples[(i - 1) * 2 + 1]).abs();
                max_interior_step = max_interior_step.max(dl).max(dr);
            }
            let wrap_step = (clip.samples[0] - clip.samples[(n - 1) * 2])
                .abs()
                .max((clip.samples[1] - clip.samples[(n - 1) * 2 + 1]).abs());
            assert!(
                wrap_step <= max_interior_step * 1.25 + 1e-4,
                "{label} wrap jump {wrap_step:.5} exceeds interior max step {max_interior_step:.5}"
            );
            for i in 1..64 {
                let dl = (clip.samples[i * 2] - clip.samples[(i - 1) * 2]).abs();
                let dr = (clip.samples[i * 2 + 1] - clip.samples[(i - 1) * 2 + 1]).abs();
                assert!(
                    dl.max(dr) <= max_interior_step * 1.25 + 1e-4,
                    "{label} head step glitch at frame {i}: {} > {}",
                    dl.max(dr),
                    max_interior_step
                );
            }

            // Steady-state RMS across 250ms buckets: natural organic texture modulation (< 6 dB)
            // with zero baked-in startup swell or end fade-out dip.
            let bucket = MIXER_RATE as usize / 4;
            let mut min_db = f32::INFINITY;
            let mut max_db = f32::NEG_INFINITY;
            let mut bucket_dbs = Vec::new();
            for b in 0..(n / bucket) {
                let start = b * bucket * 2;
                let slice = &clip.samples[start..start + bucket * 2];
                let rms = (slice.iter().map(|x| x * x).sum::<f32>() / slice.len() as f32).sqrt();
                let db = 20.0 * (rms + 1e-12).log10();
                min_db = min_db.min(db);
                max_db = max_db.max(db);
                bucket_dbs.push(db);
            }
            let mean_db = bucket_dbs.iter().sum::<f32>() / bucket_dbs.len() as f32;
            assert!(
                max_db - min_db < 6.0,
                "{label} RMS variation too large ({min_db:.2}..{max_db:.2} dB)"
            );
            assert!(
                (bucket_dbs[0] - mean_db).abs() < 4.0
                    && (bucket_dbs[bucket_dbs.len() - 1] - mean_db).abs() < 4.0,
                "{label} head/tail RMS deviates from mean {mean_db:.2} dB: head={:.2}, tail={:.2}",
                bucket_dbs[0],
                bucket_dbs[bucket_dbs.len() - 1]
            );

            // Simulate full MixerCore playback: 250ms fade-in + 2 full loops + 300ms fade-out.
            let mut mixer = MixerCore::new();
            let clip_arc = Arc::new(clip);
            mixer.start_bed(Arc::clone(&clip_arc), 0.72, None);

            let block_frames = 512;
            let mut block = vec![0.0_f32; block_frames * 2];
            let play_frames = BED_FADE_IN_FRAMES + n * 2;
            let mut rendered = Vec::with_capacity((play_frames + BED_FADE_OUT_FRAMES + 2048) * 2);

            let mut frames_done = 0;
            while frames_done < play_frames {
                assert!(mixer.render_into(&mut block));
                rendered.extend_from_slice(&block);
                frames_done += block_frames;
            }
            mixer.stop_bed();
            while mixer.render_into(&mut block) {
                rendered.extend_from_slice(&block);
            }
            // Append one final silent tail block so fade-out lands cleanly on 0.0.
            rendered.extend_from_slice(&block);

            // Verify zero NaN/Inf, clean startup from ~0.0, and zero glitch jumps across full render.
            assert!(rendered.iter().all(|s| s.is_finite()));
            assert!(
                rendered[0].abs() < 1e-4 && rendered[1].abs() < 1e-4,
                "{label} first rendered frame did not start silently: ({}, {})",
                rendered[0],
                rendered[1]
            );
            let render_frames = rendered.len() / 2;
            for i in 1..render_frames {
                let dl = (rendered[i * 2] - rendered[(i - 1) * 2]).abs();
                let dr = (rendered[i * 2 + 1] - rendered[(i - 1) * 2 + 1]).abs();
                assert!(
                    dl.max(dr) <= max_interior_step * 1.25 + 2e-4,
                    "{label} rendered discontinuity at frame {i}: {} > {}",
                    dl.max(dr),
                    max_interior_step
                );
            }

            // Verify paired reveal sting mixes cleanly over the 300ms bed fade-out to idle.
            let mut reveal_mixer = MixerCore::new();
            reveal_mixer.start_bed(Arc::clone(&clip_arc), 0.72, None);
            reveal_mixer.render_into(&mut block);
            reveal_mixer.stop_bed();
            reveal_mixer.push_voice(Arc::new(reveal_clip), 1.0, 0.88);
            let mut reveal_blocks = 0usize;
            while reveal_mixer.render_into(&mut block) {
                assert!(block.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
                reveal_blocks += 1;
                assert!(reveal_blocks < 500, "{label} reveal mix did not settle");
            }
            assert!(reveal_blocks > 10, "{label} reveal ended too abruptly");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mechanical_ghost_is_exact_clean_reverse_of_revive_and_old_asset_is_removed() {
        assert!(
            StudioAsset::GhostPaperBrush.embedded_m4a().is_none(),
            "GhostPaperBrush must be derived from RevivePaperBrush, not embedded separately"
        );
        assert!(
            StudioAsset::RevivePaperBrush.embedded_m4a().is_some(),
            "RevivePaperBrush must remain embedded"
        );
        let ghost_file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets/sounds/ghost_paper_brush.m4a");
        assert!(
            !ghost_file.exists(),
            "old bad ghost_paper_brush.m4a asset must be deleted"
        );

        let revive = decode_asset(StudioAsset::RevivePaperBrush).expect("revive decodes");
        let ghost = decode_asset(StudioAsset::GhostPaperBrush).expect("ghost reverses revive");
        let n = revive.frames();
        assert_eq!(
            ghost.frames(),
            n,
            "ghost and revive must have identical length"
        );
        assert!(n >= 10_000, "unexpectedly short mechanical clip: {n}");
        assert!(ghost.samples.iter().all(|s| s.is_finite()));
        assert!(revive.samples.iter().all(|s| s.is_finite()));

        // Strict click-free zero-edge fade on reversed Ghost clip.
        assert_eq!(ghost.samples[0], 0.0, "ghost left frame 0 must be 0.0");
        assert_eq!(ghost.samples[1], 0.0, "ghost right frame 0 must be 0.0");
        assert_eq!(
            ghost.samples[(n - 1) * 2],
            0.0,
            "ghost left final frame must be 0.0"
        );
        assert_eq!(
            ghost.samples[(n - 1) * 2 + 1],
            0.0,
            "ghost right final frame must be 0.0"
        );

        // Near-zero DC offset on both channels.
        for (label, clip) in [("revive", &revive), ("ghost", &ghost)] {
            let mut sum_l = 0.0_f64;
            let mut sum_r = 0.0_f64;
            for f in clip.samples.as_chunks::<2>().0 {
                sum_l += f64::from(f[0]);
                sum_r += f64::from(f[1]);
            }
            let dc_l = (sum_l / n as f64).abs();
            let dc_r = (sum_r / n as f64).abs();
            assert!(
                dc_l < 1e-4 && dc_r < 1e-4,
                "{label} DC offset too high: L={dc_l:.2e} R={dc_r:.2e}"
            );
        }

        // Exact frame-by-frame reverse symmetry across the full interior outside the 3ms edge fade.
        let margin = REVERSE_EDGE_FADE_FRAMES;
        for i in margin..(n - margin) {
            let rev_i = n - 1 - i;
            assert!(
                (ghost.samples[i * 2] - revive.samples[rev_i * 2]).abs() < 1e-5,
                "left channel mismatch at frame {i}"
            );
            assert!(
                (ghost.samples[i * 2 + 1] - revive.samples[rev_i * 2 + 1]).abs() < 1e-5,
                "right channel mismatch at frame {i}"
            );
        }

        // Mirrored bucket RMS energy across 12 coarse buckets.
        let buckets = 12usize;
        let step = n / buckets;
        let bucket_rms = |clip: &PcmClip, b: usize| -> f32 {
            let slice = &clip.samples[(b * step * 2)..((b + 1) * step * 2)];
            (slice.iter().map(|x| x * x).sum::<f32>() / slice.len() as f32).sqrt()
        };
        for b in 0..buckets {
            let g_rms = bucket_rms(&ghost, b);
            let r_rms = bucket_rms(&revive, buckets - 1 - b);
            assert!(
                (g_rms - r_rms).abs() < 0.01,
                "mirrored envelope bucket {b} diverged: ghost={g_rms:.4} revive={r_rms:.4}"
            );
        }
    }

    #[test]
    fn classic_ghost_and_revive_decode_cleanly_with_mirrored_direction() {
        let ghost = decode_asset(StudioAsset::ClassicGhost).expect("classic ghost decodes");
        let revive = decode_asset(StudioAsset::ClassicRevive).expect("classic revive decodes");
        let n = ghost.frames();
        assert_eq!(revive.frames(), n);
        assert_ne!(ghost.samples, revive.samples);

        for (label, clip) in [("classic_ghost", &ghost), ("classic_revive", &revive)] {
            assert!(clip.samples.iter().all(|s| s.is_finite()));
            let peak = clip.samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.08 && peak <= 0.45, "{label} peak={peak}");
            assert_eq!(clip.samples[0], 0.0);
            assert_eq!(clip.samples[(n - 1) * 2], 0.0);
            let dc = (clip.samples.iter().map(|&s| f64::from(s)).sum::<f64>()
                / clip.samples.len() as f64)
                .abs();
            assert!(dc < 1e-4, "{label} DC={dc:.2e}");
        }

        let centroid = |clip: &PcmClip| -> f64 {
            let mut w = 0.0_f64;
            let mut e_tot = 0.0_f64;
            let denom = (n - 1) as f64;
            for i in 0..n {
                let s = f64::from(clip.samples[i * 2]);
                let e = s * s;
                w += (i as f64 / denom) * e;
                e_tot += e;
            }
            w / e_tot.max(1e-12)
        };
        let cg = centroid(&ghost);
        let cr = centroid(&revive);
        assert!(
            cg < 0.46 && cr > 0.52,
            "expected mirrored centroids, got ghost={cg:.3} revive={cr:.3}"
        );
    }

    #[test]
    fn sound_assets_directory_has_zero_unused_files() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/sounds");
        let mut files: Vec<String> = std::fs::read_dir(&dir)
            .expect("assets/sounds exists")
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        files.sort();
        assert_eq!(
            files,
            vec![
                "beam_airy_silk_loop.m4a",
                "beam_airy_silk_reveal.m4a",
                "beam_prism_crystal_loop.m4a",
                "beam_prism_crystal_reveal.m4a",
                "beam_tactile_scanner_loop.m4a",
                "beam_tactile_scanner_reveal.m4a",
                "beam_warm_filament_loop.m4a",
                "beam_warm_filament_reveal.m4a",
                "cycle_mech_tick.wav",
                "revive_paper_brush.m4a",
            ]
        );
    }
}
