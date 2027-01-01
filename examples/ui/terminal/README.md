# Terminal window

A native Saanru window hosts a child with its own controlling terminal. The child receives stdin, stdout and stderr through the PTY. libvterm interprets and retains its screen, including wide and combining characters, terminal control sequences and alternate-screen changes. The window exposes its visible text rows to the system accessibility tree.

On Linux install the Saanru native window dependencies and `libvterm-dev` version 0.3.x. On macOS install `libvterm` with Homebrew and point the compiler and linker at its prefix.

```sh
# macOS
prefix=$(brew --prefix libvterm)
saanru build examples/ui/terminal/src/main.snru --cc-flags "-I$prefix/include -L$prefix/lib" -o /tmp/saanru-terminal
saanru test examples/ui/terminal/check.snru --cc-flags "-I$prefix/include -L$prefix/lib"

# Linux
saanru build examples/ui/terminal/src/main.snru -o /tmp/saanru-terminal
saanru test examples/ui/terminal/check.snru
```

Run `/tmp/saanru-terminal` for an interactive `/bin/sh`, or pass a program and its arguments. Click the terminal output to send text directly as it is typed. Arrows, Ctrl-letter, Escape, Backspace, Enter and function keys go to the PTY using the active application cursor mode. The input field at the bottom provides an optional line editor. Earlier output pages through up to 500 history lines. Live output returns to the current screen. The viewport forwards new rows and columns to the child when the window resizes. Its native hosts estimate cell geometry from the 15 px font and 20 px line height.

The view draws foreground/background RGB spans, resolves the indexed palette, applies reverse video and paints the visible cursor in its cell. It supports direct input to shell and editor applications including Vim. Host Tab traversal, special mouse reporting, advanced typography and attributes such as blink/underline, OSC links/clipboard, and terminal graphics are outside this example’s supported interface. The PTY package can also be used on its own. [Child PTY API](../../../registry-saanru/pty/0.2.0) · [VT API](../../../registry-saanru/vt/0.2.0)

Run `python3 -B examples/ui/terminal/replay.py /tmp/saanru-terminal` on macOS or on Linux with Xvfb, Vulkan and D-Bus. It resizes the actual window, types a line, submits it to an isolated child, checks the child's before/after tty sizes and reads the resulting accessible text and checks decoded PNG pixels for the child’s truecolor background and cursor. A second replay uses the system Vim executable, moves with the arrow keys, inserts text, sends Escape and Ctrl-L, saves and verifies the file. The native Saanru tests independently verify split UTF-8 input, scrollback eviction, cursor movement, alternate-screen restoration, child descriptors, resize, missing executables, exit codes and reaping a child that ignores hangup.
