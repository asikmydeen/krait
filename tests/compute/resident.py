"""Verify exported resident calls in two concurrently loaded Metal libraries."""
import ctypes as c
from pathlib import Path
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[2]
compiler = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as tmp:
    libs = []
    for name in ['invert_byte', 'green']:
        path = Path(tmp) / (name + '.dylib')
        subprocess.run([compiler, 'compute', root / 'examples/compute/pixels.kr', '--map', name,
                        '--backend', 'metal', '--lib', '--max-elements', '3', '-o', path], check=True)
        libs.append(c.CDLL(str(path)))
    for lib,expected in zip(libs, [[255,254,0],[0,0,0]]):
        u, h, p = c.c_uint32, c.c_uint64, c.c_void_p
        for name, args in [('kr_metal_create', [u,p]), ('kr_metal_upload', [h,p,u]),
                           ('kr_compute_resident', [h,u]), ('kr_metal_download', [h,p,u]),
                           ('kr_metal_release', [h])]:
            getattr(lib, name).argtypes = args + [p,c.c_size_t]
        handle = h()
        error = c.create_string_buffer(512)
        err = [error, len(error)]
        data, out = (u*3)(0,1,255), (u*3)()
        assert lib.kr_metal_create(4, c.byref(handle), *err)
        assert not lib.kr_metal_create(3, c.byref(handle), *err), error.value
        try:
            assert lib.kr_compute_resident(handle, 1, *err)
            assert not lib.kr_metal_upload(handle, data, 3, *err)
            assert lib.kr_compute_resident(handle, 0, *err)
            assert lib.kr_compute_resident(handle, 257, *err)
            for repeat in [1,2]:
                assert not lib.kr_compute_resident(handle, repeat, *err), error.value
            assert not lib.kr_metal_download(handle, out, 3, *err)
            assert list(out) == expected
        finally:
            assert not lib.kr_metal_release(handle, *err)
        assert lib.kr_compute_resident(handle, 1, *err)
print('generated Metal resident libraries passed')
