#!/usr/bin/env python3
"""Self-tests for scripts/check_visual_goldens.py.

Verifies threshold evaluation, isolated HOME guards, manifest integrity,
non-mutation during verify mode, and synthetic 1-pixel regression detection
(including side-by-side + amplified diff PNG generation via pixel_diff).
"""

from __future__ import annotations

import io
import json
import pathlib
import struct
import tempfile
import unittest
import zlib
from contextlib import redirect_stderr, redirect_stdout
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import check_visual_goldens as cvg  # noqa: E402


def write_rgb_png(path: pathlib.Path, width: int, height: int, rgb: tuple[int, int, int], overrides: dict[tuple[int, int], tuple[int, int, int]] | None = None) -> None:
    """Write a minimal valid 8-bit RGB PNG using only Python stdlib."""
    overrides = overrides or {}
    raw = bytearray()
    for y in range(height):
        raw.append(0)  # PNG filter type 0 (None)
        for x in range(width):
            r, g, b = overrides.get((x, y), rgb)
            raw.extend((r, g, b))

    def chunk(tag: bytes, payload: bytes) -> bytes:
        crc = zlib.crc32(tag + payload) & 0xFFFFFFFF
        return struct.pack(">I", len(payload)) + tag + payload + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(raw))) + chunk(b"IEND", b"")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


class CheckVisualGoldensUnitTests(unittest.TestCase):
    def test_evaluate_metrics_passes_identical_and_minor_subpixel_jitter(self) -> None:
        ok, reasons = cvg.evaluate_metrics(
            {"diff_pixels": 0, "diff_pct": 0.0, "mae_255": 0.0, "max_channel_diff": 0},
            cvg.DEFAULT_THRESHOLDS,
        )
        self.assertTrue(ok)
        self.assertEqual(reasons, [])

        ok_jitter, reasons_jitter = cvg.evaluate_metrics(
            {"diff_pixels": 0, "diff_pct": 0.0, "mae_255": 0.005, "max_channel_diff": 2},
            cvg.DEFAULT_THRESHOLDS,
        )
        self.assertTrue(ok_jitter)
        self.assertEqual(reasons_jitter, [])

    def test_evaluate_metrics_rejects_single_pixel_perturbation(self) -> None:
        ok, reasons = cvg.evaluate_metrics(
            {"diff_pixels": 1, "diff_pct": 0.0001, "mae_255": 0.00002, "max_channel_diff": 12},
            cvg.DEFAULT_THRESHOLDS,
        )
        self.assertFalse(ok)
        joined = " ".join(reasons)
        self.assertIn("diff_pixels=1", joined)
        self.assertIn("max_channel_diff=12", joined)

    def test_evaluate_metrics_rejects_mae_drift(self) -> None:
        ok, reasons = cvg.evaluate_metrics(
            {"diff_pixels": 0, "diff_pct": 0.0, "mae_255": 0.05, "max_channel_diff": 2},
            cvg.DEFAULT_THRESHOLDS,
        )
        self.assertFalse(ok)
        self.assertTrue(any("mae=" in r for r in reasons))

    def test_isolated_env_strips_ai_keys_and_blocks_real_home(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            sandbox = pathlib.Path(td)
            job_home = sandbox / "home-00"
            job_home.mkdir()
            base_env = {
                "HOME": "/Users/someone",
                "OPENAI_API_KEY": "sk-secret",
                "ANTHROPIC_API_KEY": "sk-ant-secret",
                "THOUGHTBOX_API_KEY": "secret-tb",
                "WRITEON_API_KEY": "secret",
            }
            env = cvg.build_isolated_env(job_home, base_env=base_env)
            self.assertEqual(env["THOUGHTBOX_KEYCHAIN"], "off")
            self.assertEqual(env["SHELL"], "/usr/bin/false")
            self.assertNotIn("OPENAI_API_KEY", env)
            self.assertNotIn("ANTHROPIC_API_KEY", env)
            self.assertNotIn("THOUGHTBOX_API_KEY", env)
            self.assertNotIn("WRITEON_API_KEY", env)
            cvg.verify_isolated_env(env, sandbox, pathlib.Path("/Users/someone"))
            with self.assertRaises(RuntimeError):
                cvg.verify_isolated_env(
                    {**env, "HOME": "/Users/someone"},
                    sandbox,
                    pathlib.Path("/Users/someone"),
                )

    def test_screen_registry_has_unique_ids_and_valid_fixtures(self) -> None:
        ids = [s.screen_id for s in cvg.SCREENS]
        self.assertEqual(len(ids), len(set(ids)))
        self.assertGreaterEqual(len(ids), 18)
        with tempfile.TemporaryDirectory() as td:
            fixtures = cvg.write_fixtures(pathlib.Path(td), cvg.ROOT / "src" / "welcome.md")
            for spec in cvg.SCREENS:
                self.assertIn(spec.fixture, fixtures)

    def test_png_dimensions_reads_written_png(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            p = pathlib.Path(td) / "sample.png"
            write_rgb_png(p, 32, 18, (20, 24, 30))
            self.assertEqual(cvg.png_dimensions(p), (32, 18))

    def test_end_to_end_compare_catches_synthetic_one_pixel_perturbation(self) -> None:
        diff_bin = cvg.DEFAULT_DIFF_BIN
        if not diff_bin.exists():
            # When running check before build on a clean checkout, test the pure contract
            # using a tiny stub binary that implements pixel_diff's JSON output.
            self._run_synthetic_perturbation_with_stub()
            return
        self._run_synthetic_perturbation_with_real_pixel_diff(diff_bin)

    def _run_synthetic_perturbation_with_real_pixel_diff(self, diff_bin: pathlib.Path) -> None:
        spec = cvg.SCREENS[0]
        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            goldens = root / "goldens"
            actual = root / "actual"
            diffs = root / "diffs"

            golden_png = goldens / spec.filename
            actual_png = actual / spec.filename
            write_rgb_png(golden_png, 32, 24, (24, 26, 32))
            cvg.write_manifest(goldens, [spec])
            before_sha = cvg.sha256_file(golden_png)

            # 1. Identical actual passes with zero diff artifacts.
            write_rgb_png(actual_png, 32, 24, (24, 26, 32))
            ok, results, failures = cvg.run_compare([spec], goldens, actual, diffs, diff_bin)
            self.assertTrue(ok, f"expected identical PNGs to pass: {failures}")
            self.assertEqual(results[0]["diff_pixels"], 0)
            self.assertEqual(results[0]["max_channel_diff"], 0)

            # 2. Synthetic 1-pixel perturbation (+40 on R at (10, 10)) MUST fail loudly and emit diffs.
            write_rgb_png(actual_png, 32, 24, (24, 26, 32), overrides={(10, 10): (64, 26, 32)})
            ok2, results2, failures2 = cvg.run_compare([spec], goldens, actual, diffs, diff_bin)
            self.assertFalse(ok2, "synthetic 1-pixel perturbation must fail the visual golden gate")
            self.assertEqual(len(failures2), 1)
            self.assertEqual(results2[0]["diff_pixels"], 1)
            self.assertEqual(results2[0]["max_channel_diff"], 40)
            diff_png = pathlib.Path(results2[0]["diff_png"])
            sbs_png = pathlib.Path(results2[0]["side_by_side_png"])
            self.assertTrue(diff_png.is_file(), f"expected amplified diff PNG at {diff_png}")
            self.assertTrue(sbs_png.is_file(), f"expected side-by-side PNG at {sbs_png}")
            self.assertEqual(cvg.png_dimensions(sbs_png), (32 * 3 + 8, 24 + 6))

            # 3. Verify mode NEVER mutates canonical goldens.
            self.assertEqual(cvg.sha256_file(golden_png), before_sha)

            # 4. Dimension mismatch fails loudly.
            write_rgb_png(actual_png, 30, 24, (24, 26, 32))
            ok3, _, failures3 = cvg.run_compare([spec], goldens, actual, diffs, diff_bin)
            self.assertFalse(ok3)
            self.assertIn("dimension mismatch", failures3[0]["error"])

            # 5. Missing golden fails loudly.
            golden_png.unlink()
            ok4, _, failures4 = cvg.run_compare([spec], goldens, actual, diffs, diff_bin)
            self.assertFalse(ok4)
            self.assertIn("missing golden", failures4[0]["error"])

    def _run_synthetic_perturbation_with_stub(self) -> None:
        spec = cvg.SCREENS[0]
        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            goldens = root / "goldens"
            actual = root / "actual"
            diffs = root / "diffs"
            stub = root / "pixel_diff_stub.py"
            stub.write_text(
                "#!/usr/bin/env python3\n"
                "import json, pathlib, sys\n"
                "ref, act = pathlib.Path(sys.argv[1]).read_bytes(), pathlib.Path(sys.argv[2]).read_bytes()\n"
                "same = ref == act\n"
                "for flag in ('--diff-out', '--side-by-side'):\n"
                "    if flag in sys.argv:\n"
                "        p = pathlib.Path(sys.argv[sys.argv.index(flag) + 1])\n"
                "        p.parent.mkdir(parents=True, exist_ok=True)\n"
                "        p.write_bytes(ref)\n"
                "print(json.dumps({'width': 32, 'height': 24, 'full_frame': {\n"
                "    'diff_pixels': 0 if same else 1,\n"
                "    'diff_pct': 0.0 if same else 0.1302,\n"
                "    'mae_255': 0.0 if same else 0.017,\n"
                "    'max_channel_diff': 0 if same else 40,\n"
                "}}))\n",
                encoding="utf-8",
            )
            stub.chmod(0o755)

            golden_png = goldens / spec.filename
            actual_png = actual / spec.filename
            write_rgb_png(golden_png, 32, 24, (24, 26, 32))
            cvg.write_manifest(goldens, [spec])
            write_rgb_png(actual_png, 32, 24, (24, 26, 32), overrides={(10, 10): (64, 26, 32)})
            ok, results, failures = cvg.run_compare([spec], goldens, actual, diffs, stub)
            self.assertFalse(ok)
            self.assertEqual(len(failures), 1)
            self.assertEqual(results[0]["diff_pixels"], 1)
            self.assertTrue(pathlib.Path(results[0]["side_by_side_png"]).is_file())

    def test_cli_json_no_capture_fails_on_missing_golden(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            stub = root / "pixel_diff"
            stub.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
            stub.chmod(0o755)
            out, err = io.StringIO(), io.StringIO()
            with redirect_stdout(out), redirect_stderr(err):
                code = cvg.main([
                    "--no-capture",
                    "--only", cvg.SCREENS[0].screen_id,
                    "--goldens-dir", str(root / "goldens"),
                    "--actual-dir", str(root / "actual"),
                    "--diff-dir", str(root / "diffs"),
                    "--diff-bin", str(stub),
                    "--json",
                ])
            self.assertEqual(code, 1)
            payload = json.loads(out.getvalue())
            self.assertFalse(payload["ok"])
            self.assertEqual(payload["failed"], 1)

    def test_update_mode_writes_manifest_and_only_preserves_existing_entries(self) -> None:
        spec0, spec1 = cvg.SCREENS[0], cvg.SCREENS[1]
        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            goldens = root / "goldens"
            write_rgb_png(goldens / spec0.filename, 32, 24, (10, 20, 30))
            write_rgb_png(goldens / spec1.filename, 32, 24, (40, 50, 60))
            manifest = cvg.write_manifest(goldens, [spec0, spec1])
            self.assertEqual(sorted(manifest["screens"].keys()), [spec0.screen_id, spec1.screen_id])
            sha1_before = manifest["screens"][spec1.screen_id]["sha256"]

            # Partial update of spec0 preserves spec1 in manifest.json.
            write_rgb_png(goldens / spec0.filename, 32, 24, (15, 25, 35))
            updated = cvg.write_manifest(goldens, [spec0], existing=manifest)
            self.assertEqual(sorted(updated["screens"].keys()), [spec0.screen_id, spec1.screen_id])
            self.assertEqual(updated["screens"][spec1.screen_id]["sha256"], sha1_before)
            self.assertNotEqual(
                updated["screens"][spec0.screen_id]["sha256"],
                manifest["screens"][spec0.screen_id]["sha256"],
            )


if __name__ == "__main__":
    unittest.main()
