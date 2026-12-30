#!/bin/sh
set -eu
out=$1
case $(uname) in
    Darwin) set -- -x objective-c tests/ui/window/input.c -fobjc-arc -framework AppKit -framework CoreText -framework Metal -framework QuartzCore -framework CoreGraphics -framework UniformTypeIdentifiers -framework ImageIO ;;
    *) set -- tests/ui/window/input.c -lpthread -ldl -lm ;;
esac
"${CC:-cc}" -O1 -o "$out" "$@"
"$out"
