//! `krait build --lib`: a shared library other languages can call.
//!
//! Every function of the root file whose signature C can express is exported
//! as `<library>_<function>`, next to a C header and a Python module. A runtime
//! error does not end the host process: the call returns zero and
//! `<library>_error()` holds the message until the next call.
//!
//! A `Buffer` of numbers crosses as a pointer and a count. `&Buffer` and `&mut
//! Buffer` are the caller's memory, used in place when nothing in the function
//! could keep or free it, and copied otherwise.

use crate::ast::*;

pub struct Exports {
    /// Wrappers, appended to the generated C.
    pub c: String,
    pub header: String,
    pub python: String,
    pub exported: Vec<String>,
    /// Functions left out, with the reason.
    pub skipped: Vec<(String, String)>,
}

/// A library name usable as a C and Python identifier.
pub fn identifier(stem: &str) -> String {
    let name: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{}", name)
    } else {
        name
    }
}

/// (C type, ctypes type, Python annotation)
fn types(t: &Type) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match t {
        Type::I8 => ("int8_t", "c_int8", "int"),
        Type::I16 => ("int16_t", "c_int16", "int"),
        Type::I32 => ("int32_t", "c_int32", "int"),
        Type::I64 => ("int64_t", "c_int64", "int"),
        Type::U8 => ("uint8_t", "c_uint8", "int"),
        Type::U16 => ("uint16_t", "c_uint16", "int"),
        Type::U32 => ("uint32_t", "c_uint32", "int"),
        Type::U64 => ("uint64_t", "c_uint64", "int"),
        Type::F32 => ("float", "c_float", "float"),
        Type::F64 => ("double", "c_double", "float"),
        Type::Bool => ("bool", "c_bool", "bool"),
        Type::Str | Type::String => ("const char*", "c_char_p", "str"),
        _ => return None,
    })
}

/// How a type crosses the boundary.
enum Pass {
    Plain,
    /// Elements of this type: borrowed, borrowed to be changed, or given away.
    Span(Type, Access),
}

#[derive(Clone, Copy, PartialEq)]
enum Access {
    Read,
    Write,
    Own,
}

/// A number that is stored the way C stores it.
fn element(t: &Type) -> bool {
    matches!(t, Type::I8 | Type::I16 | Type::I32 | Type::I64 | Type::U8 | Type::U16 | Type::U32 | Type::F32 | Type::F64)
}

fn buffer_of(t: &Type) -> Option<&Type> {
    match t {
        Type::App(n, args) if n == "Buffer" && args.len() == 1 && element(&args[0]) => Some(&args[0]),
        _ => None,
    }
}

fn param(t: &Type) -> Option<Pass> {
    if types(t).is_some() {
        return Some(Pass::Plain);
    }
    let (inner, access) = match t {
        Type::Ref(inner, true) => (&**inner, Access::Write),
        Type::Ref(inner, false) => (&**inner, Access::Read),
        _ => (t, Access::Own),
    };
    buffer_of(inner).map(|e| Pass::Span(e.clone(), access))
}

/// The element type when a function returns a `Buffer` or `Vec`.
fn result_span(t: &Type) -> Option<(Type, bool)> {
    if let Some(e) = buffer_of(t) {
        return Some((e.clone(), false));
    }
    let Type::Named(n) = t else { return None };
    [Type::I8, Type::I16, Type::I32, Type::I64, Type::U8, Type::U16, Type::U32, Type::F32, Type::F64]
        .into_iter()
        .find(|e| *n == format!("std::vec::Vec<{}>", e))
        .map(|e| (e, true))
}

/// The `array` module's letter for an element, and what else `memoryview` may
/// call it.
fn py_codes(t: &Type) -> (&'static str, &'static str) {
    match t {
        Type::I8 => ("b", "b"),
        Type::I16 => ("h", "h"),
        Type::I32 => ("i", "il"),
        Type::I64 => ("q", "qln"),
        Type::U8 => ("B", "Bc"),
        Type::U16 => ("H", "H"),
        Type::U32 => ("I", "IL"),
        Type::F32 => ("f", "f"),
        _ => ("d", "d"),
    }
}

/// Whether the program has functions that take a caller's memory, for which
/// `exports` needs to know what they do with it.
pub fn takes_spans(program: &Program) -> bool {
    program.items.iter().any(|i| matches!(i, Item::Fn(f) if f.params.iter().any(|(_, t)| matches!(param(t), Some(Pass::Span(..))))))
}

const PY_KEYWORDS: &[&str] = &[
    "and", "as", "assert", "async", "await", "class", "def", "del", "elif", "except", "finally", "from", "global", "import",
    "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "try", "with", "yield", "None", "True", "False",
];

fn py_name(n: &str) -> String {
    if PY_KEYWORDS.contains(&n) {
        format!("{}_", n)
    } else {
        n.to_string()
    }
}

/// `lib` is the library's identifier, `file` its file name, `c_name` the name
/// of a function in the generated C.
/// `graph` says what the functions may run, and is needed when `takes_spans`.
pub fn exports(program: &Program, lib: &str, file: &str, graph: Option<&crate::audit::Graph>) -> Exports {
    use crate::codegen_c::{c_name, mangle};
    let mut c = String::from("\n/* Exported functions. */\n#define KRAIT_EXPORT __attribute__((visibility(\"default\")))\n");
    c.push_str(&format!(
        "KRAIT_EXPORT const char* {0}_error(void) {{ return krait_failed ? krait_error_text : NULL; }}\n\
         KRAIT_EXPORT void {0}_free(void* p) {{ free(p); }}\n\
         static char* krait_give(const char* p, int64_t n) {{ char* out = malloc((size_t)n + 1); if (!out) krait_no_memory(); if (n) memcpy(out, p, (size_t)n); out[n] = 0; return out; }}\n\
         static inline void krait_span(const void* p, int64_t n, size_t size, const char* fn, const char* name, int at) {{\n\
         \x20   const char* why = n < 0 ? \"a negative length\" : n > (int64_t)1 << 47 ? \"too many elements\" : !p && n ? \"no memory but a length\" : (uintptr_t)p % size ? \"unaligned memory\" : NULL;\n\
         \x20   if (why) {{ char msg[160]; snprintf(msg, sizeof msg, \"`%s` was given %s\", name, why); krait_fail(\"bounds\", fn, msg, at); }}\n\
         }}\n\
         static krait_str krait_take(const char* s) {{ krait_str v; v.ptr = s ? s : \"\"; v.len = (int64_t)strlen(v.ptr); return v; }}\n",
        lib
    ));
    let guard = format!("{}_H", lib.to_uppercase());
    let mut header = format!(
        "/* Generated by `krait build --lib`. */\n#ifndef {0}\n#define {0}\n#include <stdbool.h>\n#include <stdint.h>\n#ifdef __cplusplus\nextern \"C\" {{\n#endif\n\n\
         /* Message of the runtime error that stopped this thread's last call, or\n   NULL. A call that failed returned zero. */\nconst char* {1}_error(void);\n\
         /* Frees memory returned by this library. */\nvoid {1}_free(void* p);\n\n",
        guard, lib
    );
    let mut python = format!(
        "\"\"\"Generated by `krait build --lib`.\"\"\"\n\nimport array as _array\nimport ctypes as _c\nimport os as _os\n\n\
         _lib = _c.CDLL(_os.path.join(_os.path.dirname(_os.path.abspath(__file__)), \"{0}\"))\n\
         _lib.{1}_error.restype = _c.c_char_p\n_lib.{1}_free.argtypes = [_c.c_void_p]\n_lib.{1}_free.restype = None\n\n\n\
         class KraitError(RuntimeError):\n    \"\"\"A runtime error inside Krait: overflow, bounds, contract, ...\"\"\"\n\n\n\
         def _int(v, lo, hi):\n    if not lo <= v <= hi:\n        raise OverflowError(f\"{{v}} is outside {{lo}}..={{hi}}\")\n    return v\n\n\n\
         def _text(s):\n    b = s.encode()\n    if 0 in b:\n        raise ValueError(\"string contains a NUL character\")\n    return b\n\n\n\
         def _span(v, ctype, codes, write):\n    m = memoryview(v)\n    if m.format.lstrip(\"@=<\") not in codes or m.itemsize != _c.sizeof(ctype):\n        raise TypeError(f\"expected elements of {{ctype.__name__}}, found format {{m.format!r}}\")\n\
         \x20   if write and m.readonly:\n        raise TypeError(\"the memory to write to is read-only\")\n    if not m.c_contiguous:\n        raise BufferError(\"the memory has gaps\")\n\
         \x20   n = m.nbytes // m.itemsize\n    if n == 0:\n        return None, 0, None\n    if m.readonly:\n        # ctypes only points into writable memory and bytes.\n        b = v if type(v) is bytes else m.tobytes()\n        return _c.cast(_c.c_char_p(b), _c.POINTER(ctype)), n, b\n\
         \x20   first = ctype.from_buffer(m)\n    return _c.byref(first), n, first\n\n\n\
         def _done(r):\n    e = _lib.{1}_error()\n    if e is not None:\n        raise KraitError(e.decode())\n    return r\n",
        file, lib
    );
    let mut exported = Vec::new();
    let mut skipped = Vec::new();
    for item in &program.items {
        let Item::Fn(f) = item else { continue };
        // A function that has the name of a builtin.
        let own = f.name.strip_prefix("self::").unwrap_or(&f.name);
        if f.is_extern || own == "main" || own.contains("::") || own.contains('<') || own.starts_with("test_") {
            continue;
        }
        if let Some((n, t)) = f.params.iter().find(|(_, t)| param(t).is_none()) {
            skipped.push((own.to_string(), format!("parameter `{}` has type `{}`", n, t)));
            continue;
        }
        let given = result_span(&f.ret);
        if f.ret != Type::Unit && types(&f.ret).is_none() && given.is_none() {
            skipped.push((own.to_string(), format!("it returns `{}`", f.ret)));
            continue;
        }
        if own == "error" || own == "free" {
            skipped.push((own.to_string(), format!("`{}_{}` is part of the library's interface", lib, own)));
            continue;
        }
        let text = matches!(f.ret, Type::Str | Type::String);
        let (ret, py_ret, py_ann) = match types(&f.ret) {
            // c_void_p keeps the pointer, which has to be freed.
            Some(_) if text => ("char*", "c_void_p", "str"),
            Some(t) => t,
            None if given.is_some() => ("void*", "c_void_p", if given.as_ref().unwrap().0 == Type::U8 { "bytes" } else { "_array.array" }),
            None => ("void", "None", "None"),
        };
        let mut list: Vec<String> = f
            .params
            .iter()
            .enumerate()
            .map(|(i, (_, t))| match param(t).unwrap() {
                Pass::Plain => format!("{} a{}", types(t).unwrap().0, i),
                Pass::Span(e, Access::Write) => format!("{} *a{i}, int64_t n{i}", types(&e).unwrap().0),
                Pass::Span(e, _) => format!("const {} *a{i}, int64_t n{i}", types(&e).unwrap().0),
            })
            .collect();
        if given.is_some() {
            list.push("int64_t *count".to_string());
        }
        let list = if list.is_empty() { "void".to_string() } else { list.join(", ") };
        let args: Vec<String> = f
            .params
            .iter()
            .enumerate()
            .map(|(i, (_, t))| match t {
                Type::Str => format!("krait_take(a{})", i),
                Type::String => format!("krait_string_from(krait_take(a{0}).ptr, krait_take(a{0}).len)", i),
                Type::U64 => format!("krait_fit((int64_t)a{}, 0, INT64_MAX, \"{}\", {})", i, own, f.span.code()),
                _ => match param(t).unwrap() {
                    Pass::Plain => format!("a{}", i),
                    Pass::Span(_, Access::Own) => format!("s{}", i),
                    Pass::Span(..) => format!("&s{}", i),
                },
            })
            .collect();
        // Before the call and after it. What a failed call leaves is freed with
        // everything else it allocated.
        let (mut before, mut after) = (String::new(), String::new());
        for (i, (n, t)) in f.params.iter().enumerate() {
            let Some(Pass::Span(e, access)) = param(t) else { continue };
            let (ct, m, at) = (types(&e).unwrap().0, mangle(&e.to_string()), f.span.code());
            let whole = mangle(&format!("Buffer<{}>", e));
            before.push_str(&format!("krait_span(a{i}, n{i}, sizeof({ct}), \"{}\", \"{n}\", {at}); ", own));
            let may = |what: &str| graph.is_none_or(|g| g.may_run(&c_name(&f.name), &format!("krait_{}_{}", what, whole)));
            // What separates threads looks at the count that Krait's own
            // buffers have.
            let counted = may("own") || may("alone");
            // Without a new reference to it, the caller's memory cannot outlive
            // the call; without a drop, nothing frees or replaces it.
            if access != Access::Own && !counted && !may("clone") && (access == Access::Read || !may("drop")) {
                before.push_str(&format!("krait_buf_{m} s{i} = {{ ({ct}*)a{i}, n{i} }}; "));
                continue;
            }
            before.push_str(&format!(
                "krait_buf_{m} s{i} = {{ n{i} ? krait_hdr_alloc(n{i} * (int64_t)sizeof({ct})) : NULL, n{i} }}; krait_copy(s{i}.data, a{i}, (size_t)n{i} * sizeof({ct})); "
            ));
            match access {
                Access::Own => {}
                Access::Read => {
                    before.push_str(&format!("void* h{i} = s{i}.data; "));
                    after.push_str(&format!("krait_hdr_drop(h{i}); "));
                }
                Access::Write => {
                    let msg = format!("`{}` was replaced by a buffer of another length, which does not fit the caller's memory", n);
                    after.push_str(&format!(
                        "if (s{i}.len != n{i}) krait_fail(\"bounds\", \"{}\", \"{msg}\", {at}); krait_copy(a{i}, s{i}.data, (size_t)n{i} * sizeof({ct})); krait_hdr_drop(s{i}.data); ",
                        own
                    ));
                }
            }
        }
        let call = format!("{}({})", c_name(&f.name), args.join(", "));
        let (body, fail) = match &f.ret {
            Type::Unit => (format!("{};", call), ""),
            t if given.is_some() => {
                let (e, vec) = given.as_ref().unwrap();
                let size = format!("(int64_t)sizeof({})", types(e).unwrap().0);
                let (rt, data, len) = if *vec {
                    (format!("krait_s_{}", mangle(&t.to_string())), "r.v_buf.data", "r.v_len")
                } else {
                    (format!("krait_buf_{}", mangle(&e.to_string())), "r.data", "r.len")
                };
                (format!("{rt} r = {call}; out = krait_give((const char*){data}, {len} * {size}); krait_hdr_drop({data}); if (count) *count = {len};"), "out")
            }
            Type::Str => (format!("krait_str r = {}; out = krait_give(r.ptr, r.len);", call), "out"),
            Type::String => (format!("krait_string r = {}; out = krait_give(r.ptr, r.len); krait_string_drop(r);", call), "out"),
            _ => (format!("out = {};", call), "out"),
        };
        let body = format!("{}{} {}", before, body, after);
        let slot = if fail.is_empty() { String::new() } else { format!("{} volatile out = 0; ", ret) };
        // What `after` finds may stop the call when there is a result already.
        let mut undo = String::new();
        if text || given.is_some() {
            undo.push_str("free((void*)out); ");
        }
        if !fail.is_empty() {
            undo.push_str("out = 0; ");
        }
        if given.is_some() {
            undo.push_str("if (count) *count = 0; ");
        }
        c.push_str(&format!(
            "KRAIT_EXPORT {ret} {lib}_{name}({list}) {{\n    {slot}jmp_buf here; jmp_buf* outer = krait_catch;\n    krait_call record; krait_call* before = krait_now; krait_call* call = krait_call_begin(&record);\n    bool volatile failed = false;\n    krait_now = call;\n    if (_setjmp(here) == 0) {{ krait_catch = &here; {body} }}\n    else {{ failed = true; {undo}}}\n    krait_catch = outer;\n    krait_now = before;\n    krait_failed = failed;\n    krait_call_leave(call, failed);\n    return {fail};\n}}\n",
            name = own
        ));

        let taken = |n: &str| f.params.iter().any(|(p, _)| p == n);
        let count_name = |n: &str| {
            let mut name = format!("{}_len", n);
            while taken(&name) {
                name.push('_');
            }
            name
        };
        let mut named: Vec<String> = f
            .params
            .iter()
            .map(|(n, t)| match param(t).unwrap() {
                Pass::Plain => format!("{} {}", types(t).unwrap().0, n),
                Pass::Span(e, a) => format!("{}{} *{}, int64_t {}", if a == Access::Write { "" } else { "const " }, types(&e).unwrap().0, n, count_name(n)),
            })
            .collect();
        if given.is_some() {
            named.push(format!("int64_t *{}", count_name("result")));
        }
        let ret = given.as_ref().map_or(ret.to_string(), |(e, _)| format!("{}*", types(e).unwrap().0));
        let named = if named.is_empty() { "void".to_string() } else { named.join(", ") };
        let mut notes: Vec<String> = f.doc.iter().map(|d| d.trim().to_string()).collect();
        notes.extend(f.requires.iter().map(|e| format!("requires {}", crate::check::expr_source(e))));
        notes.extend(f.ensures.iter().map(|e| format!("ensures {}", crate::check::expr_source(e))));
        if text || given.is_some() {
            notes.push(format!("Free the result with {}_free.", lib));
        }
        if !notes.is_empty() {
            header.push_str(&format!("/* {} */\n", notes.join("\n   ").replace("*/", "* /")));
        }
        header.push_str(&format!("{} {}_{}({});\n", ret, lib, own, named));

        let mut ctypes: Vec<String> = f
            .params
            .iter()
            .map(|(_, t)| match param(t).unwrap() {
                Pass::Plain => format!("_c.{}", types(t).unwrap().1),
                Pass::Span(e, _) => format!("_c.POINTER(_c.{}), _c.c_int64", types(&e).unwrap().1),
            })
            .collect();
        if given.is_some() {
            ctypes.push("_c.POINTER(_c.c_int64)".to_string());
        }
        let py_params: Vec<String> = f
            .params
            .iter()
            .map(|(n, t)| match types(t) {
                Some(t) => format!("{}: {}", py_name(n), t.2),
                // Anything with the buffer protocol.
                None => py_name(n),
            })
            .collect();
        let mut spans = String::new();
        let mut py_args: Vec<String> = f
            .params
            .iter()
            .enumerate()
            .map(|(i, (n, t))| match crate::check::int_type_range(t) {
                None if types(t).is_none() => {
                    let Some(Pass::Span(e, access)) = param(t) else { unreachable!() };
                    let write = if access == Access::Write { "True" } else { "False" };
                    // The last part keeps the memory alive during the call.
                    spans.push_str(&format!(
                        "    _p{i}, _n{i}, _k{i} = _span({}, _c.{}, \"{}\", {write})\n",
                        py_name(n), types(&e).unwrap().1, py_codes(&e).1
                    ));
                    format!("_p{i}, _n{i}")
                }
                Some((lo, hi)) => format!("_int({}, {}, {})", py_name(n), lo, hi),
                None if matches!(t, Type::Str | Type::String) => format!("_text({})", py_name(n)),
                None => py_name(n),
            })
            .collect();
        if given.is_some() {
            py_args.push("_c.byref(_n)".to_string());
            spans.push_str("    _n = _c.c_int64()\n");
        }
        let restype = if f.ret == Type::Unit { "None".to_string() } else { format!("_c.{}", py_ret) };
        python.push_str(&format!(
            "\n\n_lib.{lib}_{name}.argtypes = [{}]\n_lib.{lib}_{name}.restype = {restype}\n\n\ndef {}({}) -> {py_ann}:\n",
            ctypes.join(", "),
            py_name(own),
            py_params.join(", "),
            name = own
        ));
        if text || given.is_some() {
            notes.pop();
        }
        if !notes.is_empty() {
            python.push_str(&format!("    {:?}\n", notes.join("\n")));
        }
        python.push_str(&spans);
        let call = format!("_lib.{}_{}({})", lib, own, py_args.join(", "));
        if let Some((e, _)) = &given {
            let size = types(e).unwrap().1;
            let data = format!("(_c.c_char * (_n.value * _c.sizeof(_c.{}))).from_address(_r).raw", size);
            let value = if *e == Type::U8 { data } else { format!("_array.array(\"{}\", {})", py_codes(e).0, data) };
            python.push_str(&format!(
                "    _r = _done({})\n    try:\n        return {}\n    finally:\n        _lib.{}_free(_r)\n",
                call, value, lib
            ));
        } else if text {
            python.push_str(&format!(
                "    p = _done({})\n    try:\n        return _c.string_at(p).decode()\n    finally:\n        _lib.{}_free(p)\n",
                call, lib
            ));
        } else {
            python.push_str(&format!("    return _done({})\n", call));
        }
        exported.push(own.to_string());
    }
    header.push_str("\n#ifdef __cplusplus\n}\n#endif\n#endif\n");
    Exports { c, header, python, exported, skipped }
}
