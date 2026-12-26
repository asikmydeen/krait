# Fresh and incremental command-line checks

This generated project has 32 modules each containing 64 leaves and one group function. With a main and an independent function the total is 2,082 functions. Every round starts a new project directory and a new Blood database. Each timed operation starts a fresh compiler process. Within each round the same database and sources carry over to the next command. The operations are a fresh check, an unchanged check, editing an unused function body, breaking a called signature and restoring that signature. The driver checks the exit status each time, and requires a diagnostic mentioning the bool argument when the caller breaks. It alternates the two compilers’ order over seven rounds.

From this directory, set KRAIT and BLOOD to the release executables.

```sh
python3 -B blood_check.py --krait "$KRAIT" --blood "$BLOOD" \
  --groups 32 --leaves 64 --rounds 7
```

The inputs exercise many small non-generic functions. Actual projects with foreign modules, large specializations or expensive proof searches can have different bottlenecks. Each compiler performs its own normal front-end checks. [Blood 0.0.24](https://github.com/anomalyco/blood/releases/tag/v0.0.24) · [Rust compiler performance tracking](https://github.com/rust-lang/rustc-perf)
