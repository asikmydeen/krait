# Inspect changes

From this folder, build with `krait build -o /tmp/krait-status` and run
`/tmp/krait-status path/to/repository`. Each line contains libgit2's combined status flags and
a relative path. Use `/tmp/krait-status --diff "before" "after"` to generate a unified patch.
Run `python3 check.py /tmp/krait-status` to compare output with Git on a disposable working tree.
Install the [Git package dependencies](../../registry/git/0.1.0) before building.
