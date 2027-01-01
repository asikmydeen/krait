"""Synchronous u32 map bindings for a trusted Saanru compute library."""
import ctypes as c
from array import array
from threading import Lock

_gate = Lock()
_u32 = c.c_uint32
_ptr = c.POINTER(_u32)


class Compute:
    def __init__(self, path):
        lib = self._lib = c.CDLL(str(path))
        lib.saanru_compute_output_bytes.argtypes = [_u32]
        lib.saanru_compute_output_bytes.restype = c.c_size_t
        lib.saanru_compute_run.argtypes = [
            _ptr, _u32, c.c_void_p, c.c_size_t, c.POINTER(c.c_char), c.c_size_t
        ]
        lib.saanru_compute_run.restype = c.c_int
        lib.saanru_compute_shutdown.argtypes = []
        lib.saanru_compute_shutdown.restype = None
        if lib.saanru_compute_output_bytes(1) != 4:
            raise ValueError("expected a u32 map library")

    def map_into(self, source, dest):
        for buf in (source, dest):
            if type(buf) is not array or buf.typecode != "I" or buf.itemsize != 4:
                raise TypeError("expected array('I') with 32-bit items")
        # Export both buffers before measuring them so resizing is impossible.
        with _gate, memoryview(source) as src, memoryview(dest) as dst:
            n = len(src)
            if n > 0xFFFFFFFF or len(dst) < n:
                raise ValueError("invalid length or output capacity")
            size = self._lib.saanru_compute_output_bytes(n)
            if size != src.nbytes:
                raise ValueError("unexpected output size")
            error = c.create_string_buffer(1024)
            if self._lib.saanru_compute_run(
                (_u32 * n).from_buffer(src), n, (_u32 * n).from_buffer(dst),
                size, error, len(error)
            ):
                raise RuntimeError(error.value.decode(errors="replace") or "compute failed")

    def shutdown(self):
        with _gate:
            self._lib.saanru_compute_shutdown()
