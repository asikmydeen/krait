# For the test scripts: which programs with other languages in them this machine can run.
PYTHON_OK=0
if python3 -c 'import os, sys, sysconfig as s; v = s.get_config_var; sys.exit(sys.version_info < (3, 9) or not any(os.path.isfile(os.path.join(d, n)) for d in (v("LIBDIR") or "", os.path.join(v("LIBDIR") or "", v("MULTIARCH") or ""), v("PYTHONFRAMEWORKPREFIX") or "") for n in (v("INSTSONAME") or "", v("LDLIBRARY") or "") if n and not n.endswith(".a")))' 2>/dev/null; then
    PYTHON_OK=1
fi
NODE_OK=0
if node -e 'const [a, b] = process.versions.node.split(".").map(Number); process.exit(a > 20 || a === 20 && b >= 12 ? 0 : 1)' >/dev/null 2>&1; then
    NODE_OK=1
fi
RUST_OK=0
if rustc --version >/dev/null 2>&1; then
    RUST_OK=1
fi

# Whether the languages are there that a program needs, going by its name.
has_languages() {
    case "$1" in *python*) [ "$PYTHON_OK" -eq 1 ] || return 1 ;; esac
    case "$1" in *javascript*) [ "$NODE_OK" -eq 1 ] || return 1 ;; esac
    case "$1" in rust_*) [ "$RUST_OK" -eq 1 ] || return 1 ;; esac
}

# The C compiler flags that a program asks for.
cc_flags_of() { sed -n 's|^// cc-flags: *||p' "$1" | tr '\n' ' '; }
