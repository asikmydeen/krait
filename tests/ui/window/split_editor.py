"""A reader tracks both panes across edits and changes to the window's own panels."""

from pathlib import Path
import os
import re
import subprocess
import sys
import tempfile


def main():
    compiler = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as folder:
        app = Path(folder) / "split-editor"
        subprocess.run([compiler, "build", "examples/ui/split_editor/src/main.snru", "-o", app], check=True)
        play = ["size 900 560", "wait 300", "read focus Right pane", "read select Right pane=6+7",
                "read focus Left pane", "read select Left pane=0+0", "type My", "read focus Right pane", "read",
                "mark か", "read", "type 海", "read", "read press Undo", "read", "read press Redo", "read", "quit"]
        env = dict(os.environ, SAANRU_UI_PLAY=";".join(play), SAANRU_UI_SYSTEM="x11", XDG_RUNTIME_DIR=folder)
        proc = subprocess.run(["xvfb-run", "-a", app], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                              encoding="utf-8", timeout=60)
        pattern = r"AXTextArea Description=(Left|Right) pane Value=([^\n]*)\n SelectedTextRange=(\d+\+\d+)( focused)? at"
        got = re.findall(pattern, proc.stdout)
        want = []
        for value, selected in [("MyField journal", "8+7"), ("MyField journal", "8+7"), ("MyField 海", "9+0"),
                                ("MyField journal", "11+0"), ("MyField 海", "9+0")]:
            want.extend([("Left", value, "0+0", ""), ("Right", value, selected, " focused")])
        if proc.returncode or got != want:
            sys.exit(f"split editor exited {proc.returncode}\n{proc.stdout}")


if __name__ == "__main__":
    main()
