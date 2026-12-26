# args

The command line of a program: flags, options with a value, other arguments, and a help text for all of
them. It is plain Krait, and works in `krait run --interp` too.

```sh
krait install args
```

```krait
// krait run examples/greet.kr -- --times 2 -u Ann Bob
mod std;
mod args;
use std::result::Result;

fn main() -> Result<(), String> {
    let cli = args::command("greet", "Greets people")
        .option("t", "times", "N", "how often").default("1")
        .option("", "word", "WORD", "the first word").default("Hello")
        .flag("u", "upper", "in capital letters")
        .argument("NAME", "who is greeted")
        .several("MORE", "more people");
    let given = cli.parse()?;
    if given.has("help") {
        println(cli.help());
        return Result::Ok(());
    }

    let mut names = given.all("NAME");
    names.extend(&given.all("MORE"));
    for i in 0..given.get_int("times")? {
        let line = format("{} {}!", [given.get_text("word")?, names.join(" and ")]);
        println(if given.has("upper") { line.upper() } else { line });
    }
    Result::Ok(())
}
```

```text
$ greet --times 2 -u Ann Bob
HELLO ANN AND BOB!
HELLO ANN AND BOB!
$ greet --help
Greets people

usage: greet [options] NAME [MORE...]

  NAME             who is greeted
  MORE             more people

  -t, --times N    how often (1 if not given)
      --word WORD  the first word (Hello if not given)
  -u, --upper      in capital letters
  -h, --help       show this text
$ greet --tims 3 Ann
error: there is no option `--tims`; did you mean `--times`?
usage: greet [options] NAME [MORE...]
```

## What there is

`args::command(name, about)` begins, and these add to it:

| Method | Adds |
|---|---|
| `flag(short, long, help)` | `-u`, `--upper`. `short` is one character, or `""` for none |
| `option(short, long, value, help)` | `-t 2`, `-t2`, `--times 2` or `--times=2`. `value` is what the help text calls it |
| `default(value)` | a value for the option just before, when it is not given |
| `argument(name, help)` | an argument that has to be there |
| `optional(name, help)` | one that can be left out |
| `several(name, help)` | any number of them, also none. It has to be the last |

`--help` and `-h` are there from the start. `cli.help()` is the text for them. The program prints it, as
above.

## What was given

`cli.parse() -> Result<Given, String>` reads the arguments of the program. Options have their long name,
without `--`, and arguments the name they got:

| Method of `Given` | Gives |
|---|---|
| `has(name) -> bool` | whether it was given, or has a default |
| `get_text(name) -> Result<String, String>`, `get_int`, `get_float` | its value. An error says that it is missing, or no number |
| `get(name) -> Maybe<String>` | its value, if there is one |
| `all(name) -> Vec<String>` | all values, of `several` or of an option that was given more than once |
| `count(name) -> i64` | how often it was given: 3 for `-vvv` |

If an option is given twice, the last value counts. A name that the command does not have is a mistake
in the program, and stops it.

## Good to know

- Options can stand before, between and after the other arguments. After `--` nothing is an option.
- `-xu` is `-x -u`, and `-xt2` is `-x -t 2`. `-` alone is an argument.
- `-5` is a number, not an option, unless there is an option `-5`.
- For a value that begins with `-`, write `--word=-x`. After `--word` it would be taken for an option that
  follows, and is an error.
- With `krait run`, the arguments for your program go after `--`.

## Subcommands

The first word decides, and each command reads the rest with `parse_words`:

```krait
mod std;
mod args;
use std::result::Result;

fn add(words: &std::vec::Vec<String>) -> Result<(), String> {
    let cli = args::command("todo add", "Adds an item").argument("TEXT", "what to do");
    let given = cli.parse_words(words)?;
    println(if given.has("help") { cli.help() } else { given.get_text("TEXT")? });
    Result::Ok(())
}

fn main() -> Result<(), String> {
    let words = args::words();
    if words.len() == 0 { return Result::Err(str_from("usage: todo add TEXT")); }
    let rest = words.slice(1, words.len());
    match words[0] {
        "add" => add(&rest),
        _ => Result::Err(format("there is no command `{}`", [words[0]])),
    }
}
```

## Not covered

- Short forms of long names, such as `--ti` for `--times`, options that exclude each other, and values
  from a fixed list.
- Values from the environment or a file, and completion in the shell.
- Long lines in the help text are not wrapped.

## Speed

One start of a program with three options and three arguments, up to its end:

| | | Time | Memory |
|---|---|---:|---:|
| Krait | this package, 0.1.2, with Krait 0.2.1 | 6.9 ms | 2 MB |
| Rust | `clap` 4.6.10 | 7.1 ms | 2 MB |
| Node.js | `parseArgs` of Node.js 24.22 | 30.2 ms | 51 MB |
| Python | `argparse` of Python 3.12 | 23.4 ms | 16 MB |

Nearly all of this is the start of the process and of the language.

These are whole programs, with their start: the median of 33 runs, and the most memory they had, on an
Apple M5 Pro. They are in
[benchmarks/packages](https://github.com/asikmydeen/krait/tree/main/benchmarks/packages), and
`python3 benchmarks/packages/bench.py args` runs them again.

## Tests

`krait test tests/args_test.kr`, in the folder of the package. 0.1.1 was also compared with `getopt` of
Python 3.12, on 60,000 random command lines. Both take the same ones and find the same values, except that
a value that was forgotten is an error here.

## Versions

- 0.1.2: the same code, with the numbers of Krait 0.2.1 under [Speed](#speed).
- 0.1.1: the same code, with the numbers under [Speed](#speed).
- 0.1.0: the first one.
