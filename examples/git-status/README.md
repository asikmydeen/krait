# Inspect changes

From this folder, build with `saanru build -o /tmp/saanru-status` and run
`/tmp/saanru-status path/to/repository`. Each line contains libgit2's combined status flags and
a relative path. Use `/tmp/saanru-status --diff "before" "after"` to generate a unified patch.
Run `python3 check.py /tmp/saanru-status` to compare output with Git on a disposable working tree.
Install the [Git package dependencies](../../registry-saanru/git/0.2.0) before building.
