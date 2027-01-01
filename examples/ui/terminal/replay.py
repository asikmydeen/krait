"""Drive a real terminal window, including a child process and viewport change."""
import argparse
import contextlib
import fcntl
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

# The same PNG decoder used by the native rendering regressions.
sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "tests/ui/window"))
from remake import pixels

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('window', type=Path)
args = parser.parse_args()
with tempfile.TemporaryDirectory() as temp:
    prefix = Path(temp)
    sizes = prefix / 'sizes'
    shot = prefix / 'terminal.png'
    # Child records its controlling tty's sizes independently of the GUI renderer.
    script = ('stty -echo; sleep 0.25; stty size > "$1"; printf "PTY ready\\n"; '
              'IFS= read -r line; printf "received %s\\n" "$line"; stty size >> "$1"; '
              'printf "\\033[4;1H\\033[38;2;10;40;180;48;2;30;190;75mSTYLE\\033[0m\\033[4;2H"; exit 7')
    argv = [str(args.window.resolve()), '/bin/sh', '-c', script, 'fixture', str(sizes)]
    steps = ['wait 600','size 640 400','wait 350','click 50 383','type orchid','key 1',
             'wait 1200','read',f'shot {shot}','quit']
    env = dict(os.environ, SAANRU_UI_PLAY=';'.join(steps))
    if sys.platform == 'linux' and not env.get('DISPLAY'):
        argv = ['dbus-run-session', '--', 'xvfb-run', '-a', *argv]
        env['SAANRU_UI_SYSTEM'] = 'x11'
    editor = prefix / 'edit.txt'
    editor.write_text('cat\ndog\n')
    vim_steps = ['wait 650', 'click 30 20', 'key 7', 'key 9', 'type i', 'type XYZ',
                 'key 2', 'key 0 2 l', 'type :wq', 'key 1', 'wait 600', 'quit']
    vim = ['/usr/bin/vi', '-Nu', 'NONE', '-n', '-i', 'NONE', '-N', str(editor)]
    vim_argv = [*argv[:argv.index(str(args.window.resolve())) + 1], *vim]
    with contextlib.ExitStack() as stack:
        if sys.platform == 'darwin':
            lock = stack.enter_context(open('/tmp/saanru-window.lock', 'a'))
            fcntl.flock(lock, fcntl.LOCK_EX)
        result = subprocess.run(argv, capture_output=True, env=env, timeout=45)
        vim_result = subprocess.run(vim_argv, capture_output=True, env=dict(env, SAANRU_UI_PLAY=';'.join(vim_steps)), timeout=45)
    assert vim_result.returncode == 0 and editor.read_text() == 'cat\ndXYZog\n', (vim_result,editor.read_text())
    assert result.returncode == 0, result
    output = result.stdout.decode(errors='replace')
    assert 'received orchid' in output, (output,result.stderr)
    assert shot.stat().st_size > 1000 and shot.read_bytes()[:8] == b'\x89PNG\r\n\x1a\n'
    width, height, rgba = pixels(str(shot))
    # STYLE begins at column 0 of row 3. The block cursor swaps foreground
    # and background over the second letter, leaving its neighbours green.
    def sample(x, y):
        return rgba[round(y * height / 400)][round(x * width / 640)][:3]
    def near(rgb, expected):
        return all(abs(a-b) <= 8 for a,b in zip(rgb,expected))
    colors = [sample(x, 61) for x in (1, 10, 19)]
    assert near(colors[0],(30,190,75)) and near(colors[1],(10,40,180)) and near(colors[2],(30,190,75)), colors
    observed = sizes.read_text().splitlines()
    assert len(observed)==2 and observed[0]!=observed[1] and all(re.fullmatch(r'\d+ \d+',x) for x in observed), observed
    print('Vim moved down/right, inserted text, accepted Escape and Ctrl-L, and saved the edited file.')
    print('Terminal window selected, typed, submitted, painted and exposed the child output.')
    print('Child tty rows and columns before and after resize:', ' -> '.join(observed))
