#!/usr/bin/env python3
"""Tests for scripts/install.sh against a local fake release (no network).

Each case builds a release directory with a stand-in `ahsare` binary (a shell script that
prints a version line) and its SHA-256 file, then runs the installer with
AHSARE_RELEASE_BASE_URL pointing at it.
"""

import hashlib
import os
import platform
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
INSTALLER = ROOT / "scripts" / "install.sh"


def binary_name():
    system = {"Linux": "linux", "Darwin": "macos"}.get(platform.system())
    machine = {"x86_64": "x86_64", "amd64": "x86_64", "arm64": "arm64", "aarch64": "arm64"}.get(
        platform.machine().lower()
    )
    name = f"ahsare-{system}-{machine}"
    return name if name in ("ahsare-linux-x86_64", "ahsare-macos-arm64") else None


@unittest.skipIf(binary_name() is None, "installer only supports linux-x86_64 and macos-arm64")
class InstallerTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.release = Path(self.tmp.name) / "release"
        self.dest = Path(self.tmp.name) / "bin"
        self.release.mkdir()

    def tearDown(self):
        self.tmp.cleanup()

    def publish(self, version_line, checksum=None):
        name = binary_name()
        binary = self.release / name
        binary.write_text(f"#!/bin/sh\necho '{version_line}'\n")
        binary.chmod(0o755)
        digest = checksum or hashlib.sha256(binary.read_bytes()).hexdigest()
        (self.release / f"{name}.sha256").write_text(f"{digest}  {name}\n")

    def install(self, tag):
        env = dict(
            os.environ,
            AHSARE_VERSION=tag,
            AHSARE_INSTALL_DIR=str(self.dest),
            AHSARE_RELEASE_BASE_URL=self.release.as_uri(),
        )
        return subprocess.run(
            ["bash", str(INSTALLER)], env=env, capture_output=True, text=True, check=False
        )

    def test_pinned_tag_installs_matching_version(self):
        self.publish("ahsare 0.4.0-alpha.1 (commit 0123456789ab)")
        result = self.install("core-v0.4.0-alpha.1")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.dest / "ahsare").exists())

    def test_pinned_tag_rejects_a_different_version(self):
        self.publish("ahsare 0.4.0-alpha.10 (commit 0123456789ab)")
        result = self.install("v0.4.0-alpha.1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("expects version 0.4.0-alpha.1", result.stderr)
        self.assertFalse((self.dest / "ahsare").exists())

    def test_checksum_mismatch_installs_nothing(self):
        self.publish("ahsare 0.4.0-alpha.1", checksum="0" * 64)
        result = self.install("v0.4.0-alpha.1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("SHA-256 mismatch", result.stderr)
        self.assertFalse((self.dest / "ahsare").exists())

    def test_existing_install_is_kept_as_previous(self):
        self.publish("ahsare 0.4.0-alpha.1")
        self.assertEqual(self.install("v0.4.0-alpha.1").returncode, 0)
        self.publish("ahsare 0.4.0-alpha.2")
        result = self.install("v0.4.0-alpha.2")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.dest / "ahsare.previous").exists())


if __name__ == "__main__":
    unittest.main()
