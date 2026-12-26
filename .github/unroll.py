#!/usr/bin/env python3
"""unroll.py IN.c OUT.c: the loop of eight in krait_positions_of, unrolled."""
import sys

s = open(sys.argv[1]).read()
old = """        bool room = all - at >= 64;
        for (int64_t k = at; k < end; k += room ? 8 : 1)
            for (int j = 0; j < (room ? 8 : 1); j++) {
                out[k + j] = i + __builtin_ctzll(bits | UINT64_C(1) << 63);
                bits &= bits - 1;
            }
        at = end;
"""
new = """        if (all - at >= 64)
            for (int64_t k = at; k < end; k += 8)
#pragma GCC unroll 8
                for (int j = 0; j < 8; j++) {
                    out[k + j] = i + __builtin_ctzll(bits | UINT64_C(1) << 63);
                    bits &= bits - 1;
                }
        else for (int64_t k = at; k < end; k++, bits &= bits - 1) out[k] = i + __builtin_ctzll(bits);
        at = end;
"""
assert s.count(old) == 1
open(sys.argv[2], "w").write(s.replace(old, new))
