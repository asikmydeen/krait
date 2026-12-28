#!/bin/sh
# Tries a `krait` binary the way a user has it: alone, outside of the repository. The
# release workflow does this with every binary before it publishes any.
#
# usage: sh tests/try.sh path/to/krait
set -eu
krait=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cd "$dir"
unset KRAIT_PATH 2>/dev/null || true

same() { # what, wanted, got
    if [ "$2" != "$3" ]; then
        printf 'FAIL: %s\n  want %s\n  got  %s\n' "$1" "$2" "$3" >&2
        exit 1
    fi
    echo "ok: $1"
}

"$krait" version
"$krait" new hello
cd hello
same "a new package" "hello from hello" "$("$krait" run)"

cat > src/shop.kr <<'EOF'
use std::vec::Vec;
use std::result::Result;

struct Item { name: String, cents: i64 }

fn parse(text: str) -> Result<Item, String> {
    let at = text.find("=");
    if at < 0 { return Result::Err(format("`{}` has no price", [str_from(text)])); }
    Result::Ok(Item { name: text.slice(0, at), cents: text.slice(at + 1, text.len()).to_int() })
}

fn total(items: &Vec<Item>) -> i64
    ensures { result >= 0 }
{
    let mut sum = 0;
    for item in items { sum += abs(item.cents); }
    sum
}

fn test_parse() {
    match parse("tea=450") {
        Result::Ok(item) => assert(item.cents == 450 && item.name == "tea", "tea"),
        Result::Err(why) => assert(false, why),
    }
}
EOF
cat > src/main.kr <<'EOF'
mod std;
mod shop;
use std::vec::Vec;
use std::result::Result;

fn main() -> Result<(), String> {
    let mut items = Vec::new();
    let mut names = Vec::new();
    for i in 1..arg_count() {
        let item = shop::parse(arg(i))?;
        names.push(item.name.upper());
        items.push(item);
    }
    names.sort();
    println(names.join(", "), shop::total(&items));
    Result::Ok(())
}
EOF
same "krait check" 0 "$("$krait" check >&2; echo $?)"
same "krait run" "CAKE, TEA 775" "$("$krait" run -- tea=450 cake=325)"
same "krait run --interp" "CAKE, TEA 775" "$("$krait" run --interp -- tea=450 cake=325)"
same "an error of the program" "error: \`tea\` has no price" "$("$krait" run -- tea 2>&1 | grep '^error')"
same "krait test" "1 test(s), 0 failed" "$("$krait" test | tail -n 1)"
same "krait fmt" "$(cat src/shop.kr)" "$("$krait" fmt src/shop.kr)"
same "krait guide" "# Krait in one page" "$("$krait" guide | head -n 1)"

case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*) echo "no native programs on Windows" ;;
    *)
        "$krait" build
        same "krait build" "CAKE, TEA 775" "$(./hello tea=450 cake=325)"
        ;;
esac

cat > src/turns.kr <<'EOF'
mod std;
use std::result::Maybe;
use std::task::Channel;

fn main() {
    let c: Channel<i64> = Channel::new(1);
    let from = c.clone();
    let first = async { match from.receive() { Maybe::Yes(n) => n, Maybe::No => 0 } };
    let second = async { sleep_ms(1); c.send(40); 2 };
    println(first.await + second.await);
}
EOF
same "tasks" "42" "$("$krait" run src/turns.kr)"
same "tasks in the interpreter" "42" "$("$krait" run --interp src/turns.kr)"

# A registry can be a folder, which needs no network.
mkdir ../registry
"$krait" new ../greet
cd ../greet
rm src/main.kr
echo 'fn hi(name: str) -> String { format("hi {}", [str_from(name)]) }' > src/lib.kr
cat > krait.toml <<'EOF'
[package]
name = "greet"
version = "1.2.0"
description = "Says hi"
license = "MIT"
EOF
same "krait publish" 0 "$("$krait" publish --registry ../registry >&2; echo $?)"
cd ../hello
printf '\n[registry]\nurl = "../registry"\n' >> krait.toml
same "krait search" "greet  1.2.0  Says hi" "$("$krait" search)"
same "krait install" "installed greet 1.2.0" "$("$krait" install greet)"
cat > src/main.kr <<'EOF'
mod greet;

fn main() { println(greet::hi("Ann")); }
EOF
same "a program with a package" "hi Ann" "$("$krait" run)"
