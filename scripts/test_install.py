#!/usr/bin/env python3
"""Self-test for `scripts/package-linux.sh` and the Linux path of `install.sh`.

Packages stand-in binaries, then installs them into a scratch HOME. `uname` and `curl` are
stubbed, so it runs on macOS and Linux and never uses the network.
"""

from __future__ import annotations

import hashlib
import os
import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
VERSION = re.search(r'^version = "(.+)"', (ROOT / "Cargo.toml").read_text(), re.M).group(1)
APP_ID = "dev.iurysouza.thoughtbox"


class LinuxInstall(unittest.TestCase):
    def setUp(self) -> None:
        self.dir = pathlib.Path(tempfile.mkdtemp(prefix="tbx install "))
        self.addCleanup(shutil.rmtree, self.dir)
        self.home = self.dir / "home"
        self.stubs = self.dir / "stubs"
        self.release = self.dir / "release"
        for d in (self.home, self.stubs, self.release):
            d.mkdir()
        self.set_uname("Linux", "x86_64")
        # `curl -o FILE URL` copies from the fake release; any other call is the API.
        self.stub(
            "curl",
            f"""out=; url=
while [ $# -gt 0 ]; do
  case "$1" in -o) out=$2; shift;; -H) shift;; http*) url=$1;; esac; shift
done
echo "$url" >> '{self.dir}/urls'
if [ -n "$out" ]; then cp '{self.release}'/"${{url##*/}}" "$out"
else echo '{{"tag_name": "v{VERSION}"}}'; fi""",
        )

    def stub(self, name: str, body: str) -> None:
        path = self.stubs / name
        path.write_text(f"#!/bin/sh\n{body}\n")
        path.chmod(0o755)

    def set_uname(self, system: str, machine: str) -> None:
        self.stub("uname", f'case "$1" in -s) echo {system};; -m) echo {machine};; esac')

    def run_script(self, script: str, *args: str, **env: str) -> subprocess.CompletedProcess:
        keep = {k: v for k, v in os.environ.items() if not k.startswith(("THOUGHTBOX_", "XDG_"))}
        path = f"{self.stubs}:{os.environ['PATH']}"
        return subprocess.run(
            [str(ROOT / script), *args],
            env={**keep, "HOME": str(self.home), "PATH": path, **env},
            capture_output=True,
            text=True,
        )

    def package(self, arch: str = "x86_64") -> pathlib.Path:
        bins = self.dir / "bins"
        bins.mkdir(exist_ok=True)
        for name in ("thoughtbox", "thoughtbox-app"):
            (bins / name).write_text(f"#!/bin/sh\necho {name}\n")
        # The stand-ins are scripts, which dpkg-shlibdeps would reject.
        self.stub("dpkg-shlibdeps", "echo 'shlibs:Depends=libc6'")
        done = self.run_script(
            "scripts/package-linux.sh", "--bin-dir", str(bins), THOUGHTBOX_DIST_DIR=str(self.release)
        )
        self.assertEqual(done.returncode, 0, done.stderr)
        archive = self.release / f"thoughtbox-{VERSION}-linux-{arch}.tar.gz"
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        (self.release / "SHA256SUMS-linux.txt").write_text(f"{digest}  {archive.name}\n")
        return archive

    def test_latest_release_installs_a_working_tree(self) -> None:
        for machine, arch in (("x86_64", "x86_64"), ("aarch64", "aarch64")):
            with self.subTest(machine):
                self.set_uname("Linux", machine)
                self.package(arch)
                # Twice: an upgrade goes over an existing install.
                for _ in range(2):
                    done = self.run_script("install.sh")
                    self.assertEqual(done.returncode, 0, done.stderr)
                prefix = self.home / ".local"
                for name in ("thoughtbox", "thoughtbox-app"):
                    out = subprocess.run([prefix / "bin" / name], capture_output=True, text=True)
                    self.assertEqual(out.stdout.strip(), name)
                desktop = (prefix / f"share/applications/{APP_ID}.desktop").read_text()
                self.assertIn(f'\nExec="{prefix}/bin/thoughtbox-app" %f\n', desktop)
                self.assertTrue(desktop.startswith("[Desktop Entry]\n"))
                icon = prefix / f"share/icons/hicolor/512x512/apps/{APP_ID}.png"
                self.assertTrue(icon.read_bytes().startswith(b"\x89PNG"))
                fonts = {p.name for p in (prefix / "share/thoughtbox/fonts").iterdir()}
                self.assertEqual(fonts, {p.name for p in (ROOT / "assets/fonts").iterdir()})
                self.assertFalse([p for p in prefix.rglob("*.new.*")])
                self.assertIn(f"v{VERSION}/thoughtbox-{VERSION}-linux-{arch}.tar.gz",
                              (self.dir / "urls").read_text())

    def test_a_wrong_checksum_installs_nothing(self) -> None:
        archive = self.package()
        done = self.run_script(
            "install.sh", THOUGHTBOX_LOCAL_ZIP=str(archive), THOUGHTBOX_LOCAL_SHA256="0" * 64
        )
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("SHA-256 mismatch", done.stderr)
        self.assertFalse((self.home / ".local/bin").exists())

    def test_a_local_archive_missing_from_the_sums_file_is_refused(self) -> None:
        archive = self.package()
        sums = self.release / "empty.txt"
        sums.write_text("")
        done = self.run_script(
            "install.sh", THOUGHTBOX_LOCAL_ZIP=str(archive), THOUGHTBOX_LOCAL_SHA256=str(sums)
        )
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("no checksum entry", done.stderr)

    def test_unsupported_machines_are_named(self) -> None:
        for system, machine, said in (
            ("Linux", "riscv64", "riscv64"),
            ("Darwin", "x86_64", "Apple Silicon"),
            ("FreeBSD", "x86_64", "FreeBSD"),
        ):
            self.set_uname(system, machine)
            done = self.run_script("install.sh")
            self.assertNotEqual(done.returncode, 0)
            self.assertIn(said, done.stderr)


if __name__ == "__main__":
    unittest.main()
