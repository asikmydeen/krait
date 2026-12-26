#!/usr/bin/env python3
"""two.py IN.c OUT.c: the check of an index against both lengths with two comparisons."""
import re
import sys

s = open(sys.argv[1]).read()
a = re.compile(r"    int64_t n = v->v_len < v->v_buf\.len \? v->v_len : v->v_buf\.len;\n    if \(!krait_in\(i, n\)\) krait_outside\((\"[^\"]*\"), i, n, fn, line\);\n")
s, n = a.subn(r"    int64_t n = v->v_len, m = v->v_buf.len;\n    if (!krait_in(i, n) || !krait_in(i, m)) krait_outside(\1, i, n < m ? n : m, fn, line);\n", s)
print(n, "checks", file=sys.stderr)
open(sys.argv[2], "w").write(s)
