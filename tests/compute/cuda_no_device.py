"""Linux CUDA toolkit smoke test for hosts without an NVIDIA driver or GPU."""
import ctypes as ct
from pathlib import Path
import subprocess
import sys
import tempfile

compiler = Path(sys.argv[1]).resolve()
source = Path(__file__).resolve().parents[2] / 'examples/compute/pixels.snru'
with tempfile.TemporaryDirectory() as tmp:
    for op in ('map', 'sum', 'scan', 'zip'):
        name = 'blend,invert_byte' if op == 'zip' else 'green,invert_byte'
        cmd = [compiler, 'compute', source, '--backend', 'cuda', '--map', name, '--op', op]
        exe = Path(tmp) / op
        lib = exe.with_suffix('.so')
        subprocess.run([*cmd, '-o', exe], check=True)
        subprocess.run([*cmd, '--lib', '-o', lib], check=True)
        empty = subprocess.run([exe], input=b'', capture_output=True, check=True)
        assert empty.stdout == (bytes(8) if op == 'sum' else b'')
        run = subprocess.run([exe], input=bytes(8), capture_output=True)
        assert run.returncode == 2 and not run.stdout and b'CUDA:' in run.stderr, run
        dll = ct.CDLL(str(lib))
        compute = dll.saanru_compute_zip if op == 'zip' else dll.saanru_compute_run
        compute.argtypes = [ct.c_void_p, ct.c_uint32, ct.c_void_p, ct.c_size_t,
                            ct.c_char_p, ct.c_size_t]
        data = (ct.c_uint32 * 2)(1, 2)
        output = ct.c_uint64(123)
        error = ct.create_string_buffer(512)
        assert compute(data, 1, ct.byref(output), 8, error, len(error)) != 0
        assert error.value.startswith(b'CUDA:') and output.value == 123, error.value
        print(op, 'executable and library passed missing-device checks:', error.value.decode())
