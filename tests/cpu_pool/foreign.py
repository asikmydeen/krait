"""Exercise concurrent foreign callers and reentry from a pthread callback."""

import ctypes as c
import sys
from concurrent.futures import ThreadPoolExecutor
from threading import Lock

pool = c.CDLL(sys.argv[1])
u32 = c.c_uint32
callback = c.CFUNCTYPE(None, c.c_void_p, u32, u32)
pool.kr_parallel.argtypes = [u32, u32, u32, c.c_int, callback, c.c_void_p]
pool.kr_parallel.restype = c.c_int
pool.kr_shutdown.argtypes = []
pool.kr_shutdown.restype = None


def check(index):
    results = []
    lock = Lock()

    @callback
    def inner(ctx, begin, end):
        with lock:
            results.append((ctx, begin, end))

    @callback
    def outer(ctx, begin, end):
        if pool.kr_parallel(end - begin, 3, 1, 0, inner, ctx + begin):
            with lock:
                results.append(None)

    assert pool.kr_parallel(256, 4, 1, index % 2, outer, index) == 0
    assert sorted(i for base, lo, hi in results for i in range(base + lo, base + hi)) == list(
        range(index, index + 256)
    )


with ThreadPoolExecutor(max_workers=8) as executor:
    list(executor.map(check, range(1, 33)))
pool.kr_shutdown()
print("cpu_pool Python passed")
