# Widest TSV row repair

Give an agent the staged directory for one language in an isolated workspace.
It contains the same [task](TASK.md) and a two-file starter. Blood also needs a
package manifest. The grader, reference repair and case generator stay with the
evaluator. The grader reads each candidate's output as bytes and requires
successful exit and empty stderr. A failed build or a case exceeding five seconds
fails the submission.

From this directory, set the compiler paths if the binaries are outside PATH.
The tested toolchains are Krait 0.5.0, Blood 0.0.28 and Rust 1.98.1. The Python
grader uses the standard library and local compilers. Its author smoke test also
uses the POSIX `patch` command.

```sh
python3 -B grade.py --saanru /path/to/saanru --blood /path/to/blood --rust rustc smoke
python3 -B grade.py stage saanru /tmp/widest-saanru
python3 -B grade.py --saanru /path/to/saanru --seed 8107 grade saanru /tmp/widest-saanru
```

`stage` creates a new directory. To stage the other languages, use `blood` or
`rust`. Build the staged sources from the language directory using its native command.

| Language | Command |
| --- | --- |
| Saanru | `saanru build main.snru -o program` |
| Blood | `blood build --release -o program` |
| Rust | `rustc --edition=2021 -C overflow-checks=yes main.rs -o program` |

`smoke` verifies that each original starter fails separate delimiter and tie
cases and that each reference repair passes the whole corpus. The oracle counts
fields by splitting bytes, then takes the first row with the maximum width.
Cases include empty input, empty rows and fields, UTF-8, controls, wide and
long inputs, two-row combinations and seeded combinations. For a blinded trial,
choose and record a fresh seed before agents see their public workspace, use the
same seed for each language, and give only the evaluator access to this directory.
An agent with access to this repository can read the reference patch.

The smoke test measures the fixtures. Agent completion rate, token usage and
repair cost require separately collected attempts.
