#!/bin/sh
set -eu
compiler=${1:?pass the path to saanru}
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
adapters="$root/runtime/adapters"
build=$(mktemp -d "$here/build.XXXXXXXX")
trap 'rm -rf "$build"' EXIT
case $(uname -s) in
    Darwin) ext=dylib; addon="-bundle -undefined dynamic_lookup" ;;
    Linux) ext=so; addon="-shared" ;;
    *) echo "requires macOS or Linux" >&2; exit 1 ;;
esac
lib="$build/libpixels.$ext"
"$compiler" compute "$root/examples/compute/pixels.snru" --map intensity --lib \
    --backend cpu --workers 2 --grain 1 --max-elements 4 -o "$lib"
link="-Wl,-rpath,$build"
"${CC:-cc}" -std=c11 -Wall -Wextra -Werror -I"$adapters" "$here/pixels.c" \
    -L"$build" -lpixels "$link" -o "$build/c"
"$build/c"
echo "C passed"
"${CXX:-c++}" -std=c++17 -Wall -Wextra -Werror -I"$adapters" "$here/pixels.cpp" \
    -L"$build" -lpixels "$link" -o "$build/cpp"
"$build/cpp"
echo "C++ passed"
rustc --edition=2021 "$here/pixels.rs" -L "native=$build" -l dylib=pixels \
    -C "link-arg=$link" -o "$build/rust"
"$build/rust"
echo "Rust passed"
PYTHONPATH="$adapters" python3 -B "$here/pixels.py" "$lib"
echo "Python passed"
headers=${NODE_INCLUDE:-$(node -p 'require("path").resolve(process.execPath, "../../include/node")')}
"${CC:-cc}" -std=c11 -Wall -Wextra -Werror -pthread -fPIC $addon -I"$headers" \
    "$adapters/node.c" -L"$build" -lpixels "$link" -o "$build/pixels.node"
node "$here/pixels.js" "$build/pixels.node"
echo "Node passed"
for op in sum scan; do
    "$compiler" compute "$root/examples/compute/pixels.snru" --map intensity --lib \
        --op "$op" --backend cpu --workers 2 --grain 1 -o "$build/lib$op.$ext"
    "${CC:-cc}" -std=c11 -Wall -Wextra -Werror -I"$adapters" "$here/reduce.c" \
        -L"$build" "-l$op" "$link" -o "$build/reduce"
    "$build/reduce" "$op"
    echo "C $op passed"
done
