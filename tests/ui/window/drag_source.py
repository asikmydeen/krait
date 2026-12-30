#!/usr/bin/env python3
"""A window of GTK 3 whose files can be dragged, for `dragged.py`: the other side of Wayland and X11 as most programs of Linux have it.

usage: python3 drag_source.py PATH...
"""
import ctypes
import sys
from urllib.parse import quote

gtk = ctypes.CDLL("libgtk-3.so.0")
gobject = ctypes.CDLL("libgobject-2.0.so.0")
P, I = ctypes.c_void_p, ctypes.c_int
gtk.gtk_window_new.restype = gtk.gtk_event_box_new.restype = P
for name in ("gtk_window_set_title", "gtk_window_set_default_size", "gtk_window_move", "gtk_container_add", "gtk_widget_show_all", "gtk_drag_source_set", "gtk_drag_source_add_uri_targets", "gtk_selection_data_set_uris"):
    getattr(gtk, name).argtypes = {"gtk_window_set_title": [P, ctypes.c_char_p], "gtk_window_set_default_size": [P, I, I], "gtk_window_move": [P, I, I], "gtk_container_add": [P, P], "gtk_widget_show_all": [P],
                                   "gtk_drag_source_set": [P, I, P, I, I], "gtk_drag_source_add_uri_targets": [P], "gtk_selection_data_set_uris": [P, P]}[name]
gobject.g_signal_connect_data.argtypes = [P, ctypes.c_char_p, P, P, P, I]
GIVE = ctypes.CFUNCTYPE(None, P, P, P, ctypes.c_uint, ctypes.c_uint, P)
END = ctypes.CFUNCTYPE(None, P, P, P)
FAILED = ctypes.CFUNCTYPE(I, P, P, I, P)

uris = [("file://" + quote(p)).encode() for p in sys.argv[1:]]
if len(uris) == 2 and uris[0].endswith(b"/many"):
    uris = [uris[0] + b"/" + str(i).encode() for i in range(int(sys.argv[2].strip("/")))]
array = (ctypes.c_char_p * (len(uris) + 1))(*uris, None)


@GIVE
def give(widget, context, data, info, time, of):
    gtk.gtk_selection_data_set_uris(data, array)


@END
def end(widget, context, of):
    print("source: the end", flush=True)


@FAILED
def failed(widget, context, result, of):
    print("source: nobody took it", flush=True)
    return 1


gtk.gtk_init(None, None)
window, box = gtk.gtk_window_new(0), gtk.gtk_event_box_new()
gtk.gtk_window_set_title(window, b"Source")
gtk.gtk_window_set_default_size(window, 200, 200)
gtk.gtk_container_add(window, box)
# With the first button, to copy or to move.
gtk.gtk_drag_source_set(box, 1 << 8, None, 0, 2 | 4)
gtk.gtk_drag_source_add_uri_targets(box)
for name, f in ((b"drag-data-get", give), (b"drag-end", end), (b"drag-failed", failed)):
    gobject.g_signal_connect_data(box, name, ctypes.cast(f, P), None, None, 0)
gtk.gtk_window_move(window, 0, 0)
gtk.gtk_widget_show_all(window)
print("source: ready", flush=True)
gtk.gtk_main()
