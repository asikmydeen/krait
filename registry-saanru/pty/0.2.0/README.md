# Child pseudoterminals

`pty::Child::start(&argv, rows, cols)` spawns an executable with the arguments supplied, in a new session with its own controlling terminal and `TERM=xterm-256color`. It passes arguments directly via `posix_spawnp`. The result reports executable, tty setup and argument errors before returning a handle.

`read()` returns raw bytes in a Saanru string. An empty read means that no bytes are available now. Use `eof()` to distinguish a drained and closed terminal. `write(bytes)` returns the number accepted, zero for backpressure or a negative number on failure. Retain and retry unwritten bytes. `resize(rows, cols)` updates the kernel window size and the foreground job receives SIGWINCH. `status()` returns −1 while the direct child is running, its exit status after exit, or 128 plus its terminating signal. Drain the master after the child exits to collect buffered output.

Dropping the handle closes the master and reaps the direct child. For a live child it signals its process group with SIGHUP, waits up to 100 ms and sends SIGKILL to the remaining group if the child still runs. A detached process that has created its own session has an independent lifetime. The package targets macOS and Linux. [Graphical terminal example](../../../examples/ui/terminal)
