"""Compare a libgit2-backed Saanru status and text patch with Git in an isolated repository."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

binary = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory(prefix="saanru-git-") as directory:
    repo = Path(directory)
    env = dict(os.environ, GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, LC_ALL="C")

    def git(*args, status=0):
        result = subprocess.run(["git", *args], cwd=repo, env=env, capture_output=True)
        assert result.returncode == status, result.stderr
        return result.stdout

    git("init", "-q")
    (repo / "tracked").write_text("one\n")
    (repo / "gone").write_text("old")
    git("add", ".")
    git("-c", "user.name=test", "-c", "user.email=test@example.invalid", "commit", "-qm", "one")
    assert subprocess.check_output([binary, repo]) == b""
    (repo / "tracked").write_text("two\n")
    git("add", "tracked")
    (repo / "tracked").write_text("three\n")
    (repo / "gone").unlink()
    (repo / "folder").mkdir()
    (repo / "folder" / "café.txt").write_text("text")
    (repo / "staged").write_text("new")
    git("add", "staged")
    bits = {b"MM": 2 | 256, b" D": 512, b"??": 128, b"A ": 1}
    entries = git("status", "--porcelain=v1", "--untracked-files=all", "-z").split(b"\0")[:-1]
    expected = sorted(str(bits[line[:2]]).encode() + b" " + line[3:] for line in entries)
    actual = subprocess.check_output([binary, repo / "folder"]).splitlines()
    assert sorted(actual) == expected, (actual, expected)

    for old, new in [("", "a\n"), ("old\n", "new\n"), ("á\nx", "á\ny"), ("same", "same")]:
        (repo / "before").write_text(old)
        (repo / "after").write_text(new)
        reference = git("diff", "--no-index", "--no-color", "--", "before", "after", status=int(old != new))
        patch = subprocess.check_output([binary, "--diff", old, new])
        # Paths at the front differ. Compare every byte of every hunk.
        assert reference[reference.find(b"@@ "):] == patch[patch.find(b"@@ "):], (reference, patch)
        assert bool(reference) == bool(patch)
    invalid = subprocess.run([binary, repo / "missing"], capture_output=True)
    assert invalid.returncode != 0 and invalid.stderr
    print("clean tree, four Git status combinations, four text patches and repository error passed")
