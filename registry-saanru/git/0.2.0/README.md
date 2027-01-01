# Git working trees and patches

This native macOS/Linux package uses libgit2 1.x. Install its development headers and library
(`brew install libgit2` or `apt install libgit2-dev`). If your compiler does not search the
Homebrew prefix, pass `--cc-flags "-I/opt/homebrew/include -L/opt/homebrew/lib"`.

`git::status(path)` finds the repository containing a directory and returns a
`Result<Vec<git::Entry>, String>`. Each entry owns its relative path and the combined
`git_status_t` flags for index and worktree changes. It includes untracked files recursively
and excludes ignored files. A rename appears as a deletion and an addition.
`git::diff(path, before, after)` returns a unified patch for two texts. Equal inputs
produce an empty string. Paths and text must be free of NUL bytes.

Both operations run in the calling process. A complete example and comparison against the
Git executable live in [examples/git-status](../../../examples/git-status).
