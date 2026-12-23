import os
from pathlib import Path
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[2] / "app/scripts/appimage-patchelf.sh"


class AppImagePatchelfTests(unittest.TestCase):
    def patched(self, *args):
        """What the script asks patchelf to do, or nothing."""
        with tempfile.TemporaryDirectory() as temp:
            fake = Path(temp) / "patchelf"
            fake.write_text('#!/bin/sh\nprintf "%s\\n" "$@"\n')
            fake.chmod(0o755)
            env = {**os.environ, "PATH": f"{temp}:{os.environ['PATH']}"}
            return subprocess.run([str(SCRIPT), *args], env=env, check=True, capture_output=True, text=True).stdout

    def test_static_runtime_is_left_as_it_is(self):
        self.assertEqual(self.patched("--set-rpath", "$ORIGIN", "/a b/usr/lib/Sonata/runtime/herdr"), "")

    def test_other_files_are_patched_with_the_same_arguments(self):
        args = ["--set-rpath", "$ORIGIN/../lib", "/a b/usr/bin/sonata"]
        self.assertEqual(self.patched(*args).splitlines(), args)


if __name__ == "__main__":
    unittest.main()
