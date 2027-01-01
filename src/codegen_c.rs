//! C backend for Saanru.
//!
//! Emits portable C11 that preserves Saanru's semantics: value semantics for
//! arrays and structs, checked indexing and arithmetic (unless fast mode),
//! and contracts at call boundaries. The interpreter remains the reference
//! semantics; `tests/run.sh` runs every program through both and diffs.

#[path = "foreign.rs"]
pub mod foreign;
#[path = "fork.rs"]
mod fork;
#[path = "gpu.rs"]
mod gpu;
#[path = "port.rs"]
pub mod port;
#[path = "matches.rs"]
mod matches;

use crate::ast::*;
use crate::check::{arith_result, function_of, Checked};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub struct COptions {
    pub check_contracts: bool,
    pub bounds_checks: bool,
    pub source_name: String,
    /// Memoize pure, self-recursive functions. Sound because Saanru has no
    /// global mutable state: a function that never prints is deterministic.
    pub memoize: bool,
    /// Run provably independent loops on several threads.
    pub parallel: bool,
    /// Appended for a library, which also has no `main` and hands runtime
    /// errors to its caller.
    pub library: Option<String>,
    /// Built for `saanru run`, whose errors show the source line; `Some(true)`
    /// prints them as JSON.
    pub run: Option<bool>,
    /// Built for `saanru test`: functions to run, each in its own process.
    pub tests: Option<Vec<String>>,
    pub test_records: Vec<Option<String>>,
    /// Whether these tests are linked with more than their own C, which their records depend on.
    pub tests_linked: bool,
    /// Functions whose calls may run on the GPU.
    pub gpu: Vec<String>,
    /// For WebAssembly, whose addresses have 32 bits.
    pub wasm: bool,
    /// For an iPhone or iPad, which encrypts connections by itself.
    pub for_phone: bool,
    /// Selected scalar C declarations that must be imports from the WebAssembly host.
    pub wasm_imports: Vec<String>,
    /// The functions that the program can get to, if the others are left out.
    pub only: Option<HashSet<String>>,
    pub guard_ids: Option<HashMap<(usize, &'static str), String>>,
}

impl Default for COptions {
    fn default() -> Self {
        COptions {
            check_contracts: true,
            bounds_checks: true,
            source_name: "program.snru".to_string(),
            memoize: false,
            parallel: false,
            library: None,
            run: None,
            tests: None,
            test_records: Vec::new(),
            tests_linked: false,
            gpu: Vec::new(),
            wasm: false,
            for_phone: false,
            wasm_imports: Vec::new(),
            only: None,
            guard_ids: None,
        }
    }
}

/// One C typedef, emitted only after everything it depends on.
struct Entity {
    name: String,
    code: String,
    deps: Vec<String>,
}

#[derive(Default)]
struct TypeRegistry {
    entities: Vec<Entity>,
    index: HashMap<String, usize>,
    /// Trait name -> sorted concrete type names that implement it.
    dyn_impls: HashMap<String, Vec<String>>,
    /// The languages that the program has objects of.
    langs: Vec<Lang>,
}

/// A temporary: `ctype name owner = init;`, where `owner` is what `CGen::owner` says.
#[derive(Clone)]
struct Temporary {
    ctype: String,
    name: String,
    owner: String,
    init: String,
}

impl Temporary {
    fn declared(&self) -> String {
        format!("{} {}{} = {};", self.ctype, self.name, self.owner, self.init)
    }
}

/// An index on the way to a place, see `CGen::look`.
struct Step<'a> {
    at: &'a Expr,
    idx: &'a Expr,
    /// Nobody has proved that it is inside.
    open: bool,
    /// It shows when the index is computed.
    shows: bool,
    /// C could look at it before it looks at those on the way there.
    apart: bool,
}

/// Temporaries hoisted out of one statement.
#[derive(Default, Clone)]
struct HoistFrame {
    decls: Vec<Temporary>,
    /// Drop calls, run after the statement body.
    drops: Vec<String>,
    /// Drop calls for values already computed but not yet handed to the
    /// expression that takes them: needed only when a later part of the
    /// statement leaves it.
    pending: Vec<String>,
    /// `pending` as it was when each of `decls` came.
    held: Vec<Vec<String>>,
}

/// Concrete type from its checked name (`String` is the one builtin).
fn type_from_name(name: &str) -> Type {
    if name == "String" {
        Type::String
    } else {
        Type::Named(name.to_string())
    }
}

impl TypeRegistry {
    /// Entity names this type's C declaration needs declared first.
    /// What it only points to is declared up front, so it may contain itself.
    fn deps_of(&mut self, t: &Type) -> Vec<String> {
        match t {
            Type::Ref(..) => Vec::new(),
            Type::Array(..) | Type::Fn(..) | Type::Dyn(_) => vec![self.ctype(t)],
            Type::Named(n) => vec![format!("saanru_s_{}", mangle(n))],
            Type::Tuple(items) => {
                let mut deps = Vec::new();
                for it in items {
                    deps.extend(self.deps_of(it));
                }
                deps
            }
            _ => Vec::new(),
        }
    }

    fn add(&mut self, name: String, code: String, deps: Vec<String>) {
        if self.index.contains_key(&name) {
            return;
        }
        self.index.insert(name.clone(), self.entities.len());
        self.entities.push(Entity { name, code, deps });
    }

    /// How an element of a `Buffer` is stored. Narrow integers take only their
    /// own width there; reading one gives the `int64_t` that `ctype` says, and
    /// what is written was already checked to fit.
    fn stored_ctype(&mut self, t: &Type) -> String {
        packed(t).map_or_else(|| self.ctype(t), str::to_string)
    }

    fn ctype(&mut self, t: &Type) -> String {
        match t {
            // One representation for every width but `u64`, whose values need all
            // 64 bits. The range of a narrower type is kept by `saanru_fit`, so
            // the interpreter and native code compute the same values.
            Type::U64 => "uint64_t".to_string(),
            Type::I8 | Type::I16 | Type::I32 | Type::I64 | Type::U8 | Type::U16 | Type::U32
            | Type::IntLit | Type::Never => "int64_t".to_string(),
            Type::F32 => "float".to_string(),
            Type::F64 => "double".to_string(),
            Type::Bool => "bool".to_string(),
            Type::Str => "saanru_str".to_string(),
            Type::CStr => "saanru_cstring".to_string(),
            Type::Ptr => "void*".to_string(),
            Type::Thread => "saanru_thread".to_string(),
            Type::Foreign(lang) => {
                if !self.langs.contains(lang) {
                    self.langs.push(*lang);
                }
                foreign::prefix(*lang).to_string()
            }
            Type::String => "saanru_string".to_string(),
            Type::Unit => "saanru_unit".to_string(),
            Type::Named(n) => format!("saanru_s_{}", mangle(n)),
            Type::Dyn(trait_name) => {
                let impls = self.dyn_impls.get(trait_name).cloned().unwrap_or_default();
                let name = format!("saanru_dyn_{}", mangle(trait_name));
                let mut members = String::new();
                let mut deps = Vec::new();
                for (i, ty_name) in impls.iter().enumerate() {
                    let ct = self.ctype(&type_from_name(ty_name));
                    deps.push(ct.clone());
                    let _ = writeln!(members, "        {} f{};", ct, i);
                }
                members.push_str("        char saanru_none;\n");
                let code = format!(
                    "typedef struct {{\n    int64_t tag;\n    union {{\n{}    }} u;\n}} {};",
                    members, name
                );
                self.add(name.clone(), code, deps);
                name
            }
            // Monomorphization runs before code generation; reaching here is a bug.
            Type::Param(n) => format!("saanru_param_{}", mangle(n)),
            Type::Open(n) => format!("saanru_open_{}", n),
            Type::App(base, args) if base == "Buffer" && args.len() == 1 => {
                let ec = self.stored_ctype(&args[0]);
                let name = format!("saanru_buf_{}", mangle(&args[0].to_string()));
                let code = format!("typedef struct {{ {}* data; int64_t len; }} {};", ec, name);
                self.add(name.clone(), code, Vec::new());
                name
            }
            Type::Tuple(items) => {
                let fields: Vec<String> = items.iter().map(|t| self.ctype(t)).collect();
                let name = format!("saanru_tup_{}", mangle(&t.to_string()));
                let mut body = String::new();
                for (i, f) in fields.iter().enumerate() {
                    let _ = writeln!(body, "    {} f{};", f, i);
                }
                let code = format!("typedef struct {{\n{}}} {};", body, name);
                self.add(name.clone(), code, fields);
                name
            }
            Type::Fn(params, ret) => {
                let rc = self.ctype(ret);
                let pcs: Vec<String> = params.iter().map(|p| self.ctype(p)).collect();
                let rendered: Vec<String> = params.iter().map(|p| p.to_string()).collect();
                let name = format!("saanru_fn_{}", mangle(&format!("fn({})->{}", rendered.join(","), ret)));
                let extra: String = pcs.iter().map(|p| format!(", {}", p)).collect();
                let code = format!(
                    "typedef struct {{ {} (*f)(void*{}); void* env; void (*drop)(void*); }} {};",
                    rc, extra, name
                );
                self.add(name.clone(), code, Vec::new());
                name
            }
            // Monomorphization removes other type applications before codegen.
            Type::App(n, args) => {
                let rendered: Vec<String> = args.iter().map(|t| t.to_string()).collect();
                format!("saanru_generic_{}_{}", mangle(n), mangle(&rendered.join(", ")))
            }
            Type::Ref(inner, m) => {
                let ic = self.ctype(inner);
                if *m {
                    format!("{}*", ic)
                } else {
                    format!("const {}*", ic)
                }
            }
            Type::Array(elem, n) => {
                let ec = self.ctype(elem);
                let name = format!("saanru_arr_{}_{}", ec, n);
                let code = format!("typedef struct {{ {ec} data[{n}]; }} {name};", ec = ec, n = n, name = name);
                self.add(name.clone(), code, vec![ec]);
                name
            }
        }
    }

    /// Emits typedefs in dependency order, after a forward declaration of each.
    /// The checker rejects types that contain themselves by value.
    fn emit(&self) -> String {
        let mut out = String::new();
        let mut done: Vec<String> = Vec::new();
        let mut pending: Vec<usize> = (0..self.entities.len()).collect();
        // Dependencies on built-in C types are always satisfied.
        let names: Vec<&str> = self.entities.iter().map(|e| e.name.as_str()).collect();
        for name in &names {
            let _ = writeln!(out, "typedef struct {} {};", name, name);
        }
        while !pending.is_empty() {
            let mut next = Vec::new();
            let mut progressed = false;
            for &i in &pending {
                let e = &self.entities[i];
                if e.deps.iter().all(|d| !names.contains(&d.as_str()) || done.contains(d)) {
                    let tagged = e.code.replacen("typedef struct {", &format!("struct {} {{", e.name), 1);
                    out.push_str(tagged.strip_suffix(&format!(" {};", e.name)).unwrap_or(&tagged));
                    out.push_str(";\n");
                    done.push(e.name.clone());
                    progressed = true;
                } else {
                    next.push(i);
                }
            }
            if !progressed {
                for &i in &next {
                    let _ = writeln!(out, "/* unresolved typedef (recursive type?): {} */", self.entities[i].name);
                }
                break;
            }
            pending = next;
        }
        out
    }
}

pub struct CGen<'a> {
    checked: &'a Checked,
    opts: COptions,
    guard_shapes: std::cell::RefCell<std::collections::BTreeSet<(String, String)>>,
    reg: TypeRegistry,
    protos: String,
    bodies: String,
    locals: Vec<Vec<(String, Type)>>,
    /// Outer-scope cleanup for explicit returns of this function, in first-use order.
    return_tails: HashMap<String, usize>,
    /// Enclosing loops: (locals depth at entry, hoist-stack depth at entry, id).
    loop_stack: Vec<(usize, usize, usize)>,
    /// Code to run when a scope ends, before its drops (one list per scope).
    finalizers: Vec<Vec<String>>,
    cur_ret: Type,
    cur_fn: String,
    result_binding: Option<String>,
    main_ret: Type,
    current_decl: Option<&'a FnDecl>,
    impure: HashSet<String>,
    sharing: crate::share::Sharing<'a>,
    /// The statements after the one being generated, in its block.
    following: &'a [Stmt],
    /// Where other tasks may go on, in a program that has tasks and threads.
    waits: Option<crate::interp::tasks::Waits>,
    emitted_own: HashSet<String>,
    /// Saanru extern name -> C symbol.
    externs: HashMap<String, String>,
    enums: HashMap<String, Vec<(String, Vec<Type>)>>,
    extern_structs: HashSet<String>,
    /// Top-level constants: name -> (type, value).
    consts: HashMap<String, (Type, ConstValue)>,
    /// "Enum::Variant" -> (enum, variant, payload types)
    variants: HashMap<String, (String, String, Vec<Type>)>,
    match_counter: usize,
    closures: String,
    closure_counter: usize,
    emitted_call_helpers: HashSet<String>,
    emitted_buffer_helpers: HashSet<String>,
    emitted_prints: HashSet<String>,
    emitted_eq: HashSet<String>,
    emitted_hash: HashSet<String>,
    emitted_clone: HashSet<String>,
    emitted_drop: HashSet<String>,
    emitted_vcalls: HashSet<String>,
    /// One frame per statement being lowered: its hoisted temporaries as
    /// (ctype, name, init, drop-call).
    hoist_stack: Vec<HoistFrame>,
    hoist_enabled: bool,
    /// Expressions (by address) to compute into a temporary right where they
    /// come up, because C would not keep them in order. See `order`.
    spill: HashSet<usize>,
    /// Places (by address) whose indexes are looked at right where they come up. What is there
    /// can be read later. See `settle`.
    settled: HashSet<usize>,
    /// The C of indexes that are inside for sure by now, by address of the `Index`. See `look`.
    inside: HashMap<usize, String>,
    /// What the call being lowered does once it returns: copy `&mut dyn`
    /// arguments back to where they came from.
    copy_back: Vec<String>,
    /// Lent places inside a `Vec` that the callee could also reach through
    /// another handle: it gets a copy, which is stored back after the call.
    lent_copies: HashSet<usize>,
    /// Indexes that were already computed, and the variables that hold them.
    fixed: HashMap<usize, String>,
    /// The variables `Give` statements assign, innermost last.
    value_slots: Vec<(String, Type)>,
    dyn_impls: HashMap<String, Vec<String>>,
    tmp_counter: usize,
    callback_counter: usize,
    /// Texts that the program gives to other languages.
    text_counter: usize,
    workers: String,
    par_counter: usize,
    in_parallel_body: bool,
    /// The sums and products of the loop that several threads run now, and whether they may overflow.
    shared_sums: HashMap<String, bool>,
    /// Functions with a parallel version, and whether one is being generated.
    forked: HashMap<String, Rc<Vec<String>>>,
    forking: bool,
    /// Statements of the parallel version with the only recursive call on their
    /// way through it, and whether one of them is being generated.
    lone: HashSet<usize>,
    alone: bool,
    levels: u32,
    /// Values, by address of the expression, that this statement can hand over
    /// instead of sharing: nothing reads them before they get a new value.
    takes: HashSet<usize>,
    /// The variable that a `return` gives away as it is: there is nothing left of it to drop.
    gone: Option<String>,
    /// Those of them that the value being generated does hand over.
    given: HashSet<usize>,
    /// The statement being generated, in a function's body.
    current: Option<&'a Stmt>,
    /// Calls that give a part of a text, by address, whose result is only looked at. See
    /// `is_view`.
    views: HashSet<usize>,
    /// Whether the body of `main` is being generated, and whether that is over: then the
    /// program ends.
    in_main: bool,
    ending: bool,
    /// Whether code of a closure is being generated.
    in_closure: bool,
    /// Closures for `std::task::on_thread`, by address: what they take gets storage of its own.
    for_threads: HashSet<usize>,
    /// Parameters that `ensures` reads when the function returns.
    kept: HashSet<String>,
    /// Payloads, as enum, variant and position, that lead back to their enum.
    /// They are behind a counted pointer, which nothing else can see: values
    /// of the type behave like all others.
    boxed: HashSet<(String, String, usize)>,
    /// Variables that one of the same name hides in C, which leaving the
    /// function still has to drop: the scopes of both, the name, and a pointer.
    hidden: Vec<(usize, usize, String, String)>,
    /// Whether code of a task is being generated. It cannot leave the function.
    in_task: bool,
    /// Functions that run on the GPU when called from outside `gpu_family`.
    gpu: HashSet<String>,
    gpu_family: HashSet<String>,
    /// Whether the program has tasks, so that what waits lets others go on.
    has_tasks: bool,
    has_ports: bool,
    /// Whether the program catches run-time errors. Such an error leaves functions without
    /// their drops, so all that own something say what to do then: see `owner`.
    unwinds: bool,
    /// Parts of an expression, by address, that need a name because another part may stop
    /// with an error while nothing has them yet: see `hold`.
    held: HashSet<usize>,
    /// Where an operation of another language says that it failed, in an expression that
    /// has a `Result`.
    failure: Option<String>,
    /// The code of other languages that is written in the program, and what it uses of that.
    guests: &'a [Guest],
    used_guests: Vec<&'a Guest>,
    /// The functions of Rust that the program calls, and the places of their declarations.
    rust_functions: Vec<(String, usize)>,
}

/// See `CGen::boxed`.
fn boxed_payloads(program: &Program, checked: &Checked) -> HashSet<(String, String, usize)> {
    fn leads(t: &Type, to: &str, checked: &Checked, seen: &mut HashSet<String>) -> bool {
        match t {
            Type::Array(x, _) => leads(x, to, checked, seen),
            Type::Tuple(ts) => ts.iter().any(|t| leads(t, to, checked, seen)),
            Type::Dyn(tr) => {
                checked.type_traits.iter().filter(|(_, x)| x == tr).any(|(n, _)| leads(&type_from_name(n), to, checked, seen))
            }
            Type::Named(n) if n == to => true,
            Type::Named(n) if seen.insert(n.clone()) => {
                checked.structs.get(n).is_some_and(|fs| fs.iter().any(|(_, t)| leads(t, to, checked, seen)))
                    || checked.enums.get(n).is_some_and(|vs| vs.iter().any(|(_, p)| p.iter().any(|t| leads(t, to, checked, seen))))
            }
            _ => false,
        }
    }
    let mut all = HashSet::new();
    for item in &program.items {
        let Item::Enum(en) = item else { continue };
        for (v, payload) in &en.variants {
            for (j, t) in payload.iter().enumerate() {
                if leads(t, &en.name, checked, &mut HashSet::new()) {
                    all.insert((en.name.clone(), v.clone(), j));
                }
            }
        }
    }
    all
}

pub fn generate(program: &Program, checked: &Checked, opts: COptions) -> Result<String, String> {
    let mut enums: HashMap<String, Vec<(String, Vec<Type>)>> = HashMap::new();
    let mut variants: HashMap<String, (String, String, Vec<Type>)> = HashMap::new();
    for item in &program.items {
        if let Item::Enum(en) = item {
            enums.insert(en.name.clone(), en.variants.clone());
            for (vname, payload) in &en.variants {
                variants.insert(
                    format!("{}::{}", en.name, vname),
                    (en.name.clone(), vname.clone(), payload.clone()),
                );
            }
        }
    }

    let extern_structs: HashSet<String> = program
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Struct(sd) if sd.is_extern => Some(sd.name.clone()),
            _ => None,
        })
        .collect();

    let called = called(program);
    let mut gen = CGen {
        checked,
        opts,
        guard_shapes: Default::default(),
        reg: TypeRegistry::default(),
        protos: String::new(),
        bodies: String::new(),
        locals: Vec::new(),
        return_tails: HashMap::new(),
        loop_stack: Vec::new(),
        finalizers: Vec::new(),
        cur_ret: Type::Unit,
        cur_fn: "main".to_string(),
        result_binding: None,
        main_ret: Type::Unit,
        current_decl: None,
        impure: compute_impure(program),
        sharing: crate::share::Sharing::new(program, checked),
        following: &[],
        waits: None,
        emitted_own: HashSet::new(),
        externs: program
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Fn(f) if f.is_extern => Some((f.name.clone(), extern_name(&f.name))),
                _ => None,
            })
            .collect(),
        enums,
        extern_structs,
        consts: checked.consts.clone(),
        variants,
        match_counter: 0,
        closures: String::new(),
        closure_counter: 0,
        emitted_call_helpers: HashSet::new(),
        emitted_buffer_helpers: HashSet::new(),
        emitted_prints: HashSet::new(),
        emitted_eq: HashSet::new(),
        emitted_hash: HashSet::new(),
        emitted_clone: HashSet::new(),
        emitted_drop: HashSet::new(),
        emitted_vcalls: HashSet::new(),
        hoist_stack: Vec::new(),
        hoist_enabled: true,
        spill: HashSet::new(),
        settled: HashSet::new(),
        inside: HashMap::new(),
        copy_back: Vec::new(),
        lent_copies: HashSet::new(),
        fixed: HashMap::new(),
        value_slots: Vec::new(),
        dyn_impls: HashMap::new(),
        tmp_counter: 0,
        callback_counter: 0,
        text_counter: 0,
        workers: String::new(),
        par_counter: 0,
        in_parallel_body: false,
        shared_sums: HashMap::new(),
        forked: HashMap::new(),
        forking: false,
        lone: HashSet::new(),
        alone: false,
        levels: 1,
        takes: HashSet::new(),
        gone: None,
        given: HashSet::new(),
        current: None,
        views: HashSet::new(),
        in_main: false,
        ending: false,
        in_closure: false,
        for_threads: HashSet::new(),
        kept: HashSet::new(),
        boxed: boxed_payloads(program, checked),
        hidden: Vec::new(),
        in_task: false,
        gpu: HashSet::new(),
        gpu_family: HashSet::new(),
        has_tasks: called.contains("task_start")
            || called.contains("task_attempt")
            || called.contains("thread_await")
            || program.items.iter().any(|i| match i {
                Item::Fn(f) => f.c_symbol.as_deref().is_some_and(on_tasks) && called.contains(f.name.as_str()),
                Item::Struct(s) => s.opaque.as_ref().is_some_and(|c| on_tasks(&c.drop)),
                _ => false,
            }),
        has_ports: port::has_ports(program),
        unwinds: catches(program),
        held: HashSet::new(),
        failure: None,
        guests: &program.guests,
        used_guests: Vec::new(),
        rust_functions: Vec::new(),
    };
    // The type alone is enough: what is done with it is in the same runtime.
    let js = program.foreign && (called.contains("js.module") || called.contains("js.own") || format!("{:?}", program.items).contains("Foreign(Js)"));
    gen.has_tasks |= js;
    if gen.has_tasks && called.contains("spawn") {
        gen.waits = Some(crate::interp::tasks::Waits::natively(program, checked));
    }
    if js && gen.opts.library.is_some() {
        // The first function of the program that leads there.
        let mut users: HashSet<String> = ["js.module", "js.own"].map(str::to_string).into();
        let functions: Vec<&FnDecl> = program.items.iter().filter_map(|i| if let Item::Fn(f) = i { Some(f) } else { None }).collect();
        for _ in 0..functions.len() {
            let before = users.len();
            for f in &functions {
                let mut calls = Vec::new();
                collect_calls_block(&f.body, &mut calls);
                if calls.iter().any(|c| users.contains(c)) {
                    users.insert(f.name.clone());
                }
            }
            if users.len() == before {
                break;
            }
        }
        let std = crate::loader::std_files();
        let own = |f: &&&FnDecl| users.contains(&f.name) && !std.get(f.span.file as usize).copied().unwrap_or(false);
        let who = functions.iter().find(own).map_or(String::new(), |f| format!(", as `{}` does", f.name));
        return Err(format!("a library cannot use JavaScript{who}: Node.js has to start before it; leave that to a program"));
    }
    if gen.has_tasks && gen.opts.library.is_some() {
        return Err("a library cannot have tasks: `async` and connections need the thread for themselves; leave them to a program".to_string());
    }

    // A field can be a `dyn`, which has room for each of these.
    for (ty, tr) in &checked.type_traits {
        gen.reg.dyn_impls.entry(tr.clone()).or_default().push(ty.clone());
    }
    for v in gen.reg.dyn_impls.values_mut() {
        v.sort();
    }

    // Enums become a tag enum plus a struct holding a union of payloads.
    for item in &program.items {
        if let Item::Enum(en) = item {
            let ename = mangle(&en.name);
            let mut tags = String::new();
            let mut members = String::new();
            let mut deps = Vec::new();
            for (i, (vname, payload)) in en.variants.iter().enumerate() {
                let v = mangle(vname);
                let _ = writeln!(tags, "    saanru_tag_{0}_{1} = {2},", ename, v, i);
                if payload.is_empty() {
                    let _ = writeln!(members, "        char {0};", v);
                } else {
                    let mut fields = String::new();
                    for (j, t) in payload.iter().enumerate() {
                        if gen.is_boxed(&en.name, vname, j) {
                            let _ = writeln!(fields, "            void* f{};", j);
                            continue;
                        }
                        let ct = gen.reg.ctype(t);
                        deps.push(ct.clone());
                        let _ = writeln!(fields, "            {} f{};", ct, j);
                    }
                    let _ = writeln!(members, "        struct {{\n{}        }} {};", fields, v);
                }
            }
            members.push_str("        char saanru_none;\n");
            let code = format!(
                "enum {{\n{}}};\ntypedef unsigned saanru_tag_{};\ntypedef struct {{\n    saanru_tag_{} tag;\n    union {{\n{}    }} u;\n}} saanru_s_{};",
                tags, ename, ename, members, ename
            );
            gen.reg.add(format!("saanru_s_{}", ename), code, deps);
        }
    }

    // Register struct typedefs first so field types pull in their array types.
    for item in &program.items {
        if let Item::Struct(s) = item {
            if let Some(c) = &s.opaque {
                let name = format!("saanru_s_{}", mangle(&s.name));
                let owners = if c.clone.is_none() { " void* owners;" } else { "" };
                gen.reg.add(name.clone(), format!("typedef struct {{ void* p;{} }} {};", owners, name), Vec::new());
                continue;
            }
            let mut fields = String::new();
            let mut deps = Vec::new();
            for (fname, fty) in &s.fields {
                if s.is_extern {
                    let _ = writeln!(fields, "    {} {};", abi_ctype(fty), fname);
                } else {
                    let ct = gen.reg.ctype(fty);
                    deps.extend(gen.reg.deps_of(fty));
                    let _ = writeln!(fields, "    {} v_{};", ct, fname);
                }
            }
            if fields.is_empty() {
                // C has no empty structs, and `{0}` would be too much for one.
                fields.push_str("    char none;\n");
            }
            let name = format!("saanru_s_{}", mangle(&s.name));
            gen.reg.add(name.clone(), format!("typedef struct {{\n{}}} {};", fields, name), deps);
        }
    }

    gen.main_ret = checked.main_ret.clone();
    gen.dyn_impls = gen.reg.dyn_impls.clone();
    gen.forked = gen.families(program);
    let mut on_gpu = None;
    if !gen.opts.gpu.is_empty() {
        let names = gen.opts.gpu.clone();
        let made = gen.gpu(program, &names)?;
        gen.gpu = names.into_iter().collect();
        gen.gpu_family = made.family.clone();
        on_gpu = Some(made);
    }
    for item in &program.items {
        if let Item::Fn(f) = item {
            if gen.opts.only.as_ref().is_some_and(|only| !only.contains(&f.name)) { continue; }
            gen.function(f)?;
            if let Some(family) = gen.forked.get(&f.name).cloned() {
                let mut lone = HashSet::new();
                gen.lone_calls(&f.body, &family, 0, &mut lone);
                gen.lone = lone;
                gen.levels = fork::levels(&f.body, &family);
                gen.forking = true;
                gen.function(f)?;
                gen.forking = false;
            }
        }
    }
    let call = match (&gen.opts.tests, &gen.main_ret) {
        (Some(tests), _) => {
            let mut code = String::from("switch (saanru_test) {");
            for (i, name) in tests.iter().enumerate() {
                let is_bool = checked.fns.get(name).is_some_and(|f| f.ret == Type::Bool);
                let _ = write!(code, " case {}: {}{}();{}", i, if is_bool { "return " } else { "" }, c_name(name), if is_bool { "" } else { " break;" });
            }
            code + " } return 1;"
        }
        (None, t) if t.is_integer() => "return (int)saanru_f_main();".to_string(),
        (None, t) if checked.main_fails => gen.failing_main(&t.clone())?,
        _ => "saanru_f_main(); return 0;".to_string(),
    };
    let tasks = !gen.forked.is_empty()
        || gen.opts.parallel && gen.opts.library.is_none() && !gen.opts.memoize
            && program.items.iter().any(|i| matches!(i, Item::Fn(f) if crate::split::Split::detect(f).is_some()));
    // `saanru run` gives the program a stack of its own: the interpreter allows
    // deep recursion and large local arrays, and the system's main stack is
    // small. C libraries may insist on the main thread, so programs that call
    // them stay on it.
    let own_stack = gen.opts.run.is_some() && gen.reg.langs.is_empty() && externs(program).all(in_runtime);

    let mut out = String::new();
    if js {
        out.push_str(&launcher(&gen.opts));
    }
    let threads = gen.opts.parallel || on_gpu.is_some() || called.contains("spawn");
    // C can call what it is given on a thread of its own.
    let handed = program.items.iter().any(|i| matches!(i, Item::Fn(f) if f.is_extern && f.params.iter().any(|(_, t)| matches!(t, Type::Fn(..)))));
    let ports = gen.has_ports;
    let blocks = !threads && gen.reg.langs.is_empty() && gen.opts.library.is_none() && !handed && !ports;
    let sole = blocks && externs(program).all(in_runtime);
    let mentions = |name: &str| [&gen.protos, &gen.closures, &gen.workers, &gen.bodies].iter().any(|c| c.contains(name));
    let has_window = mentions("saanru_win_");
    out.push_str(&prelude(&gen.opts, threads, tasks, gen.unwinds, &gen.reg.langs, blocks, sole, has_window, gen.par_counter > 0));
    if gen.par_counter > 0 { out.push_str(LOOP_FAIL); }
    out.push('\n');
    if threads {
        let _ = writeln!(out, "#define SAANRU_RUN_STACK ((size_t)256 << 20)\n#define SAANRU_THREAD_STACK {}", if own_stack { "SAANRU_RUN_STACK" } else { "saanru_main_stack()" });
        out.push_str(THREADS);
    }
    if gen.has_tasks {
        out.push_str("#define SAANRU_TASKS 1\n");
        if ports {
            out.push_str(port::PORTS);
        }
        out.push_str(TASKS);
        out.push('\n');
        if ports {
            out.push_str(port::HEADER);
            out.push_str(port::RUNTIME);
            out.push('\n');
        }
    }
    if mentions("saanru_exec(") || mentions("saanru_exec_status(") {
        out.push_str(include_str!("../runtime/process.c"));
    }
    if mentions("saanru_list_dir(") || mentions("saanru_dir_entries") {
        out.push_str(DIRECTORY);
        out.push('\n');
    }
    if mentions("saanru_app_") {
        out.push_str(include_str!("../runtime/app.c"));
        out.push('\n');
    }
    if mentions("saanru_disk_") {
        out.push_str(DISK);
        out.push('\n');
    }
    if mentions("saanru_follow_") {
        out.push_str(FOLLOW);
        out.push('\n');
    }
    if mentions("saanru_file_part(") || mentions("saanru_remove_file(") {
        out.push_str(FILES);
        out.push('\n');
    }
    if mentions("saanru_input_") || mentions("saanru_read_line(") || mentions("saanru_stdin_read_all(") {
        out.push_str(INPUT);
        out.push('\n');
    }
    if mentions("saanru_positions(") {
        out.push_str(POSITIONS);
        out.push('\n');
    }
    if mentions("saanru_parse_float(") || mentions("saanru_string_shortest(") {
        out.push_str(FLOATS);
        out.push('\n');
    }
    let tls = mentions("saanru_tls_");
    if tls || mentions("saanru_net_") {
        out.push_str(NET);
        out.push('\n');
        if gen.opts.wasm {
            out.push_str(PAGE_NET);
            out.push('\n');
        }
    }
    if tls {
        out.push_str(if gen.opts.for_phone { TLS_PHONE } else { TLS });
        out.push('\n');
    }
    if mentions("saanru_store_") {
        out.push_str(PAGE_STORE);
        out.push('\n');
    }
    if has_window || mentions("saanru_ui_") {
        out.push_str(UI);
        out.push('\n');
    }
    if has_window {
        out.push_str(WINDOW);
        out.push('\n');
    }
    if mentions("saanru_page_") {
        out.push_str(PAGE);
        out.push('\n');
    }
    out.push_str(&gen.foreign_runtime());
    if tasks {
        out.push_str(&fork::runtime());
    }
    out.push_str(crate::parts::PROGRAM);
    out.push_str(&gen.reg.emit());
    out.push('\n');
    out.push_str(&gen.protos);
    out.push('\n');
    out.push('\n');
    // Workers are referenced from the bodies below, so they come first.
    out.push_str(&gen.closures);
    out.push('\n');
    out.push_str(&gen.workers);
    out.push('\n');
    if let Some(g) = &on_gpu {
        out.push_str(&g.source);
        let kernels = include_str!("../runtime/gpu/kernels.metal");
        let _ = writeln!(out, "#ifdef __APPLE__\nstatic const char saanru_gpu_metal_source[] = {};\n#endif", c_string(&format!("{}{}", g.source, kernels)));
        out.push_str(include_str!("../runtime/gpu/host.c"));
        out.push_str(&g.wrappers);
    }
    out.push_str(&gen.bodies);
    if gen.opts.guard_ids.is_some() {
        // Code may be generated speculatively or copied into multiple expressions. Locate the
        // markers in the completed translation, including nested and repeated operations.
        let mut counts = std::collections::BTreeMap::new();
        for (id, hash) in gen.guard_shapes.borrow().iter() {
            counts.insert(format!("{id} {hash}"), Vec::new());
        }
        for (at, comment) in guard_comments(&out) {
            if let Some(key) = comment.strip_prefix("/* saanru elided ").and_then(|s| s.strip_suffix(" */")) {
                if let Some(offsets) = counts.get_mut(key) { offsets.push(at); }
            }
        }
        // Counted back from here, because the build may still put lines at the top.
        let end = out.len() + 1;
        out.push_str("\n/* saanru lowering inventory v1\n");
        for (key, offsets) in counts {
            for at in offsets { let _ = writeln!(out, "{key} {}", end - at); }
        }
        out.push_str("*/\n");
    }
    if let Some(exports) = &gen.opts.library {
        out.push_str(exports);
    }
    if gen.opts.library.is_none() {
        // Not inlined: its locals may need more stack than `main` has, and the
        // stack guard has to be up first.
        let _ = writeln!(out, "__attribute__((noinline)) static int saanru_main(void) {{ {} }}", call);
        if js {
            // Node.js loads this, and `launcher` is what starts.
            out.push_str("#endif\n");
            return Ok(out);
        }
        out.push_str(if has_window && gen.opts.tests.is_none() { WINDOW_START } else if own_stack { OWN_STACK } else { "static int saanru_start(void) { saanru_stack_guard(0); return saanru_main(); }\n" });
        out.push_str(if gen.opts.tests.is_some() {
            TEST_RUN
        } else if sole {
            "int main(int argc, char** argv) { saanru_argc = argc; saanru_argv = argv; saanru_out_start(); return saanru_start(); }\n"
        } else {
            "int main(int argc, char** argv) { saanru_argc = argc; saanru_argv = argv; return saanru_start(); }\n"
        });
        if gen.opts.tests.is_some() {
            if !gen.opts.test_records.is_empty() { out.push_str(include_str!("../runtime/test_cache.c")); }
            out.push_str(TEST_MAIN);
        }
    }
    Ok(out)
}

/// Whether one pair of parentheses is around all of a C expression.
fn in_parentheses(c: &str) -> bool {
    let b = c.as_bytes();
    let (mut i, mut depth) = (0, 0usize);
    while i < b.len() {
        match b[i] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 { return i + 1 == b.len(); }
            }
            quote @ (b'\'' | b'"') => {
                i += 1;
                while i < b.len() && b[i] != quote { i += if b[i] == b'\\' { 2 } else { 1 }; }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => match c[i + 2..].find("*/") {
                Some(n) => i += n + 3,
                None => return false,
            },
            _ => {}
        }
        if depth == 0 { return false; }
        i += 1;
    }
    false
}

/// Block comments in generated C, skipping literals, escapes and line comments.
fn guard_comments(source: &str) -> impl Iterator<Item = (usize, &str)> {
    let b = source.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < b.len() {
            let start = i;
            i += 1;
            match b[start] {
                quote @ (b'\'' | b'"') => {
                    while i < b.len() {
                        let ch = b[i]; i += 1;
                        if ch == b'\\' && i < b.len() { i += 1; } else if ch == quote { break; }
                    }
                }
                b'/' if b.get(i) == Some(&b'/') => { i += 1; while i < b.len() && b[i] != b'\n' { i += 1; } }
                b'/' if b.get(i) == Some(&b'*') => {
                    i += 1;
                    while i + 1 < b.len() && (b[i], b[i + 1]) != (b'*', b'/') { i += 1; }
                    i = (i + 2).min(b.len());
                    return Some((start, &source[start..i]));
                }
                _ => {}
            }
        }
        None
    })
}

/// The other half of a program that uses JavaScript, up to the `#else`: see
/// `runtime/launch.c`.
fn launcher(opts: &COptions) -> String {
    let mut out = format!("#ifdef SAANRU_LAUNCHER\n{}\n", foreign::LAUNCHER);
    if let Some(tests) = &opts.tests {
        out.push_str("#include <signal.h>\n#include <sys/wait.h>\n");
        out.push_str(&run_mode(opts));
        out.push_str(&test_names(tests, opts));
        out.push_str(TEST_RESULT);
        out.push_str("static void saanru_test_run(int argc, char** argv) {\n    char which[16];\n    snprintf(which, sizeof which, \"%d\", saanru_test);\n    setenv(\"SAANRU_TEST\", which, 1);\n    saanru_launch(argc, argv);\n}\n");
        if !opts.test_records.is_empty() { out.push_str(include_str!("../runtime/test_cache.c")); }
        out.push_str(TEST_MAIN);
    } else {
        out.push_str("int main(int argc, char** argv) { saanru_launch(argc, argv); }\n");
    }
    out + "#else\n"
}

/// How the program says what went wrong.
fn run_mode(opts: &COptions) -> &'static str {
    match opts.run {
        Some(true) => "#define SAANRU_RUN 1\n#define SAANRU_RUN_JSON 1\n",
        Some(false) => "#define SAANRU_RUN 1\n",
        None => "",
    }
}

fn test_names(tests: &[String], opts: &COptions) -> String {
    let records = &opts.test_records;
    let names: Vec<String> = tests.iter().map(|t| c_string(t) + ", ").collect();
    let mut prefix = String::new();
    if !records.is_empty() {
        let paths: Vec<_> = records.iter().map(|s| s.as_deref().map(c_string).unwrap_or_else(|| "NULL".into())).collect();
        prefix = format!("#define SAANRU_TEST_REUSE 1\n#define SAANRU_TEST_LINKED {}\nstatic const char* const saanru_test_records[] = {{ {} }};\n", i32::from(opts.tests_linked), paths.join(", "));
    }
    format!(
        "{prefix}#define SAANRU_TEST 1\nstatic const char* const saanru_tests[] = {{ {}NULL }};\nstatic int saanru_test;\nenum {{ SAANRU_TEST_OK = 96, SAANRU_TEST_FAILED = 97 }};\n",
        names.concat()
    )
}

/// The names that anything in the program calls: one without threads or tasks does not pay
/// for them.
fn called(program: &Program) -> HashSet<String> {
    let mut names = Vec::new();
    for item in &program.items {
        if let Item::Fn(f) = item {
            collect_calls_block(&f.body, &mut names);
        }
    }
    names.into_iter().collect()
}

/// Whether the program catches run-time errors. All that do so end up here.
pub fn catches(program: &Program) -> bool {
    called(program).contains("task_attempt")
}

/// The C functions that the program declares.
fn externs(program: &Program) -> impl Iterator<Item = &str> {
    program.items.iter().filter_map(|i| match i {
        Item::Fn(f) if f.is_extern => Some(f.c_symbol.as_deref().unwrap_or(&f.name)),
        _ => None,
    })
}

/// `blocks` says that all values stay on one thread, and `sole` that nobody else prints.
fn prelude(opts: &COptions, threads: bool, tasks: bool, unwinds: bool, langs: &[Lang], blocks: bool, sole: bool, has_window: bool, loops: bool) -> String {
    let src = c_string(&opts.source_name);
    let mut s = String::new();
    // POSIX functions (popen, strdup, opendir, clock_gettime, ...) are hidden
    // by glibc under strict -std=c11 unless this is requested. macOS exposes
    // them by default and hides _SC_NPROCESSORS_ONLN if we define this.
    s.push_str("#if !defined(__APPLE__)\n#define _DEFAULT_SOURCE 1\n#define _POSIX_C_SOURCE 200809L\n#endif\n");
    // Clang makes one instruction of `a * b + c` where there is one, which rounds once and not
    // twice, so the last digits would depend on the machine. GCC does not with `-std=c11`.
    s.push_str("#ifdef __clang__\n#pragma STDC FP_CONTRACT OFF\n#endif\n");
    s.push_str("#include <stdint.h>\n#include <stdbool.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n#include <math.h>\n#include <errno.h>\n");
    s.push_str("#ifndef __wasi__\n#include <signal.h>\n#include <sys/mman.h>\n#include <sys/resource.h>\n#include <sys/wait.h>\n#endif\n#include <fcntl.h>\n#include <sys/stat.h>\n#include <dirent.h>\n");
    s.push_str("#include <sys/time.h>\n#include <time.h>\n#include <unistd.h>\n");
    s.push_str(CHECK_MEMORY);
    if sole {
        s.push_str("#define SAANRU_SOLE 1\n");
    }
    s.push_str(if unwinds { crate::cc::UNWINDS } else { crate::cc::ENDS });
    // Declares a C function under another name.
    s.push_str("#define SAANRU_TEXT_OF(x) #x\n#define SAANRU_TEXT(x) SAANRU_TEXT_OF(x)\n#define SAANRU_SYMBOL(name) __asm__(SAANRU_TEXT(__USER_LABEL_PREFIX__) name)\n");
    if threads {
        // Values shared between threads are counted atomically; a program
        // without threads does not pay for it.
        s.push_str("#include <pthread.h>\n#define SAANRU_ATOMIC_RC 1\n");
    }
    s.push('\n');
    let mut files = vec![src.to_string()];
    files.extend(module_files().iter().skip(1).map(|f| c_string(f)));
    let _ = writeln!(s, "static const char* const saanru_files[] = {{ {} }};", files.join(", "));
    if opts.library.is_some() {
        s.push_str(
            "#define SAANRU_LIBRARY 1\n#include <setjmp.h>\nstatic _Thread_local jmp_buf* saanru_catch;\nstatic _Thread_local int saanru_failed;\nstatic _Thread_local char saanru_error_text[1024];\n",
        );
    }
    // A host may call a library from several threads.
    s.push_str(if threads || opts.library.is_some() { "#define SAANRU_PER_THREAD _Thread_local\n" } else { "#define SAANRU_ONE_THREAD 1\n#define SAANRU_PER_THREAD\n" });
    s.push_str("#define SAANRU_SETTLE() ((void)0)\n#define SAANRU_THREAD_BEGIN() ((void)0)\n#define SAANRU_THREAD_END() ((void)0)\n");
    // Python lets go of its lock while the program waits.
    s.push_str(if langs.contains(&Lang::Python) { "static void saanru_py_rest(void);\n#define SAANRU_WAITS() saanru_py_rest()\n" } else { "#define SAANRU_WAITS() ((void)0)\n" });
    s.push_str(if langs.contains(&Lang::Js) {
        "static void saanru_js_exit(int code);\n#define SAANRU_EXIT(code) saanru_js_exit(code)\n"
    } else if has_window {
        "extern void kw_rest(void);\nextern void kw_ends(int code);\n#define SAANRU_EXIT(code) (kw_ends(code), kw_rest())\n#define SAANRU_ENDS(code) kw_ends(code)\n"
    } else {
        "#define SAANRU_EXIT(code) ((void)0)\n"
    });
    // Tasks report errors in serial order, and do not start threads of their own.
    s.push_str(if tasks { "static void saanru_cpu_settle(void);\nstatic _Thread_local int saanru_cpu_pool_inside;\n#define SAANRU_IN_ORDER() saanru_cpu_settle()\n" } else { "#define SAANRU_IN_ORDER() ((void)0)\n" });
    // Nor does what an error can end alone, unless it is `sure` that none comes up: nobody could
    // catch it on another thread.
    s.push_str(match (tasks, unwinds) {
        (true, true) => "static bool saanru_task_guarded(void);\n#define SAANRU_ALONE(sure) (saanru_cpu_pool_inside || (!(sure) && saanru_task_guarded()))\n",
        (false, true) => "static bool saanru_task_guarded(void);\n#define SAANRU_ALONE(sure) (!(sure) && saanru_task_guarded())\n",
        (true, false) => "#define SAANRU_ALONE(sure) saanru_cpu_pool_inside\n",
        (false, false) => "#define SAANRU_ALONE(sure) 0\n",
    });
    s.push_str("typedef struct { int file, line, col; } saanru_site;\n");
    let mut tables = sites();
    if tables.is_empty() { tables.push(Vec::new()); }
    for (i, table) in tables.iter().enumerate() {
        let _ = write!(s, "static const saanru_site saanru_sites_{i}[] = {{ {{0, 0, 0}}");
        for site in table {
            let _ = write!(s, ", {{{}, {}, {}}}", site.file, site.line, site.col);
        }
        s.push_str(" };\n");
    }
    let names: Vec<String> = (0..tables.len()).map(|i| format!("saanru_sites_{i}")).collect();
    let _ = writeln!(s, "static const saanru_site* const saanru_sites[] = {{ {} }};\n#define SAANRU_SITE(at) saanru_sites[(at) >> 16][(at) & 65535]", names.join(", "));
    s.push_str(run_mode(opts));
    if let Some(tests) = &opts.tests {
        s.push_str(&test_names(tests, opts));
    }
    s.push_str(
        "__attribute__((noreturn)) static void saanru_no_memory(void);\n\
         typedef int64_t saanru_unit;\n\
         /* An empty string may have no storage, and libc functions must not get NULL. */\n\
         static inline void saanru_copy(void* to, const void* from, size_t n) { if (n) memcpy(to, from, n); }\n\
         /* The same for text, which is mostly short: then a call takes longer than the copy. Two\n\
         \x20  parts that may overlap have all of it. (An array would get a canary on the stack.) */\n\
         __attribute__((always_inline)) static inline void saanru_copy_short(char* to, const char* from, size_t n) {\n\
         \x20   if (n > 32) { memcpy(to, from, n); return; }\n\
         \x20   if (n >= 16) { unsigned __int128 a, b; memcpy(&a, from, 16); memcpy(&b, from + n - 16, 16); memcpy(to, &a, 16); memcpy(to + n - 16, &b, 16); return; }\n\
         \x20   if (n >= 8) { uint64_t a, b; memcpy(&a, from, 8); memcpy(&b, from + n - 8, 8); memcpy(to, &a, 8); memcpy(to + n - 8, &b, 8); return; }\n\
         \x20   if (n >= 4) { uint32_t a, b; memcpy(&a, from, 4); memcpy(&b, from + n - 4, 4); memcpy(to, &a, 4); memcpy(to + n - 4, &b, 4); return; }\n\
         \x20   if (n) { to[0] = from[0]; to[n / 2] = from[n / 2]; to[n - 1] = from[n - 1]; }\n\
         }\n\
         static inline void saanru_copy_text(char* to, const char* from, size_t n) { saanru_copy_short(to, from, n); }\n\
         /* The length of a text in the program is one that the C compiler knows. */\n\
         #define SAANRU_COPY_TEXT(to, from, n) (__builtin_constant_p(n) ? (void)memcpy(to, from, n) : saanru_copy_text(to, from, n))\n\
         static inline int saanru_cmp(const void* a, const void* b, size_t n) { return n ? memcmp(a, b, n) : 0; }\n\
         static inline size_t saanru_write(const void* p, size_t size, size_t n, FILE* f) { return n ? fwrite(p, size, n, f) : 0; }\n\
         typedef uintptr_t saanru_thread;\n\
         typedef struct { const char* ptr; int64_t len; } saanru_str;\n\
         typedef struct { int64_t rc; } saanru_hdr;\n\
         #ifdef SAANRU_ATOMIC_RC\n\
         #define SAANRU_RC_MORE(h) __atomic_add_fetch(&(h)->rc, 1, __ATOMIC_RELAXED)\n\
         #define SAANRU_RC_LESS(h) __atomic_sub_fetch(&(h)->rc, 1, __ATOMIC_ACQ_REL)\n\
         #define SAANRU_RC_READ(h) __atomic_load_n(&(h)->rc, __ATOMIC_ACQUIRE)\n\
         #else\n\
         #define SAANRU_RC_MORE(h) (++(h)->rc)\n\
         #define SAANRU_RC_LESS(h) (--(h)->rc)\n\
         #define SAANRU_RC_READ(h) ((h)->rc)\n\
         #endif\n\
         /* The lower half counts the owners. More than it can count fill 32 GB, and then the program\n\
         \x20  ends as one of Rust does. A message would keep small functions from being inlined. */\n\
         #define SAANRU_RC_INC(h) ((int32_t)SAANRU_RC_MORE(h) < 0 ? __builtin_trap() : (void)0)\n\
         #define SAANRU_RC_DEC(h) (SAANRU_RC_LESS(h) <= 0)\n\
         #define SAANRU_RC_SHARED(h) ((int32_t)SAANRU_RC_READ(h) > 1)\n\
         /* Not even an array of JavaScript shows it, so it may move. Those count above the owners. */\n\
         #define SAANRU_RC_ALONE(h) (SAANRU_RC_READ(h) == 1)\n\
         static int64_t saanru_clock_ms(void) {\n\
         \x20   struct timeval tv = { 0, 0 };\n\
         \x20   gettimeofday(&tv, NULL);\n\
         \x20   return (int64_t)tv.tv_sec * 1000 + (int64_t)(tv.tv_usec / 1000);\n\
         }\n\
         static int64_t saanru_monotonic_ms(void) {\n\
         #ifdef CLOCK_UPTIME_RAW /* Stands still while a Mac sleeps, as the other does on Linux. */\n\
         \x20   clockid_t clock = CLOCK_UPTIME_RAW;\n\
         #else\n\
         \x20   clockid_t clock = CLOCK_MONOTONIC;\n\
         #endif\n\
         \x20   struct timespec ts = { 0, 0 };\n\
         \x20   clock_gettime(clock, &ts);\n\
         \x20   return (int64_t)ts.tv_sec * 1000 + (int64_t)(ts.tv_nsec / 1000000);\n\
         }\n\
         #ifdef SAANRU_WEB\n\
         /* A page has its turn meanwhile. Until something rings if `ms` is negative. */\n\
         __attribute__((import_module(\"saanru_web\"), import_name(\"wait\"))) void saanru_web_wait(double ms);\n\
         __attribute__((import_module(\"saanru_web\"), import_name(\"now\"))) double saanru_web_now(void);\n\
         /* With 0 ms it has one if it had none for a while. */\n\
         static void saanru_sleep_ms(int64_t ms) {\n\
         \x20   static double breath;\n\
         \x20   if (ms <= 0 && saanru_web_now() - breath < 8) return;\n\
         \x20   fflush(stdout);\n\
         \x20   saanru_web_wait(ms > 0 ? (double)ms : 0);\n\
         \x20   breath = saanru_web_now();\n\
         }\n\
         #else\n\
         static void saanru_sleep_ms(int64_t ms) {\n\
         \x20   SAANRU_WAITS();\n\
         \x20   while (ms > 0) {\n\
         \x20       int64_t chunk = ms > 999 ? 999 : ms;\n\
         \x20       usleep((useconds_t)(chunk * 1000));\n\
         \x20       ms -= chunk;\n\
         \x20   }\n\
         }\n\
         #endif\n\
         static int64_t saanru_rand_i64(int64_t lo, int64_t hi) {\n\
         \x20   static SAANRU_PER_THREAD uint64_t state = 0;\n\
         \x20   if (state == 0) {\n\
         \x20       struct timeval tv = { 0, 0 };\n\
         \x20       gettimeofday(&tv, NULL);\n\
         \x20       state = (uint64_t)tv.tv_usec * 6364136223846793005ULL ^ (uint64_t)getpid() ^ ((uint64_t)(uintptr_t)&state * 0x9E3779B97F4A7C15ULL) ^ 0x9E3779B97F4A7C15ULL;\n\
         \x20   }\n\
         \x20   state ^= state << 13;\n\
         \x20   state ^= state >> 7;\n\
         \x20   state ^= state << 17;\n\
         \x20   if (hi <= lo) return lo;\n\
         \x20   return lo + (int64_t)(state % (uint64_t)(hi - lo));\n\
         }\n\
",
    );
    s.push_str(if blocks { BLOCKS } else { CALLS });
    if has_window { s.push_str(include_str!("../runtime/window/allocations.h")); }
    s.push_str(
        "static void* saanru_hdr_new(saanru_hdr* h) {\n\
         \x20   if (!h) saanru_no_memory();\n\
         \x20   h->rc = 1;\n\
         \x20   return (void*)(h + 1);\n\
         }\n\
         /* The size of a block with `bytes` in it. With addresses of 32 bits that can be more than\n\
         \x20  there is, and a size that lost its upper half would make a block that is too small. */\n\
         static inline size_t saanru_block_size(int64_t bytes) {\n\
         #if SIZE_MAX < INT64_MAX\n\
         \x20   if (bytes > (int64_t)(SIZE_MAX - sizeof(saanru_hdr))) saanru_no_memory();\n\
         #endif\n\
         \x20   return sizeof(saanru_hdr) + (size_t)bytes;\n\
         }\n\
         static void* saanru_hdr_alloc(int64_t bytes) { return saanru_hdr_new((saanru_hdr*)saanru_malloc(saanru_block_size(bytes))); }\n\
         /* Pages that nobody writes to are never touched. */\n\
         static void* saanru_hdr_zeros(int64_t bytes) { return saanru_hdr_new((saanru_hdr*)saanru_calloc(saanru_block_size(bytes))); }\n\
         /* The same for the `n` bytes at `p`, which are in a block that is nobody else's. */\n\
         static void saanru_zero(char* p, size_t n) {\n\
         #if !defined(SAANRU_CHECK_MEMORY) && (defined(MADV_ZERO) || defined(__linux__))\n\
         #ifdef MADV_ZERO\n\
         \x20   int zeros = MADV_ZERO;\n\
         #else\n\
         \x20   int zeros = MADV_DONTNEED; /* private memory without a file is then new */\n\
         #endif\n\
         \x20   if (n >= 262144) {\n\
         \x20       uintptr_t page = (uintptr_t)sysconf(_SC_PAGESIZE);\n\
         \x20       size_t before = (size_t)(-(uintptr_t)p % page), whole = (n - before) / page * page;\n\
         \x20       if (madvise(p + before, whole, zeros) == 0) {\n\
         \x20           memset(p, 0, before);\n\
         \x20           p += before + whole;\n\
         \x20           n -= before + whole;\n\
         \x20       }\n\
         \x20   }\n\
         #endif\n\
         \x20   memset(p, 0, n);\n\
         }\n\
         static void* saanru_hdr_clone(void* data) {\n\
         \x20   if (data) SAANRU_RC_INC((saanru_hdr*)data - 1);\n\
         \x20   return data;\n\
         }\n\
         static void saanru_hdr_drop(void* data) {\n\
         \x20   if (!data) return;\n\
         \x20   saanru_hdr* h = ((saanru_hdr*)data) - 1;\n\
         \x20   if (SAANRU_RC_DEC(h)) saanru_free(h);\n\
         }\n\
         typedef struct { char* ptr; } saanru_cstring;\n\
         static int saanru_str_cmp(saanru_str a, saanru_str b) {\n\
         \x20   int64_t n = a.len < b.len ? a.len : b.len;\n\
         \x20   int c = saanru_cmp(a.ptr, b.ptr, (size_t)n);\n\
         \x20   if (c != 0) return c;\n\
         \x20   return (a.len > b.len) - (a.len < b.len);\n\
         }\n\
         static saanru_cstring saanru_cstring_from(const char* p, int64_t n) {\n\
         \x20   char* b = (char*)saanru_hdr_alloc(n + 1);\n\
         \x20   saanru_copy(b, p, (size_t)n);\n\
         \x20   b[n] = 0;\n\
         \x20   saanru_cstring s = { b };\n\
         \x20   return s;\n\
         }\n\
         static inline saanru_cstring saanru_cstring_of(saanru_str s) { return saanru_cstring_from(s.ptr, s.len); }\n\
",
    );
    if threads {
        s.push_str(LENT_THREADS);
    }
    s.push_str(TEST_RESULT);
    s.push_str(REPORT);
    if loops {
        if tasks { s.push_str("#define SAANRU_LOOP_POOL saanru_cpu_pool_inside\n"); }
        s.push_str(LOOPS);
    }
    s.push_str(if loops { "#define SAANRU_LEAVE_LOOP(kind, fn, msg, line) if (saanru_loop_part) saanru_loop_leave(kind, fn, msg, line)\n" } else { "#define SAANRU_LEAVE_LOOP(kind, fn, msg, line) ((void)0)\n" });
    s.push_str(
        "/* Comes back unless the error ends only a task. */\n\
         static void (*saanru_fail_in_task)(const char* kind, const char* fn, const char* msg, int line);\n\
         __attribute__((noreturn)) static void saanru_fail(const char* kind, const char* fn, const char* msg, int line) {\n\
         \x20   SAANRU_LEAVE_LOOP(kind, fn, msg, line);\n\
         #ifdef SAANRU_LIBRARY\n\
         \x20   if (saanru_catch) {\n\
         \x20       snprintf(saanru_error_text, sizeof saanru_error_text, \"%s in `%s`: %s (%s:%d)\", kind, fn, msg, saanru_files[SAANRU_SITE(line).file], SAANRU_SITE(line).line);\n\
         \x20       saanru_failed = 1;\n\
         \x20       SAANRU_SETTLE();\n\
         \x20       _longjmp(*saanru_catch, 1);\n\
         \x20   }\n\
         #endif\n\
         \x20   if (saanru_fail_in_task) saanru_fail_in_task(kind, fn, msg, line);\n\
         \x20   SAANRU_IN_ORDER();\n\
         \x20   saanru_report(kind, fn, msg, line);\n\
         \x20   SAANRU_EXIT(SAANRU_ERROR_EXIT);\n\
         \x20   exit(SAANRU_ERROR_EXIT);\n\
         }\n\
         /* The same with a text from `malloc`, which nobody else gives back. */\n\
         static void saanru_text_free(char** text) { free(*text); *text = NULL; }\n\
         __attribute__((noreturn)) static void saanru_fail_with(const char* kind, const char* fn, char* made, int line) {\n\
         #ifdef SAANRU_LIBRARY\n\
         \x20   /* A jump leaves this. */\n\
         \x20   char text[sizeof saanru_error_text];\n\
         \x20   snprintf(text, sizeof text, \"%s\", made);\n\
         \x20   free(made);\n\
         #else\n\
         \x20   char* text SAANRU_OWNER(saanru_text_free) = made;\n\
         #endif\n\
         \x20   saanru_fail(kind, fn, text, line);\n\
         }\n\
         /* A message for `saanru_fail_with` with all of a text of the program in it, which ends before its\n\
         \x20  first NUL, like all that C prints. */\n\
         static char* saanru_message(const char* before, saanru_str s, const char* after) {\n\
         \x20   const char* nul = s.len ? (const char*)memchr(s.ptr, 0, (size_t)s.len) : NULL;\n\
         \x20   size_t from = strlen(before), n = nul ? (size_t)(nul - s.ptr) : (size_t)s.len, rest = strlen(after) + 1;\n\
         \x20   char* made = (char*)malloc(from + n + rest);\n\
         \x20   if (!made) saanru_no_memory();\n\
         \x20   memcpy(made, before, from);\n\
         \x20   saanru_copy(made + from, s.ptr, n);\n\
         \x20   memcpy(made + from + n, after, rest);\n\
         \x20   return made;\n\
         }\n\
         /* What comes after some work, also if an error leaves that. */\n\
         typedef struct { saanru_unit (*run)(void*); void* env; } saanru_last;\n\
         #ifdef SAANRU_UNWINDS\n\
         static void saanru_task_undo(void (*run)(void*, void*), void* of, void* with);\n\
         static void saanru_last_run(void* run, void* env) { ((saanru_unit (*)(void*))run)(env); }\n\
         static void saanru_last_undo(saanru_last* last) { if (last->run) saanru_task_undo(saanru_last_run, (void*)last->run, last->env); }\n\
         #endif\n\
         static saanru_unit saanru_finally(saanru_unit (*work)(void*), void* env, saanru_unit (*cleanup)(void*), void* with) {\n\
         \x20   saanru_last last SAANRU_OWNER(saanru_last_undo) = { cleanup, with };\n\
         \x20   work(env);\n\
         \x20   last.run = NULL;\n\
         \x20   return cleanup(with);\n\
         }\n\
         __attribute__((noreturn)) static void saanru_no_memory(void) {\n\
         #ifdef SAANRU_LIBRARY\n\
         \x20   if (saanru_catch) {\n\
         \x20       snprintf(saanru_error_text, sizeof saanru_error_text, \"out of memory\");\n\
         \x20       saanru_failed = 1;\n\
         \x20       SAANRU_SETTLE();\n\
         \x20       _longjmp(*saanru_catch, 1);\n\
         \x20   }\n\
         #endif\n\
         \x20   SAANRU_IN_ORDER();\n\
         \x20   fputs(\"runtime error: out of memory\\n\", stderr);\n\
         \x20   SAANRU_EXIT(2);\n\
         \x20   exit(2);\n\
         }\n\
         __attribute__((noreturn)) static void saanru_assert_fail(const char* fn, saanru_str msg, int line) {\n\
         \x20   saanru_fail_with(\"contract\", fn, saanru_message(\"assertion failed: \", msg, \"\"), line);\n\
         }\n\
         /* What a check does when it fails stays out of the function that has the check, which\n\
         \x20  is then small enough to be inlined. `form` prints the index and the length. */\n\
         __attribute__((noreturn, noinline, cold)) static void saanru_outside(const char* form, int64_t i, int64_t n, const char* fn, int line) {\n\
         \x20   char msg[128];\n\
         \x20   snprintf(msg, sizeof msg, form, (long long)i, (long long)n);\n\
         \x20   saanru_fail(\"bounds\", fn, msg, line);\n\
         }\n\
         /* In one comparison, as `n` is never negative. */\n\
         static inline int saanru_in(int64_t i, int64_t n) { return __builtin_expect((uint64_t)i < (uint64_t)n, 1); }\n\
         static int64_t saanru_room(int64_t n, const char* fn, int line) {\n\
         \x20   if (n < 0) saanru_outside(\"negative buffer length %lld\", n, 0, fn, line);\n\
         \x20   if (n > INT64_C(4294967296)) saanru_outside(\"buffer of %lld elements is too large\", n, 0, fn, line);\n\
         \x20   return n;\n\
         }\n\
         __attribute__((noreturn, noinline, cold)) static void saanru_bad_shift(int64_t n, const char* fn, int line) {\n\
         \x20   char msg[80];\n\
         \x20   snprintf(msg, sizeof msg, \"shift amount %lld is outside 0..=63\", (long long)n);\n\
         \x20   saanru_fail(\"overflow\", fn, msg, line);\n\
         }\n\
         static inline int64_t saanru_shift(int64_t n, const char* fn, int line) {\n\
         \x20   if (!saanru_in(n, 64)) saanru_bad_shift(n, fn, line);\n\
         \x20   return n;\n\
         }\n\n",
    );
    if opts.wasm {
        s.push_str("/* A size for a function of C: one that its 32 bits cannot say is more than there is memory. */\nstatic inline void saanru_c_size(int64_t n) { if (n < INT32_MIN || n > (int64_t)SIZE_MAX) saanru_no_memory(); }\n");
        s.push_str(WEB_STACK);
    }
    s.push_str(STACK_GUARD);
    if opts.bounds_checks {
        s.push_str(
            "static inline int64_t saanru_idx(int64_t i, int64_t n, const char* fn, int line) {\n\
             \x20   if (!saanru_in(i, n)) saanru_outside(\"index %lld out of bounds for array of length %lld\", i, n, fn, line);\n\
             \x20   return i;\n\
             }\n",
        );
    } else {
        s.push_str("static int64_t saanru_idx(int64_t i, int64_t n, const char* fn, int line) { (void)n; (void)fn; (void)line; return i; }\n");
    }
    s.push_str(UNSIGNED);
    s.push_str(if opts.bounds_checks { UNSIGNED_INDEX } else { UNSIGNED_INDEX_FAST });
    s.push_str(if opts.check_contracts || opts.bounds_checks { UNSIGNED_CHECKED } else { UNSIGNED_FAST });
    if opts.check_contracts || opts.bounds_checks {
        // Arithmetic: checked overflow in checked mode.
        s.push_str(&arith_checked());
    } else {
        // Fast mode: wrapping is defined by computing in unsigned, which C
        // guarantees wraps. Division stays checked: it is one branch.
        s.push_str(&arith_fast());
    }
    if opts.parallel {
        s.push_str(
            "#define SAANRU_MAX_THREADS 64\n\
             static int64_t saanru_threads(bool sure) {\n\
             \x20   static _Thread_local int64_t cached = 0;\n\
             \x20   (void)sure;\n\
             \x20   if (SAANRU_ALONE(sure)) return 1;\n\
             \x20   if (cached > 0) return cached;\n\
             \x20   int64_t n = 1;\n\
             \x20   const char* e = getenv(\"SAANRU_THREADS\");\n\
             \x20   if (e && *e) { long v = strtol(e, NULL, 10); if (v > 0) n = v; }\n\
             \x20   else { long c = sysconf(_SC_NPROCESSORS_ONLN); if (c > 0) n = c; }\n\
             \x20   if (n > SAANRU_MAX_THREADS) n = SAANRU_MAX_THREADS;\n\
             \x20   cached = n;\n\
             \x20   return n;\n\
             }\n\
             static int64_t saanru_thread_count(void) { return saanru_threads(false); }\n\n",
        );
    }
    s.push_str(
        "static int64_t saanru_f2i(double x) {\n\
         \x20   if (x != x) return 0;\n\
         \x20   if (x >= 9223372036854775807.0) return INT64_MAX;\n\
         \x20   if (x <= -9223372036854775808.0) return INT64_MIN;\n\
         \x20   return (int64_t)x;\n\
         }\n\n",
    );
    s.push_str(
        r#"static inline int64_t saanru_clamp(int64_t v, int64_t lo, int64_t hi) { return v < lo ? lo : v > hi ? hi : v; }
__attribute__((noreturn, noinline, cold)) static void saanru_misfit(int64_t v, int64_t lo, int64_t hi, const char* fn, int line) {
    char msg[96];
    int bits = hi <= 255 ? 8 : hi <= 65535 ? 16 : hi <= 4294967295LL ? 32 : 64;
    snprintf(msg, sizeof msg, "integer overflow: %lld does not fit in `%c%d`", (long long)v, lo < 0 ? 'i' : 'u', bits);
    saanru_fail("overflow", fn, msg, line);
}
static inline int64_t saanru_fit(int64_t v, int64_t lo, int64_t hi, const char* fn, int line) {
    if (v < lo || v > hi) saanru_misfit(v, lo, hi, fn, line);
    return v;
}
static inline int64_t saanru_min_i(int64_t a, int64_t b) { return a < b ? a : b; }
static inline int64_t saanru_max_i(int64_t a, int64_t b) { return a > b ? a : b; }
static inline double saanru_min_d(double a, double b) { return a <= b ? a : b; }
static inline double saanru_max_d(double a, double b) { return a >= b ? a : b; }
#ifdef SAANRU_SOLE
/* The C library takes 4 KB for a file, which means many calls of the system, and 64 KB for some
   devices. A person sees each line at once. */
static void saanru_out_start(void) {
    static char room[16384];
    if (!isatty(1)) setvbuf(stdout, room, _IOFBF, sizeof room);
}
#endif
/* What the program prints goes to the buffer of `stdout`, like what a C function prints. */
static inline void saanru_out(const char* p, size_t n) {
#if defined(SAANRU_SOLE) && defined(__APPLE__)
    /* What `putc_unlocked` does. There is room only if `stdout` is not written by lines. */
    if (stdout->_w > 0 && (size_t)stdout->_w > n) {
        SAANRU_COPY_TEXT((char*)stdout->_p, p, n);
        stdout->_p += n;
        stdout->_w -= (int)n;
        return;
    }
#elif defined(SAANRU_SOLE) && defined(__GLIBC__)
    /* The same. Here the end is before the place if it is written by lines. */
    if (stdout->_IO_write_end - stdout->_IO_write_ptr > (int64_t)n) {
        SAANRU_COPY_TEXT(stdout->_IO_write_ptr, p, n);
        stdout->_IO_write_ptr += n;
        return;
    }
    if (n) fwrite_unlocked(p, 1, n, stdout);
    return;
#elif defined(SAANRU_SOLE)
    if (n) fwrite_unlocked(p, 1, n, stdout);
    return;
#endif
    saanru_write(p, 1, n, stdout);
}
static inline void saanru_put(saanru_str s) { saanru_out(s.ptr, (size_t)s.len); }
static void saanru_put_line(saanru_str s) {
#ifndef SAANRU_SOLE
    /* In one go: it takes the lock of `stdout` once, and lines of threads do not mix. */
    char line[1024];
    if (s.len < (int64_t)sizeof line) {
        saanru_copy(line, s.ptr, (size_t)s.len);
        line[s.len] = '\n';
        saanru_out(line, (size_t)s.len + 1);
        return;
    }
#endif
    saanru_put(s);
    saanru_out("\n", 1);
}
/* Writes `n` so that it ends before `end`, and gives its first digit. */
static char* saanru_digits(char* end, uint64_t n) {
    static const char pairs[] =
        "0001020304050607080910111213141516171819"
        "2021222324252627282930313233343536373839"
        "4041424344454647484950515253545556575859"
        "6061626364656667686970717273747576777879"
        "8081828384858687888990919293949596979899";
    for (; n >= 100; n /= 100) memcpy(end -= 2, pairs + n % 100 * 2, 2);
    if (n < 10) *--end = (char)('0' + n);
    else memcpy(end -= 2, pairs + n * 2, 2);
    return end;
}
/* The same for a number that may be below 0. */
static char* saanru_signed(char* end, int64_t n) {
    char* p = saanru_digits(end, n < 0 ? 0 - (uint64_t)n : (uint64_t)n);
    if (n < 0) *--p = '-';
    return p;
}
static void saanru_put_i64(int64_t n) { char text[24], *end = text + sizeof text, *p = saanru_signed(end, n); saanru_out(p, (size_t)(end - p)); }
static void saanru_put_u64(uint64_t n) { char text[24], *end = text + sizeof text, *p = saanru_digits(end, n); saanru_out(p, (size_t)(end - p)); }
static inline saanru_str saanru_bool_text(bool b) { return b ? (saanru_str){ "true", 4 } : (saanru_str){ "false", 5 }; }
static inline void saanru_put_bool(bool b) { saanru_put(saanru_bool_text(b)); }
/* `x` with that many decimals, and the length of the text. The host of a library may have
   set a locale with another decimal point. */
static int saanru_f64_text(char* out, size_t room, double x, int decimals) {
    if (!isfinite(x)) return snprintf(out, room, "%s", x != x ? "nan" : x < 0 ? "-inf" : "inf");
    int n = snprintf(out, room, "%.*f", decimals, x), at = out[0] == '-';
    while (out[at] >= '0' && out[at] <= '9') at++;
    if (at < n && out[at] != '.') {
        int wide = n - at - decimals;
        out[at] = '.';
        memmove(out + at + 1, out + at + wide, (size_t)decimals + 1);
        n -= wide - 1;
    }
    return n;
}
static void saanru_put_f64(double x) {
    char text[512];
    saanru_out(text, (size_t)saanru_f64_text(text, sizeof text, x, 6));
}
/* `hash`: the interpreter has the same steps. */
static inline uint64_t saanru_mix(uint64_t h, uint64_t word) {
    unsigned __int128 p = (unsigned __int128)(h ^ word) * UINT64_C(0x9E3779B97F4A7C15);
    return (uint64_t)p ^ (uint64_t)(p >> 64);
}
static uint64_t saanru_hash_text(uint64_t h, saanru_str s) {
    int64_t i = 0;
    for (; i + 8 <= s.len; i += 8) {
        uint64_t word;
        memcpy(&word, s.ptr + i, 8);
        h = saanru_mix(h, word);
    }
    uint64_t last = 0;
    for (int64_t j = s.len; j-- > i;) last = last << 8 | (unsigned char)s.ptr[j];
    return saanru_mix(h, last | (uint64_t)(s.len & 255) << 56);
}
static inline bool saanru_str_eq(saanru_str a, saanru_str b) {
    if (a.len != b.len) return false;
    size_t n = (size_t)a.len;
    if (n > 16) return memcmp(a.ptr, b.ptr, n) == 0;
    /* Two parts that may overlap have all of it. */
    if (n >= 8) {
        uint64_t p, q, r, s;
        memcpy(&p, a.ptr, 8); memcpy(&q, b.ptr, 8);
        memcpy(&r, a.ptr + n - 8, 8); memcpy(&s, b.ptr + n - 8, 8);
        return ((p ^ q) | (r ^ s)) == 0;
    }
    if (n >= 4) {
        uint32_t p, q, r, s;
        memcpy(&p, a.ptr, 4); memcpy(&q, b.ptr, 4);
        memcpy(&r, a.ptr + n - 4, 4); memcpy(&s, b.ptr + n - 4, 4);
        return ((p ^ q) | (r ^ s)) == 0;
    }
    return n == 0 || (a.ptr[0] == b.ptr[0] && a.ptr[n / 2] == b.ptr[n / 2] && a.ptr[n - 1] == b.ptr[n - 1]);
}

"#,
    );
    s.push_str(
        r#"/* No more than two words, so that functions take and give it in registers. */
typedef struct { char* ptr; int64_t len; } saanru_string;
static saanru_string saanru_string_new(void) { saanru_string s = { NULL, 0 }; return s; }
/* What a block has room for that has room for `n` bytes. */
static inline int64_t saanru_string_cap(int64_t n) { return ((n > 0 ? n : 1) + 7) / 16 * 16 + 8; }
/* A new block for a text, with room for `cap` bytes. Above the count of its owners it has its size
   in steps of 16 bytes, or 0 if that is not known, as for 32 GB: then it counts as full. */
static inline char* saanru_string_block(void* block, int64_t cap) {
    saanru_hdr* h = (saanru_hdr*)block;
    int64_t steps = (cap + (int64_t)sizeof *h) / 16;
    if (!h) saanru_no_memory();
    h->rc = (steps >> 31 ? 0 : steps << 32) + 1;
    return (char*)(h + 1);
}
/* What the block of a text has room for, or less if it is not known, or not that of one owner. */
static inline int64_t saanru_string_own(const char* ptr) {
    if (!ptr) return 0;
    int64_t rc = SAANRU_RC_READ((const saanru_hdr*)(const void*)ptr - 1);
    return (int32_t)rc > 1 ? 0 : (rc >> 28) - (int64_t)sizeof(saanru_hdr);
}
static inline saanru_string saanru_string_alloc(int64_t n) {
    int64_t cap = saanru_string_cap(n);
    return (saanru_string){ saanru_string_block(saanru_malloc(saanru_block_size(cap)), cap), 0 };
}
static saanru_string saanru_string_clone(saanru_string s) { saanru_hdr_clone(s.ptr); return s; }
static void saanru_string_drop(saanru_string s) {
    if (!s.ptr) return;
    saanru_hdr* h = (saanru_hdr*)(void*)s.ptr - 1;
    if ((int32_t)SAANRU_RC_LESS(h) <= 0) saanru_free(h);
}
static saanru_string saanru_string_from(const char* p, int64_t n) {
    saanru_string s = saanru_string_alloc(n);
    saanru_copy_short(s.ptr, p, (size_t)n);
    s.len = n;
    return s;
}
/* A text of `len` bytes in a block with room for `cap`, which is its own. */
static char* saanru_string_moved(char* ptr, int64_t len, int64_t cap) {
    saanru_hdr* h = ptr ? (saanru_hdr*)(void*)ptr - 1 : NULL;
    size_t size = saanru_block_size(cap = saanru_string_cap(cap));
    /* A large block can grow without a copy, and without room for both. */
    if (h && !SAANRU_RC_SHARED(h)) return saanru_string_block(saanru_grown(h, sizeof *h + (size_t)len, size), cap);
    char* to = saanru_string_block(saanru_malloc(size), cap);
    saanru_copy(to, ptr, (size_t)len);
    saanru_string_drop((saanru_string){ ptr, len });
    return to;
}
/* The same with room for `n` more bytes, and for some that may follow. */
__attribute__((noinline)) static char* saanru_string_room(char* ptr, int64_t len, int64_t n) {
    int64_t cap = 24;
    while (cap < len + n) cap *= 2;
    return saanru_string_moved(ptr, len, cap);
}
/* What is at `p` is not in `s`, unless somebody else has `s` as well. */
__attribute__((always_inline)) static inline void saanru_string_add(saanru_string* s, const char* p, int64_t n) {
    if (n == 0) return;
    char* to = s->ptr;
    int64_t len = s->len;
    if (__builtin_expect(len + n > saanru_string_own(to), 0)) s->ptr = to = saanru_string_room(to, len, n);
    s->len = len + n;
    SAANRU_COPY_TEXT(to + len, p, (size_t)n);
}
static inline saanru_string saanru_string_push(saanru_string s, const char* p, int64_t n) { saanru_string_add(&s, p, n); return s; }
/* What is generated hands a text over in one piece: an operand that is written twice would run twice, as `words[next()]`. */
static inline saanru_str saanru_string_lent(saanru_string s) { return (saanru_str){ s.ptr, s.len }; }
static inline saanru_string saanru_string_of(saanru_str s) { return saanru_string_from(s.ptr, s.len); }
static inline saanru_string saanru_string_with(saanru_string s, saanru_str more) { saanru_string_add(&s, more.ptr, more.len); return s; }
__attribute__((always_inline)) static inline void saanru_string_grow(saanru_string* s, saanru_str more) { saanru_string_add(s, more.ptr, more.len); }
static saanru_string saanru_string_concat(saanru_string a, saanru_string b) {
    a = saanru_string_push(a, b.ptr, b.len);
    saanru_string_drop(b);
    return a;
}
/* The `n` texts, one after the other. */
static saanru_string saanru_join(int64_t n, const saanru_str* parts) {
    int64_t len = 0;
    for (int64_t i = 0; i < n; i++) len += parts[i].len;
    saanru_string s = saanru_string_alloc(len);
    for (int64_t i = 0; i < n; i++) {
        SAANRU_COPY_TEXT(s.ptr + s.len, parts[i].ptr, (size_t)parts[i].len);
        s.len += parts[i].len;
    }
    return s;
}
/* How many bytes the first `most` characters of `s` take. */
static int64_t saanru_chars(saanru_str s, int64_t most) {
    int64_t at = 0;
    for (; at < s.len; at++) {
        if ((s.ptr[at] & 0xC0) != 0x80 && most-- == 0) break;
    }
    return at;
}
/* What stands behind the `:` of a value: see src/text.rs. `side` is one of `<^>`, `0` for zeros
   behind the sign, or `=` where nothing is said. */
typedef struct { saanru_str fill; char side; int64_t width, most; } saanru_layout;
static saanru_string saanru_laid(saanru_string to, saanru_str s, saanru_layout l) {
    if (l.most >= 0) s.len = saanru_chars(s, l.most);
    int64_t room = l.width;
    for (int64_t i = 0; i < s.len && room > 0; i++) room -= (s.ptr[i] & 0xC0) != 0x80;
    int64_t before = l.side == '>' || l.side == '0' ? room : l.side == '^' ? room / 2 : 0;
    if (l.side == '0' && s.len > 0 && (*s.ptr == '-' || *s.ptr == '+')) {
        to = saanru_string_push(to, s.ptr++, 1);
        s.len--;
    }
    for (int64_t i = 0; i < before; i++) to = saanru_string_push(to, l.fill.ptr, l.fill.len);
    to = saanru_string_push(to, s.ptr, s.len);
    for (int64_t i = before; i < room; i++) to = saanru_string_push(to, l.fill.ptr, l.fill.len);
    return to;
}
/* The same for a text that nobody else has. */
static saanru_string saanru_laid_own(saanru_string s, saanru_layout l) {
    saanru_string to = saanru_laid(saanru_string_new(), (saanru_str){ s.ptr, s.len }, l);
    saanru_string_drop(s);
    return to;
}
static saanru_string saanru_laid_f64(double x, int decimals, saanru_layout l) {
    char text[512];
    int n = saanru_f64_text(text, sizeof text, x, decimals);
    return saanru_laid(saanru_string_new(), (saanru_str){ text, n }, l);
}
/* The number at `*at`, up to 1000, or -1 if there is none that is allowed. */
static int64_t saanru_layout_number(const char* p, int64_t* at, int64_t n) {
    int64_t from = *at, value = 0;
    for (; *at < n && p[*at] >= '0' && p[*at] <= '9'; ++*at) {
        value = value * 10 + (p[*at] - '0');
        if (value > 1000) return -1;
    }
    return *at == from || (p[from] == '0' && *at - from > 1) ? -1 : value;
}
static int64_t saanru_utf8_end(const uint8_t* p, int64_t n);
static bool saanru_layout_read(saanru_layout* l, const char* p, int64_t n) {
    *l = (saanru_layout){ { " ", 1 }, '=', 0, -1 };
    int64_t at = 0, first = saanru_chars((saanru_str){ p, n }, 1);
#define SAANRU_SIDE(c) ((c) == '<' || (c) == '^' || (c) == '>')
    if (first < n && SAANRU_SIDE(p[first]) && saanru_utf8_end((const uint8_t*)p, first) == first) {
        l->fill = (saanru_str){ p, first };
        l->side = p[first];
        at = first + 1;
    } else if (n > 0 && SAANRU_SIDE(*p)) {
        l->side = p[at++];
    } else if (n > 1 && *p == '0') {
        l->fill = (saanru_str){ p, 1 };
        l->side = p[at++];
    }
#undef SAANRU_SIDE
    if (at < n && p[at] != '.' && (l->width = saanru_layout_number(p, &at, n)) <= 0) return false;
    if (at < n && p[at] == '.') {
        at++;
        if ((l->most = saanru_layout_number(p, &at, n)) < 0) return false;
    }
    return at == n && (l->side != '0' || l->width > 0);
}
/* What `saanru_put` and the others print, at the end of the text `to`. */
static void saanru_out_to(saanru_string* to, const char* p, size_t n) { *to = saanru_string_push(*to, p, (int64_t)n); }
static void saanru_put_to(saanru_string* to, saanru_str s) { saanru_out_to(to, s.ptr, (size_t)s.len); }
static void saanru_put_to_i64(saanru_string* to, int64_t n) { char text[24], *end = text + sizeof text, *p = saanru_signed(end, n); saanru_out_to(to, p, (size_t)(end - p)); }
static void saanru_put_to_u64(saanru_string* to, uint64_t n) { char text[24], *end = text + sizeof text, *p = saanru_digits(end, n); saanru_out_to(to, p, (size_t)(end - p)); }
static void saanru_put_to_f64(saanru_string* to, double x) { char text[512]; saanru_out_to(to, text, (size_t)saanru_f64_text(text, sizeof text, x, 6)); }
static void saanru_put_to_bool(saanru_string* to, bool b) { saanru_put_to(to, saanru_bool_text(b)); }
static void saanru_put_to_ptr(saanru_string* to, void* p) { char text[32]; saanru_out_to(to, text, (size_t)snprintf(text, sizeof text, "%p", p)); }
static saanru_string saanru_clone_string(saanru_string v) { return saanru_string_clone(v); }
static void saanru_drop_string(saanru_string* v) { saanru_string_drop(*v); *v = saanru_string_new(); }
"#,
    );
    s.push_str(
        "/* Where `n` is in `s` from byte `i` on, or -1. */\n\
         static int64_t saanru_string_find(saanru_str s, saanru_str n, int64_t i) {\n\
         \x20   if (i < 0) i = 0;\n\
         \x20   if (n.len == 0) return i <= s.len ? i : -1;\n\
         \x20   while (i <= s.len - n.len) {\n\
         \x20       const char* p = (const char*)memchr(s.ptr + i, n.ptr[0], (size_t)(s.len - n.len - i + 1));\n\
         \x20       if (!p) return -1;\n\
         \x20       i = p - s.ptr;\n\
         \x20       if (memcmp(p, n.ptr, (size_t)n.len) == 0) return i;\n\
         \x20       i++;\n\
         \x20   }\n\
         \x20   return -1;\n\
         }\n\
         static inline saanru_str saanru_text(const saanru_string* s) {\n\
         \x20   return (saanru_str){ s->ptr, s->len };\n\
         }\n\
         static inline int64_t saanru_str_read(saanru_str s, int64_t i) { return (unsigned char)s.ptr[i]; }\n\
         static inline int64_t saanru_str_byte(saanru_str s, int64_t i, const char* fn, int line) {\n\
         \x20   if (!saanru_in(i, s.len)) saanru_outside(\"byte %lld out of range for string of length %lld\", i, s.len, fn, line);\n\
         \x20   return saanru_str_read(s, i);\n\
         }\n\
         __attribute__((noreturn, noinline, cold)) static void saanru_no_slice(saanru_str s, int64_t a, int64_t b, const char* fn, int line) {\n\
         \x20   char msg[160];\n\
         \x20   if (a < 0 || b > s.len || a > b) snprintf(msg, sizeof msg, \"slice %lld..%lld out of range for string of length %lld\", (long long)a, (long long)b, (long long)s.len);\n\
         \x20   else snprintf(msg, sizeof msg, \"slice %lld..%lld splits a UTF-8 character\", (long long)a, (long long)b);\n\
         \x20   saanru_fail(\"bounds\", fn, msg, line);\n\
         }\n\
         /* Whether byte `i` looks like one inside a character. */\n\
         static inline bool saanru_continues(saanru_str s, int64_t i) { return i < s.len && (s.ptr[i] & 0xC0) == 0x80; }\n\
         /* Whether it is inside one: a text that is no UTF-8 has bytes that only look like it. */\n\
         __attribute__((noinline, cold)) static bool saanru_inside(saanru_str s, int64_t i) {\n\
         \x20   int64_t a = i;\n\
         \x20   while (a > 0 && a > i - 3 && saanru_continues(s, a)) a--;\n\
         \x20   return saanru_utf8_end((const uint8_t*)s.ptr + a, saanru_min_i(s.len - a, 4)) > i - a;\n\
         }\n\
         static inline bool saanru_splits(saanru_str s, int64_t i) { return saanru_continues(s, i) && saanru_inside(s, i); }\n\
         /* A part, which may begin and end inside a character. */\n\
         static inline saanru_str saanru_str_raw_slice(saanru_str s, int64_t a, int64_t b, const char* fn, int line) {\n\
         \x20   if (__builtin_expect(a < 0 || b > s.len || a > b, 0)) saanru_no_slice(s, a, b, fn, line);\n\
         \x20   return (saanru_str){ a ? s.ptr + a : s.ptr, b - a };\n\
         }\n\
         /* The same if it does not. */\n\
         static inline saanru_str saanru_str_slice(saanru_str s, int64_t a, int64_t b, const char* fn, int line) {\n\
         \x20   saanru_str part = saanru_str_raw_slice(s, a, b, fn, line);\n\
         \x20   if (__builtin_expect(saanru_splits(s, a) || saanru_splits(s, b), 0)) saanru_no_slice(s, a, b, fn, line);\n\
         \x20   return part;\n\
         }\n\
         static saanru_string saanru_string_raw_slice(saanru_str s, int64_t a, int64_t b, const char* fn, int line) {\n\
         \x20   s = saanru_str_raw_slice(s, a, b, fn, line);\n\
         \x20   return saanru_string_from(s.ptr, s.len);\n\
         }\n\
         static saanru_string saanru_string_slice(saanru_str s, int64_t a, int64_t b, const char* fn, int line) {\n\
         \x20   s = saanru_str_slice(s, a, b, fn, line);\n\
         \x20   return saanru_string_from(s.ptr, s.len);\n\
         }\n\
         static uint8_t* saanru_bytes_of(saanru_str s) {\n\
         \x20   if (s.len == 0) return NULL;\n\
         \x20   uint8_t* p = (uint8_t*)saanru_hdr_alloc(s.len);\n\
         \x20   memcpy(p, s.ptr, (size_t)s.len);\n\
         \x20   return p;\n\
         }\n\
         /* How many of these bytes are UTF-8 before the first that are not. */\n\
         static int64_t saanru_utf8_end(const uint8_t* p, int64_t n) {\n\
         \x20   const uint64_t high = UINT64_C(0x8080808080808080);\n\
         \x20   int64_t i = 0;\n\
         \x20   while (i < n) {\n\
         \x20       /* Most text is ASCII. */\n\
         \x20       uint64_t w, x, y, z;\n\
         \x20       while (i + 32 <= n && (memcpy(&w, p + i, 8), memcpy(&x, p + i + 8, 8), memcpy(&y, p + i + 16, 8), memcpy(&z, p + i + 24, 8), ((w | x | y | z) & high) == 0)) i += 32;\n\
         \x20       while (i + 8 <= n && (memcpy(&w, p + i, 8), (w & high) == 0)) i += 8;\n\
         #if __BYTE_ORDER__ == __ORDER_LITTLE_ENDIAN__\n\
         \x20       if (i + 8 <= n) i += __builtin_ctzll(w & high) / 8;\n\
         #endif\n\
         \x20       while (i < n && p[i] < 0x80) i++;\n\
         \x20       if (i == n) break;\n\
         \x20       uint8_t c = p[i];\n\
         \x20       int more = c >= 0xF0 ? 3 : c >= 0xE0 ? 2 : 1;\n\
         \x20       if (c < 0xC2 || c > 0xF4 || i + more >= n) return i;\n\
         \x20       uint8_t next = p[i + 1];\n\
         \x20       if ((c == 0xE0 && next < 0xA0) || (c == 0xED && next > 0x9F) || (c == 0xF0 && next < 0x90) || (c == 0xF4 && next > 0x8F)) return i;\n\
         \x20       for (int k = 1; k <= more; k++) if ((p[i + k] & 0xC0) != 0x80) return i;\n\
         \x20       i += more + 1;\n\
         \x20   }\n\
         \x20   return n;\n\
         }\n\
         /* The text that the first `n` bytes are, or an empty one if they are none. */\n\
         static saanru_string saanru_text_of(const uint8_t* p, int64_t len, int64_t n, const char* fn, int line) {\n\
         \x20   if (n < 0 || n > len) saanru_outside(\"length %lld out of range for buffer of length %lld\", n, len, fn, line);\n\
         \x20   return saanru_utf8_end(p, n) == n ? saanru_string_from((const char*)p, n) : saanru_string_new();\n\
         }\n\
         static saanru_string saanru_string_map(saanru_str s, int upper) {\n\
         \x20   saanru_string out = saanru_string_from(s.ptr, s.len);\n\
         \x20   for (int64_t i = 0; i < out.len; i++) {\n\
         \x20       char c = out.ptr[i];\n\
         \x20       if (upper && c >= 'a' && c <= 'z') out.ptr[i] = (char)(c - 32);\n\
         \x20       if (!upper && c >= 'A' && c <= 'Z') out.ptr[i] = (char)(c + 32);\n\
         \x20   }\n\
         \x20   return out;\n\
         }\n\
         static int saanru_ws(char c) { return c == ' ' || c == '\\t' || c == '\\n' || c == '\\r' || c == '\\f'; }\n\
         static saanru_str saanru_str_trim(saanru_str s) {\n\
         \x20   int64_t a = 0, b = s.len;\n\
         \x20   while (a < b && saanru_ws(s.ptr[a])) a++;\n\
         \x20   while (b > a && saanru_ws(s.ptr[b - 1])) b--;\n\
         \x20   return (saanru_str){ a ? s.ptr + a : s.ptr, b - a };\n\
         }\n\
         static saanru_string saanru_string_trim(saanru_str s) { s = saanru_str_trim(s); return saanru_string_from(s.ptr, s.len); }\n\
         /* How much of a text an error has room for. */\n\
         static int saanru_shown(saanru_str s) {\n\
         \x20   int n = (int)(s.len > 200 ? 200 : s.len);\n\
         \x20   while (n > 0 && saanru_splits(s, n)) n--;\n\
         \x20   return n;\n\
         }\n\
         __attribute__((noreturn)) static void saanru_no_number(saanru_str s, const char* what, const char* fn, int line) {\n\
         \x20   char msg[256];\n\
         \x20   snprintf(msg, sizeof msg, \"cannot parse `%.*s` as %s\", saanru_shown(s), s.ptr, what);\n\
         \x20   saanru_fail(\"type\", fn, msg, line);\n\
         }\n\
         __attribute__((noreturn)) static void saanru_no_key(saanru_str key, const char* fn, int line) {\n\
         \x20   char msg[256];\n\
         \x20   snprintf(msg, sizeof msg, \"there is no key `%.*s`\", saanru_shown(key), key.ptr);\n\
         \x20   saanru_fail(\"bounds\", fn, msg, line);\n\
         }\n\
         __attribute__((noreturn)) static void saanru_no_number_key(const char* form, uint64_t key, const char* fn, int line) {\n\
         \x20   char text[32];\n\
         \x20   int n = snprintf(text, sizeof text, form, key);\n\
         \x20   saanru_no_key((saanru_str){ text, n }, fn, line);\n\
         }\n\
         static int64_t saanru_string_parse_int(saanru_str s, const char* fn, int line) {\n\
         \x20   int64_t a = 0, b = s.len;\n\
         \x20   while (a < b && saanru_ws(s.ptr[a])) a++;\n\
         \x20   while (b > a && saanru_ws(s.ptr[b - 1])) b--;\n\
         \x20   int minus = a < b && s.ptr[a] == '-';\n\
         \x20   if (minus || (a < b && s.ptr[a] == '+')) a++;\n\
         \x20   int ok = a < b;\n\
         \x20   int64_t v = 0; /* counts down: the smallest number has no positive counterpart */\n\
         \x20   for (; ok && a < b; a++) {\n\
         \x20       int d = s.ptr[a] - '0';\n\
         \x20       ok = d >= 0 && d <= 9 && v >= (INT64_MIN + d) / 10;\n\
         \x20       if (ok) v = v * 10 - d;\n\
         \x20   }\n\
         \x20   if (!minus && v == INT64_MIN) ok = 0;\n\
         \x20   if (!ok) saanru_no_number(s, \"an integer\", fn, line);\n\
         \x20   return minus ? v : -v;\n\
         }\n\
         /* A number as text, in the 24 bytes of `room`. */\n\
         static saanru_str saanru_digits_u64(uint64_t* room, uint64_t n) { char *end = (char*)(room + 3), *p = saanru_digits(end, n); return (saanru_str){ p, end - p }; }\n\
         static saanru_str saanru_digits_i64(uint64_t* room, int64_t n) { char *end = (char*)(room + 3), *p = saanru_signed(end, n); return (saanru_str){ p, end - p }; }\n\
         static saanru_string saanru_string_from_u64(uint64_t n) { saanru_str s = saanru_digits_u64((uint64_t[3]){ 0 }, n); return saanru_string_from(s.ptr, s.len); }\n\
         static saanru_string saanru_string_from_i64(int64_t n) { saanru_str s = saanru_digits_i64((uint64_t[3]){ 0 }, n); return saanru_string_from(s.ptr, s.len); }\n\
         static int saanru_decimals(int64_t n, const char* fn, int line) {\n\
         \x20   if (!saanru_in(n, 101)) saanru_outside(\"%lld decimals, but 0 to %lld are possible\", n, 100, fn, line);\n\
         \x20   return (int)n;\n\
         }\n\
         static saanru_string saanru_string_from_f64(double x, int decimals) { char buf[512]; int k = saanru_f64_text(buf, sizeof buf, x, decimals); return saanru_string_from(buf, k); }\n\
         #ifdef SAANRU_UNWINDS\n\
         __attribute__((noreturn, noinline, cold)) static void saanru_no_format(saanru_string out, saanru_string* args, int64_t n, const char* msg, const char* fn, int line) {\n\
         \x20   saanru_string_drop(out);\n\
         \x20   for (int64_t i = 0; i < n; i++) saanru_string_drop(args[i]);\n\
         \x20   saanru_fail(\"type\", fn, msg, line);\n\
         }\n\
         #else\n\
         #define saanru_no_format(out, args, n, msg, fn, line) saanru_fail(\"type\", fn, msg, line)\n\
         #endif\n\
         static saanru_string saanru_format(saanru_str tmpl, saanru_string* args, int64_t n, const char* fn, int line) {\n\
         \x20   int64_t room = tmpl.len, ai = 0, from = 0;\n\
         \x20   for (int64_t i = 0; i < n; i++) room += args[i].len;\n\
         \x20   saanru_string out = saanru_string_alloc(room);\n\
         \x20   for (int64_t i = 0; i + 1 < tmpl.len; i++) {\n\
         \x20       char c = tmpl.ptr[i], next = tmpl.ptr[i + 1];\n\
         \x20       bool twice = next == c && (c == '{' || c == '}');\n\
         \x20       if (c == '{' && next == ':') {\n\
         \x20           const char* end = (const char*)memchr(tmpl.ptr + i, '}', (size_t)(tmpl.len - i));\n\
         \x20           saanru_layout l;\n\
         \x20           if (!end || !saanru_layout_read(&l, tmpl.ptr + i + 2, end - (tmpl.ptr + i + 2))) continue;\n\
         \x20           out = saanru_string_push(out, tmpl.ptr + from, i - from);\n\
         \x20           i = end - tmpl.ptr;\n\
         \x20           from = i + 1;\n\
         \x20           if (ai >= n) saanru_no_format(out, args, 0, \"format: not enough arguments\", fn, line);\n\
         \x20           out = saanru_laid(out, (saanru_str){ args[ai].ptr, args[ai].len }, l);\n\
         \x20           saanru_string_drop(args[ai++]);\n\
         \x20           continue;\n\
         \x20       }\n\
         \x20       if (!twice && (c != '{' || next != '}')) continue;\n\
         \x20       /* Of `{{` the first one stays. */\n\
         \x20       out = saanru_string_push(out, tmpl.ptr + from, i + twice - from);\n\
         \x20       from = ++i + 1;\n\
         \x20       if (twice) continue;\n\
         \x20       if (ai >= n) saanru_no_format(out, args, 0, \"format: not enough arguments\", fn, line);\n\
         \x20       out = saanru_string_push(out, args[ai].ptr, args[ai].len);\n\
         \x20       saanru_string_drop(args[ai++]);\n\
         \x20   }\n\
         \x20   if (ai != n) saanru_no_format(out, args + ai, n - ai, \"format: too many arguments\", fn, line);\n\
         \x20   return saanru_string_push(out, tmpl.ptr + from, tmpl.len - from);\n\
         }\n\
         static saanru_str saanru_ptr_read_str(void* p) {\n\
         \x20   const char* c = (const char*)p;\n\
         \x20   saanru_str s = { c, c ? (int64_t)strlen(c) : 0 };\n\
         \x20   return s;\n\
         }\n\
         /* A file is as large as the system says, and one byte more shows that it ends there. */\n\
         static saanru_string saanru_read_all(FILE* f) {\n\
         \x20   struct stat st;\n\
         \x20   bool known = fstat(fileno(f), &st) == 0 && S_ISREG(st.st_mode) && st.st_size > 0;\n\
         \x20   int64_t cap = saanru_string_cap(known ? (int64_t)st.st_size + 1 : 65536);\n\
         \x20   saanru_string s = saanru_string_alloc(cap);\n\
         \x20   for (;;) {\n\
         \x20       int64_t room = cap - s.len, most = 1 << 30; /* `read` of macOS takes less than 2 GB */\n\
         \x20       size_t n = fread(s.ptr + s.len, 1, (size_t)(room < most ? room : most), f);\n\
         \x20       if (n == 0) return s;\n\
         \x20       s.len += (int64_t)n;\n\
         \x20       if (s.len == cap) s.ptr = saanru_string_moved(s.ptr, s.len, cap = saanru_string_cap(2 * cap));\n\
         \x20   }\n\
         }\n\
         static saanru_string saanru_env_var(saanru_str name) {\n\
         \x20   char* p = (char*)saanru_malloc((size_t)name.len + 1);\n\
         \x20   if (!p) saanru_no_memory();\n\
         \x20   saanru_copy(p, name.ptr, (size_t)name.len);\n\
         \x20   p[name.len] = 0;\n\
         \x20   const char* v = getenv(p);\n\
         \x20   saanru_free(p);\n\
         \x20   if (!v) return saanru_string_new();\n\
         \x20   return saanru_string_from(v, (int64_t)strlen(v));\n\
         }\n\
         static int saanru_argc = 0;\n\
         static char** saanru_argv = NULL;\n\
         static saanru_str saanru_arg(int64_t i) {\n\
         \x20   if (i < 0 || i >= (int64_t)saanru_argc) {\n\
         \x20       char msg[96];\n\
         \x20       snprintf(msg, sizeof msg, \"argument %lld out of range (%d arguments)\", (long long)i, saanru_argc);\n\
         \x20       saanru_fail(\"bounds\", \"<builtin>\", msg, 0);\n\
         \x20   }\n\
         \x20   const char* p = saanru_argv[i];\n\
         \x20   saanru_str s = { p, (int64_t)strlen(p) };\n\
         \x20   return s;\n\
         }\n\
         static char* saanru_cstr(saanru_str s) {\n\
         \x20   char* p = (char*)saanru_malloc((size_t)s.len + 1);\n\
         \x20   if (!p) saanru_no_memory();\n\
         \x20   saanru_copy(p, s.ptr, (size_t)s.len); p[s.len] = 0;\n\
         \x20   return p;\n\
         }\n\
         __attribute__((noreturn)) static void saanru_file_fail(saanru_str path, const char* fn, int line) {\n\
         \x20   char why[256];\n\
         \x20   snprintf(why, sizeof why, \": %s (os error %d)\", strerror(errno), errno);\n\
         \x20   saanru_fail_with(\"unsupported\", fn, saanru_message(\"cannot read \", path, why), line);\n\
         }\n\
         static saanru_string saanru_file_read(saanru_str path, const char* fn, int line) {\n\
         \x20   char* p = saanru_cstr(path);\n\
         \x20   FILE* f = fopen(p, \"rb\");\n\
         \x20   if (!f) {\n\
         \x20       int why = errno; saanru_free(p); errno = why;\n\
         \x20       saanru_file_fail(path, fn, line);\n\
         \x20   }\n\
         \x20   saanru_free(p);\n\
         \x20   setvbuf(f, NULL, _IONBF, 0); /* straight into the text */\n\
         \x20   saanru_string s = saanru_read_all(f);\n\
         \x20   if (ferror(f)) {\n\
         \x20       int why = errno; fclose(f); saanru_string_drop(s); errno = why;\n\
         \x20       saanru_file_fail(path, fn, line);\n\
         \x20   }\n\
         \x20   fclose(f);\n\
         \x20   return s;\n\
         }\n\
         static bool saanru_file_write(saanru_str path, saanru_str contents) {\n\
         \x20   char* p = saanru_cstr(path);\n\
         \x20   FILE* f = fopen(p, \"wb\");\n\
         \x20   saanru_free(p);\n\
         \x20   if (!f) return false;\n\
         \x20   bool ok = saanru_write(contents.ptr, 1, (size_t)contents.len, f) == (size_t)contents.len;\n\
         \x20   fclose(f);\n\
         \x20   return ok;\n\
         }\n\
         static bool saanru_file_exists(saanru_str path) {\n\
         \x20   char* p = saanru_cstr(path);\n\
         \x20   FILE* f = fopen(p, \"rb\");\n\
         \x20   saanru_free(p);\n\
         \x20   if (!f) return false;\n\
         \x20   fclose(f);\n\
         \x20   return true;\n\
         }\n\
         static int64_t saanru_file_size(saanru_str path) {\n\
         \x20   char* p = saanru_cstr(path);\n\
         \x20   struct stat st;\n\
         \x20   int rc = stat(p, &st);\n\
         \x20   saanru_free(p);\n\
         \x20   if (rc != 0) return -1;\n\
         \x20   return (int64_t)st.st_size;\n\
         }\n\
         static bool saanru_is_file(saanru_str path) {\n\
         \x20   char* p = saanru_cstr(path);\n\
         \x20   struct stat st;\n\
         \x20   int rc = stat(p, &st);\n\
         \x20   saanru_free(p);\n\
         \x20   return rc == 0 && S_ISREG(st.st_mode);\n\
         }\n\
         static bool saanru_is_dir(saanru_str path) {\n\
         \x20   char* p = saanru_cstr(path);\n\
         \x20   struct stat st;\n\
         \x20   int rc = stat(p, &st);\n\
         \x20   saanru_free(p);\n\
         \x20   return rc == 0 && S_ISDIR(st.st_mode);\n\
         }\n\
         static bool saanru_create_dir(saanru_str path) {\n\
         \x20   char* p = saanru_cstr(path);\n\
         \x20   int rc = mkdir(p, 0755);\n\
         \x20   saanru_free(p);\n\
         \x20   return rc == 0;\n\
         }\n\
         static bool saanru_file_append(saanru_str path, saanru_str contents) {\n\
         \x20   char* p = saanru_cstr(path);\n\
         \x20   FILE* f = fopen(p, \"ab\");\n\
         \x20   saanru_free(p);\n\
         \x20   if (!f) return false;\n\
         \x20   bool ok = saanru_write(contents.ptr, 1, (size_t)contents.len, f) == (size_t)contents.len;\n\
         \x20   fclose(f);\n\
         \x20   return ok;\n\
         }\n\n",
    );
    s
}

/// Runs `saanru_main` on a large stack of its own.
/// The system wants its windows on the first thread, so the program gets one of its own.
const WINDOW_START: &str = r#"#ifndef SAANRU_RUN_STACK
#define SAANRU_RUN_STACK ((size_t)256 << 20)
#endif
static int saanru_window_run(void) { saanru_stack_guard(SAANRU_RUN_STACK); return saanru_main(); }
static int saanru_start(void) { return kw_main(saanru_window_run, SAANRU_RUN_STACK); }
"#;

const OWN_STACK: &str = r#"#include <pthread.h>
#ifndef SAANRU_RUN_STACK
#define SAANRU_RUN_STACK ((size_t)256 << 20)
#endif
static void* saanru_main_thread(void* code) { saanru_stack_guard(SAANRU_RUN_STACK); *(int*)code = saanru_main(); return NULL; }
static int saanru_start(void) {
    pthread_attr_t attr; pthread_t t; int code = 0;
    if (pthread_attr_init(&attr) == 0 && pthread_attr_setstacksize(&attr, SAANRU_RUN_STACK) == 0 &&
        pthread_create(&t, &attr, saanru_main_thread, &code) == 0) { pthread_join(t, NULL); return code; }
    saanru_stack_guard(0);
    return saanru_main();
}
"#;

/// Threads have as much stack as the program itself, since the system gives them little, and
/// say when it is full.
const THREADS: &str = r#"static size_t saanru_main_stack(void) {
    struct rlimit lim;
    if (getrlimit(RLIMIT_STACK, &lim) != 0 || lim.rlim_cur == RLIM_INFINITY || lim.rlim_cur > SAANRU_RUN_STACK) return SAANRU_RUN_STACK;
    size_t page = 65536, size = ((size_t)lim.rlim_cur + page - 1) / page * page;
    return size < ((size_t)1 << 20) ? (size_t)1 << 20 : size;
}
#ifdef SAANRU_LIBRARY
/* What happens at a fault is up to the host. */
#define SAANRU_THREAD_GUARD() ((void)0)
#else
#define SAANRU_THREAD_GUARD() saanru_stack_guard(SAANRU_THREAD_STACK)
#endif
__attribute__((unused)) static int saanru_thread_new(pthread_t* t, void* (*run)(void*), void* arg) {
    pthread_attr_t attr;
    int err = pthread_attr_init(&attr);
    if (err) return err;
    err = pthread_attr_setstacksize(&attr, SAANRU_THREAD_STACK);
    if (!err) err = pthread_create(t, &attr, run, arg);
    pthread_attr_destroy(&attr);
    return err;
}
"#;

/// What the process of one test does.
const TEST_RUN: &str = r#"
static void saanru_test_run(int argc, char** argv) {
    saanru_argc = argc; saanru_argv = argv;
    int ok = saanru_start();
    saanru_test_result(ok ? NULL : "returned false");
    fflush(stdout);
    _exit(ok ? SAANRU_TEST_OK : SAANRU_TEST_FAILED);
}
"#;

/// Each test runs in a process of its own, so that one that crashes, runs out
/// of stack or exits only fails itself. The child prints its result; the
/// parent speaks up when it could not.
const TEST_MAIN: &str = r#"
int main(int argc, char** argv) {
    int count = (int)(sizeof saanru_tests / sizeof saanru_tests[0]) - 1, failed = 0;
#ifdef SAANRU_TEST_REUSE
    saanru_test_linked_with();
#endif
    for (saanru_test = 0; saanru_test < count; saanru_test++) {
#ifdef SAANRU_TEST_REUSE
        const char *record = saanru_test_records[saanru_test];
        if (saanru_test_hit(record)) {
#ifdef SAANRU_RUN_JSON
            printf("{\"test\":\"%s\",\"status\":\"ok\",\"cached\":true}\n", saanru_tests[saanru_test]);
#else
            printf("test %s ... ok (cached)\n", saanru_tests[saanru_test]);
#endif
            continue;
        }
#endif
        fflush(stdout);
        pid_t pid = fork();
        if (pid == 0) saanru_test_run(argc, argv);
        int st = 0;
        while (pid > 0 && waitpid(pid, &st, 0) < 0 && errno == EINTR) {}
        if (pid > 0 && WIFEXITED(st) && WEXITSTATUS(st) == SAANRU_TEST_OK) {
#ifdef SAANRU_TEST_REUSE
            saanru_test_save(record);
#endif
            continue;
        }
        failed++;
        if (pid > 0 && WIFEXITED(st) && WEXITSTATUS(st) == SAANRU_TEST_FAILED) continue;
        char why[96];
        if (pid < 0) snprintf(why, sizeof why, "cannot start a process");
        else if (WIFSIGNALED(st)) snprintf(why, sizeof why, "killed by signal %d (%s)", WTERMSIG(st), strsignal(WTERMSIG(st)));
        else snprintf(why, sizeof why, "the process exited with status %d", WEXITSTATUS(st));
        saanru_test_result(why);
    }
#ifdef SAANRU_RUN_JSON
    printf("{\"tests\":%d,\"failed\":%d}\n", count, failed);
#else
    printf("%d test(s), %d failed\n", count, failed);
#endif
    return failed ? 1 : 0;
}
"#;

/// Says how a test went.
const TEST_RESULT: &str = r#"
#ifdef SAANRU_RUN_JSON
static void saanru_json(const char* s) {
    for (; *s; s++) {
        unsigned char c = (unsigned char)*s;
        if (c == '"' || c == '\\') printf("\\%c", c);
        else if (c == '\n') fputs("\\n", stdout);
        else if (c == '\t') fputs("\\t", stdout);
        else if (c == '\r') fputs("\\r", stdout);
        else if (c < 0x20) printf("\\u%04x", c);
        else if (c < 0x80) putchar(c);
        else {
            /* JSON has to be UTF-8, and a text of the program need not be. One sign stands for as many
               bytes as could begin a character. */
            const unsigned char* p = (const unsigned char*)s;
            int all = c < 0xC2 || c > 0xF4 ? 0 : c >= 0xF0 ? 4 : c >= 0xE0 ? 3 : 2, n = 1;
            int low = c == 0xE0 ? 0xA0 : c == 0xF0 ? 0x90 : 0x80, high = c == 0xED ? 0x9F : c == 0xF4 ? 0x8F : 0xBF;
            for (; n < all && p[n] >= low && p[n] <= high; n++) { low = 0x80; high = 0xBF; }
            if (n == all) fwrite(s, 1, (size_t)n, stdout);
            else fputs("\xEF\xBF\xBD", stdout);
            s += n - 1;
        }
    }
}
#endif
#ifdef SAANRU_TEST
#define SAANRU_ERROR_EXIT SAANRU_TEST_FAILED
static void saanru_test_result(const char* why) {
#ifdef SAANRU_RUN_JSON
    printf("{\"test\":\"%s\",\"status\":\"%s\"", saanru_tests[saanru_test], why ? "failed" : "ok");
    if (why) { fputs(",\"message\":\"", stdout); saanru_json(why); putchar('"'); }
    fputs("}\n", stdout);
#else
    if (why) printf("test %s ... FAILED (%s)\n", saanru_tests[saanru_test], why);
    else printf("test %s ... ok\n", saanru_tests[saanru_test]);
#endif
}
#else
#define SAANRU_ERROR_EXIT 2
#endif
"#;

/// Prints a runtime error the way the interpreter does. `saanru run` adds the
/// source line, or prints JSON with `--json`.
const REPORT: &str = r#"
static const char* saanru_error_code(const char* kind) {
    static const char* const codes[][2] = {
        { "bounds", "E_RUNTIME_BOUNDS" }, { "overflow", "E_RUNTIME_OVERFLOW" },
        { "division by zero", "E_RUNTIME_DIV_ZERO" }, { "contract", "E_RUNTIME_CONTRACT" },
        { "type", "E_RUNTIME_TYPE" }, { "stack", "E_RUNTIME_STACK" }, { "deadlock", "E_RUNTIME_DEADLOCK" },
        { "python", "E_RUNTIME_PYTHON" }, { "javascript", "E_RUNTIME_JAVASCRIPT" }, { "rust", "E_RUNTIME_RUST" },
    };
    for (size_t i = 0; i < sizeof codes / sizeof codes[0]; i++) if (strcmp(kind, codes[i][0]) == 0) return codes[i][1];
    return "E_RUNTIME_UNSUPPORTED";
}
#if defined(SAANRU_RUN_JSON) && !defined(SAANRU_TEST)
/* The suggested fix, as `fix_in` in main.rs finds it: after the first semicolon that is not in backticks. */
static const char* saanru_fix_in(const char* msg) {
    for (int inside = 0; *msg; msg++) {
        if (*msg == '`') inside = !inside;
        else if (!inside && msg[0] == ';' && msg[1] == ' ') return msg + 2;
    }
    return NULL;
}
#endif
// `fn` is NULL when the function is not known, `at` 0 when the place is not.
static void saanru_report(const char* kind, const char* fn, const char* msg, int at) {
    saanru_site site = SAANRU_SITE(at);
    const char* file = saanru_files[site.file];
#if defined(SAANRU_TEST) && defined(SAANRU_RUN_JSON)
    printf("{\"test\":\"%s\",\"status\":\"failed\",\"message\":\"", saanru_tests[saanru_test]);
    if (fn) { saanru_json(fn); fputs(": ", stdout); }
    saanru_json(msg);
    printf("\",\"code\":\"%s\",\"file\":\"", saanru_error_code(kind));
    saanru_json(file);
    printf("\",\"line\":%d,\"col\":%d}\n", site.line, site.col);
    fflush(stdout);
#elif defined(SAANRU_TEST)
    printf("test %s ... FAILED (%s%s%s)\n", saanru_tests[saanru_test], fn ? fn : "", fn ? ": " : "", msg);
    if (at) printf("  --> %s:%d:%d\n", file, site.line, site.col);
    fflush(stdout);
#elif defined(SAANRU_RUN_JSON)
    fputs("{\"file\":\"", stdout);
    saanru_json(file);
    printf("\",\"line\":%d,\"col\":%d,\"phase\":\"runtime\",\"code\":\"%s\",\"message\":\"", site.line, site.col, saanru_error_code(kind));
    if (fn) { saanru_json(fn); fputs(": ", stdout); }
    saanru_json(msg);
    const char* fix = saanru_fix_in(msg);
    if (fix) { fputs("\",\"hint\":\"", stdout); saanru_json(fix); }
    fputs("\"}\n", stdout);
    fflush(stdout);
#else
    fflush(stdout);
    fprintf(stderr, "runtime error[%s] (%s)", saanru_error_code(kind), kind);
    if (fn) fprintf(stderr, " in `%s`", fn);
    fprintf(stderr, ": %s\n", msg);
    if (at == 0) return;
    fprintf(stderr, "  --> %s:%d:%d\n", file, site.line, site.col);
#ifdef SAANRU_RUN
    FILE* f = fopen(file, "rb");
    if (!f) return;
    int c = 0;
    for (int line = 1; line < site.line && c != EOF;) if ((c = getc(f)) == '\n') line++;
    if (c != EOF && (c = getc(f)) != EOF) {
        int pad = snprintf(NULL, 0, "%d", site.line);
        fprintf(stderr, "%*s |\n%d | ", pad, "", site.line);
        for (; c != EOF && c != '\n'; c = getc(f)) {
            if (c == '\t') fputs("    ", stderr);
            else if (c != '\r') putc(c, stderr);
        }
        fprintf(stderr, "\n%*s | %*s^\n", pad, "", site.col > 1 ? site.col - 1 : 0, "");
    }
    fclose(f);
#endif
#endif
}
"#;

/// What stops the program when C calls a function of it on a thread that nobody gave it to C on.
const CALLED_AWAY: &str = "C called this on another thread than the one that gave it to C, the only one where it can run; from there it can send to a `std::task::Port`";

/// Where C finds a closure that it was given, and on which thread. A variable of the thread costs a
/// call on a Mac, and a program with one thread need not pay that: which one it is on says a register.
const CALLBACKS: &str = r#"#if defined(SAANRU_ONE_THREAD) && defined(__APPLE__) && defined(__aarch64__)
#define SAANRU_CB_SLOT
static uintptr_t saanru_cb_home;
static inline uintptr_t saanru_cb_thread(void) { uintptr_t at; __asm__("mrs %0, TPIDRRO_EL0" : "=r"(at)); return at & ~(uintptr_t)7; }
#define SAANRU_CB_GIVEN() (void)(saanru_cb_home = saanru_cb_thread())
#define SAANRU_CB_HERE(slot) __builtin_expect(saanru_cb_home == saanru_cb_thread(), 1)
#else
#define SAANRU_CB_SLOT _Thread_local
#define SAANRU_CB_GIVEN() ((void)0)
#define SAANRU_CB_HERE(slot) __builtin_expect((slot).f != NULL, 1)
#endif
"#;

/// Tools that look for errors with memory want every block from `malloc`, and all of them
/// back before the program ends.
const CHECK_MEMORY: &str = r#"#ifndef SAANRU_CHECK_MEMORY
#if defined(__SANITIZE_ADDRESS__) || defined(__SANITIZE_THREAD__)
#define SAANRU_CHECK_MEMORY 1
#elif defined(__has_feature)
#if __has_feature(address_sanitizer) || __has_feature(thread_sanitizer) || __has_feature(memory_sanitizer)
#define SAANRU_CHECK_MEMORY 1
#endif
#endif
#endif
/* What `main` still has at the end is not given back piece by piece. */
#ifdef SAANRU_CHECK_MEMORY
#define SAANRU_AT_END(drop) drop
#else
#define SAANRU_AT_END(drop) ((void)0)
#endif
"#;

/// Memory of a library belongs to the call that allocated it, so that a call
/// that fails, and leaves its frames without dropping anything, gives it all
/// back. A thread may still be using some of it: the last one out frees it.
/// What an object of another language owns stays until that is gone.
const CALLS: &str = r#"#ifdef SAANRU_LIBRARY
typedef struct saanru_block {
    struct saanru_block *prev, *next;
    struct saanru_call* call;
    int64_t lent; /* its owners in another language, or what a function of Saanru there is */
} saanru_block;
enum { SAANRU_LENT_CODE = -1, SAANRU_LENT_DEAD = -2 };
typedef struct saanru_call {
    saanru_block blocks; /* the ends of a ring */
    int64_t running;    /* the call itself, and its threads */
    bool failed;
#ifdef SAANRU_ATOMIC_RC
    pthread_mutex_t lock;
    struct saanru_spawned* threads; /* not joined yet */
#endif
} saanru_call;
static _Thread_local saanru_call* saanru_now;
#ifdef SAANRU_ATOMIC_RC
typedef struct saanru_spawned { struct saanru_spawned* next; saanru_call* call; pthread_t t, lender; bool lends; } saanru_spawned;
#define SAANRU_LOCK(c) ((void)pthread_mutex_lock(&(c)->lock))
#define SAANRU_UNLOCK(c) ((void)pthread_mutex_unlock(&(c)->lock))
/* Taken before that of a call. */
static pthread_mutex_t saanru_lent_lock = PTHREAD_MUTEX_INITIALIZER;
#define SAANRU_LENT_LOCK() ((void)pthread_mutex_lock(&saanru_lent_lock))
#define SAANRU_LENT_UNLOCK() ((void)pthread_mutex_unlock(&saanru_lent_lock))
#else
#define SAANRU_LOCK(c) ((void)0)
#define SAANRU_UNLOCK(c) ((void)0)
#define SAANRU_LENT_LOCK() ((void)0)
#define SAANRU_LENT_UNLOCK() ((void)0)
#endif
/* Without threads a call ends last, so its record can be in its frame. */
static saanru_call* saanru_call_begin(saanru_call* c) {
#ifdef SAANRU_ATOMIC_RC
    c = (saanru_call*)malloc(sizeof *c);
    if (!c) return NULL;
    pthread_mutex_init(&c->lock, NULL);
    c->threads = NULL;
#endif
    c->blocks.prev = c->blocks.next = &c->blocks;
    c->running = 1;
    c->failed = false;
    return c;
}
static void saanru_call_gone(saanru_call* c) {
#ifdef SAANRU_ATOMIC_RC
    pthread_mutex_destroy(&c->lock);
    free(c);
#else
    (void)c;
#endif
}
static void* saanru_own(saanru_block* b) {
    if (!b) return NULL;
    b->lent = 0;
    saanru_call* c = b->call = saanru_now;
    if (c) {
        SAANRU_LOCK(c);
        b->prev = &c->blocks;
        b->next = c->blocks.next;
        b->next->prev = b;
        c->blocks.next = b;
        SAANRU_UNLOCK(c);
    }
    return b + 1;
}
static void* saanru_malloc(size_t n) { return saanru_own((saanru_block*)malloc(sizeof(saanru_block) + n)); }
static void* saanru_calloc(size_t n) { return saanru_own((saanru_block*)calloc(1, sizeof(saanru_block) + n)); }
static void saanru_free(void* p) {
    if (!p) return;
    saanru_block* b = (saanru_block*)p - 1;
    saanru_call* c = b->call;
    if (c) {
        SAANRU_LOCK(c);
        b->prev->next = b->next;
        b->next->prev = b->prev;
        bool last = c->running == 0 && c->blocks.next == &c->blocks;
        SAANRU_UNLOCK(c);
        if (last) saanru_call_gone(c);
    }
    free(b);
}
static void saanru_call_leave(saanru_call* c, bool failed) {
    if (!c) return;
    saanru_block* rest = NULL;
    SAANRU_LENT_LOCK();
    SAANRU_LOCK(c);
    if (failed) c->failed = true;
    bool last = --c->running == 0;
    if (last && c->failed && c->blocks.next != &c->blocks) {
        rest = c->blocks.next;
        c->blocks.prev->next = NULL;
        c->blocks.prev = c->blocks.next = &c->blocks;
    }
#ifndef SAANRU_ATOMIC_RC
    /* Something that outlives its call must not point to the record. */
    if (last) for (saanru_block* b = c->blocks.next; b != &c->blocks; b = b->next) b->call = NULL;
#endif
    bool gone = last && c->blocks.next == &c->blocks;
#ifdef SAANRU_ATOMIC_RC
    saanru_spawned* ended = last ? c->threads : NULL;
    if (last) c->threads = NULL;
#endif
    SAANRU_UNLOCK(c);
#ifdef SAANRU_ATOMIC_RC
    /* Nobody has the handles of these any more, and they have all left. */
    while (ended) {
        saanru_spawned* next = ended->next;
        if (pthread_equal(ended->t, pthread_self())) pthread_detach(ended->t);
        else pthread_join(ended->t, NULL);
        free(ended);
        ended = next;
    }
#endif
    while (rest) {
        saanru_block* next = rest->next;
        if (!rest->lent) free(rest);
        else {
            rest->call = NULL;
            /* The owners in the call are gone, and what a function captured is as well. */
            if (rest->lent > 0) ((saanru_hdr*)(rest + 1))->rc = rest->lent;
            else rest->lent = SAANRU_LENT_DEAD;
        }
        rest = next;
    }
    SAANRU_LENT_UNLOCK();
    if (gone) saanru_call_gone(c);
}
#ifdef SAANRU_ATOMIC_RC
static saanru_call* saanru_call_enter(void) {
    saanru_call* c = saanru_now;
    if (c) {
        SAANRU_LOCK(c);
        c->running++;
        SAANRU_UNLOCK(c);
    }
    return c;
}
#endif
/* The block `p` of `old` bytes with room for `n`, or NULL. */
static void* saanru_grown(void* p, size_t old, size_t n) {
    void* to = saanru_malloc(n);
    if (to) { memcpy(to, p, old < n ? old : n); saanru_free(p); }
    return to;
}
#else
#define saanru_malloc(n) malloc(n)
#define saanru_calloc(n) calloc(1, n)
#define saanru_free(p) free(p)
#define saanru_grown(p, old, n) realloc(p, n)
#endif
"#;

/// A failed call into a library leaves its frames, so it first waits for the
/// threads that hold references into them.
const LENT_THREADS: &str = r#"
#ifdef SAANRU_LIBRARY
/* The new thread waits for the lock before it leaves, so it is in the list by then. */
static saanru_thread saanru_spawned_new(saanru_spawned* s, bool lends) {
    saanru_call* c = s->call;
    s->lends = lends;
    s->lender = pthread_self();
    s->next = c->threads;
    c->threads = s;
    SAANRU_UNLOCK(c);
    return (saanru_thread)(uintptr_t)s | 1;
}
static void saanru_spawned_join(saanru_spawned* s) {
    /* A copy of a handle may be joined a second time. */
    saanru_call* c = saanru_now;
    SAANRU_LOCK(c);
    saanru_spawned** at = &c->threads;
    while (*at && *at != s) at = &(*at)->next;
    bool here = *at != NULL;
    if (here) *at = s->next;
    SAANRU_UNLOCK(c);
    if (!here) return;
    pthread_join(s->t, NULL);
    free(s);
}
static void saanru_settle(void) {
    saanru_call* c = saanru_now;
    while (c) {
        SAANRU_LOCK(c);
        saanru_spawned* s = c->threads;
        while (s && !(s->lends && pthread_equal(s->lender, pthread_self()))) s = s->next;
        SAANRU_UNLOCK(c);
        if (!s) return;
        saanru_spawned_join(s);
    }
}
#undef SAANRU_SETTLE
#define SAANRU_SETTLE() saanru_settle()
#endif
"#;

/// Turns a fault next to the main stack's end into Saanru's own error, since a
/// bare SIGSEGV says nothing about the runaway recursion behind it.
const STACK_GUARD: &str = r#"
#if defined(__has_feature)
#if __has_feature(address_sanitizer)
#define SAANRU_NO_STACK_GUARD 1
#endif
#endif
#if defined(__SANITIZE_ADDRESS__) || defined(__wasi__)
#define SAANRU_NO_STACK_GUARD 1
#endif
#ifndef SAANRU_NO_STACK_GUARD
static SAANRU_PER_THREAD uintptr_t saanru_stack_top, saanru_stack_size;
static bool (*saanru_fault_in_task)(uintptr_t at);
static void saanru_on_fault(int sig, siginfo_t* info, void* ctx) {
    (void)ctx;
    uintptr_t at = (uintptr_t)info->si_addr;
    // A large local array faults well past the end, hence the wide margin.
    if ((saanru_fault_in_task && saanru_fault_in_task(at)) || (at < saanru_stack_top && saanru_stack_top - at < saanru_stack_size + ((uintptr_t)1 << 30))) {
        SAANRU_IN_ORDER();
        saanru_report("stack", NULL, "stack overflow: recursion is too deep or a local array is too large", 0);
#ifdef SAANRU_ENDS
        SAANRU_ENDS(SAANRU_ERROR_EXIT);
#endif
        _exit(SAANRU_ERROR_EXIT);
    }
    signal(sig, SIG_DFL);
    raise(sig);
}
// Has the calling thread handle its faults on another stack than the one that is full.
static void saanru_fault_stack(void) {
    static SAANRU_PER_THREAD char alt[65536];
    stack_t ss;
    memset(&ss, 0, sizeof ss);
    ss.ss_sp = alt;
    ss.ss_size = sizeof alt;
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_sigaction = saanru_on_fault;
    sa.sa_flags = SA_SIGINFO | SA_ONSTACK;
    sigemptyset(&sa.sa_mask);
    if (sigaltstack(&ss, NULL) != 0) return;
    sigaction(SIGSEGV, &sa, NULL);
    sigaction(SIGBUS, &sa, NULL);
}
// `size` is the calling thread's stack, 0 for the main one.
static void saanru_stack_guard(size_t size) {
    int here = 0;
    struct rlimit lim;
    if (size == 0) {
        if (getrlimit(RLIMIT_STACK, &lim) != 0 || lim.rlim_cur == RLIM_INFINITY) return;
        size = (size_t)lim.rlim_cur;
    }
    saanru_stack_top = (uintptr_t)&here + 65536;
    saanru_stack_size = (uintptr_t)size + 65536;
    saanru_fault_stack();
}
#elif defined(SAANRU_WEB)
static void saanru_stack_guard(size_t size) { (void)size; saanru_web_first(); }
#else
static void saanru_stack_guard(size_t size) { (void)size; }
#endif

"#;

/// The same in a page. Nothing there faults next to the end of a stack for C, and that of a task
/// ends in the middle of the memory. So `src/wasi.rs` has every function that makes its part of
/// the stack look at `saanru_web_floor`, and call `saanru_web_over` below that. What the C library
/// needs is left under it. A page also calls that when its own stack is full.
const WEB_STACK: &str = r#"
/* What a pointer becomes that goes to a function of C. C++ wants to know. */
#ifdef __cplusplus
struct saanru_any { const volatile void* p; template <class T> operator T*() const { return (T*)p; } };
#define SAANRU_ANY (saanru_any)(const volatile void*)
namespace std { void terminate() noexcept { abort(); } }
#else
#define SAANRU_ANY (void*)
#endif
#ifdef SAANRU_WEB
#define SAANRU_WEB_MARGIN ((size_t)1 << 14)
extern char __stack_low, __stack_high;
__asm__(".globaltype __stack_pointer, i32\n.globaltype saanru_web_floor, i32\nsaanru_web_floor:\n.globaltype saanru_web_room, i32\nsaanru_web_room:\n");
#define SAANRU_WEB_TOP(p) __asm__ volatile("global.get __stack_pointer\nlocal.set %0" : "=r"(p))
#define SAANRU_WEB_SET_TOP(p) __asm__ volatile("local.get %0\nglobal.set __stack_pointer" : : "r"(p))
/* The stack in use may have `room` bytes from `floor` on. */
__attribute__((always_inline)) static inline void saanru_web_bounds(const char* floor, size_t room) {
    __asm__ volatile("local.get %0\nglobal.set saanru_web_floor\nlocal.get %1\nglobal.set saanru_web_room" : : "r"(floor), "r"(room));
}
__attribute__((always_inline)) static inline void saanru_web_first(void) { saanru_web_bounds(&__stack_low + SAANRU_WEB_MARGIN, (size_t)(&__stack_high - &__stack_low) - SAANRU_WEB_MARGIN); }
__attribute__((noinline, noreturn)) static void saanru_web_say(void) {
    saanru_report("stack", NULL, "stack overflow: recursion is too deep or a local array is too large", 0);
    _exit(SAANRU_ERROR_EXIT);
}
/* Where `malloc` has its memory from, in place of the one of the C library. A browser may look through all
   that JavaScript has each time that the memory grows, so it grows by an eighth at least. What nobody has
   asked for yet stays here. */
void* sbrk(intptr_t more) {
    static size_t given; /* all in pages, 65,536 of which are more bytes than a size can say */
    size_t page = 65536, have = __builtin_wasm_memory_size(0), need = (size_t)more / page;
    if (!given) given = have;
    if (need > have - given) {
        size_t least = need - (have - given), much = have / 8;
        if ((much <= least || __builtin_wasm_memory_grow(0, much) == SIZE_MAX) && __builtin_wasm_memory_grow(0, least) == SIZE_MAX) {
            errno = ENOMEM;
            return (void*)-1;
        }
    }
    given += need;
    return (void*)((given - need) * page);
}
/* Nothing goes on after this, so it can have the end of the first stack. */
void saanru_web_over(void) __asm__("saanru_web_over");
__attribute__((export_name("saanru_web_over"), noinline, noreturn)) void saanru_web_over(void) {
    saanru_web_bounds(NULL, SIZE_MAX);
    SAANRU_WEB_SET_TOP(&__stack_low + 4 * SAANRU_WEB_MARGIN);
    saanru_web_say();
}
#endif
"#;

/// Arithmetic on `u64`. An operation with a signed operand is computed in 128 bits.
const UNSIGNED: &str = r#"__extension__ typedef __int128 saanru_wide;
static uint64_t saanru_f2u(double x) {
    if (!(x > 0)) return 0;
    if (x >= 18446744073709551616.0) return UINT64_MAX;
    return (uint64_t)x;
}
static inline uint64_t saanru_min_u(uint64_t a, uint64_t b) { return a < b ? a : b; }
static inline uint64_t saanru_max_u(uint64_t a, uint64_t b) { return a > b ? a : b; }
static uint64_t saanru_shift_u(uint64_t n, const char* fn, int line) {
    if (__builtin_expect(n > 63, 0)) {
        char msg[80];
        snprintf(msg, sizeof msg, "shift amount %llu is outside 0..=63", (unsigned long long)n);
        saanru_fail("overflow", fn, msg, line);
    }
    return n;
}
static uint64_t saanru_div_u(uint64_t a, uint64_t b, const char* fn, int line) {
    if (b == 0) saanru_fail("division by zero", fn, "integer division by zero", line);
    return a / b;
}
static uint64_t saanru_rem_u(uint64_t a, uint64_t b, const char* fn, int line) {
    if (b == 0) saanru_fail("division by zero", fn, "integer remainder by zero", line);
    return a % b;
}
static saanru_wide saanru_exact(saanru_wide a, char op, saanru_wide b, const char* fn, int line) {
    if (b == 0 && op == '/') saanru_fail("division by zero", fn, "integer division by zero", line);
    if (b == 0 && op == '%') saanru_fail("division by zero", fn, "integer remainder by zero", line);
    return op == '+' ? a + b : op == '-' ? a - b : op == '*' ? a * b : op == '/' ? a / b : a % b;
}
"#;

const UNSIGNED_INDEX: &str = r#"static int64_t saanru_index_u(uint64_t i, const char* fn, int line) {
    if (__builtin_expect(i > INT64_MAX, 0)) {
        char msg[80];
        snprintf(msg, sizeof msg, "index %llu out of bounds", (unsigned long long)i);
        saanru_fail("bounds", fn, msg, line);
    }
    return (int64_t)i;
}
"#;

const UNSIGNED_INDEX_FAST: &str = "static int64_t saanru_index_u(uint64_t i, const char* fn, int line) { (void)fn; (void)line; return (int64_t)i; }\n";

const UNSIGNED_CHECKED: &str = r#"__attribute__((noreturn, noinline, cold)) static void saanru_overflow_u(saanru_wide a, char op, saanru_wide b, int u, const char* fn, int line) {
    char x[24], y[24], msg[128];
    snprintf(x, sizeof x, a < 0 ? "%lld" : "%llu", (unsigned long long)a);
    snprintf(y, sizeof y, b < 0 ? "%lld" : "%llu", (unsigned long long)b);
    snprintf(msg, sizeof msg, "integer overflow: %s %c %s does not fit in `%s`", x, op, y, u ? "u64" : "i64");
    saanru_fail("overflow", fn, msg, line);
}
static uint64_t saanru_add_u(uint64_t a, uint64_t b, const char* fn, int line) { uint64_t r; if (__builtin_add_overflow(a, b, &r)) saanru_overflow_u(a, '+', b, 1, fn, line); return r; }
static uint64_t saanru_sub_u(uint64_t a, uint64_t b, const char* fn, int line) { uint64_t r; if (__builtin_sub_overflow(a, b, &r)) saanru_overflow_u(a, '-', b, 1, fn, line); return r; }
static uint64_t saanru_mul_u(uint64_t a, uint64_t b, const char* fn, int line) { uint64_t r; if (__builtin_mul_overflow(a, b, &r)) saanru_overflow_u(a, '*', b, 1, fn, line); return r; }
static uint64_t saanru_mix_u(saanru_wide a, char op, saanru_wide b, const char* fn, int line) {
    saanru_wide r = saanru_exact(a, op, b, fn, line);
    if (r < 0 || r > (saanru_wide)UINT64_MAX) saanru_overflow_u(a, op, b, 1, fn, line);
    return (uint64_t)r;
}
static int64_t saanru_mix_i(saanru_wide a, char op, saanru_wide b, const char* fn, int line) {
    saanru_wide r = saanru_exact(a, op, b, fn, line);
    if (r < (saanru_wide)INT64_MIN || r > (saanru_wide)INT64_MAX) saanru_overflow_u(a, op, b, 0, fn, line);
    return (int64_t)r;
}
"#;

const UNSIGNED_FAST: &str = r#"static uint64_t saanru_add_u(uint64_t a, uint64_t b, const char* fn, int line) { (void)fn; (void)line; return a + b; }
static uint64_t saanru_sub_u(uint64_t a, uint64_t b, const char* fn, int line) { (void)fn; (void)line; return a - b; }
static uint64_t saanru_mul_u(uint64_t a, uint64_t b, const char* fn, int line) { (void)fn; (void)line; return a * b; }
static uint64_t saanru_mix_u(saanru_wide a, char op, saanru_wide b, const char* fn, int line) { return (uint64_t)saanru_exact(a, op, b, fn, line); }
static int64_t saanru_mix_i(saanru_wide a, char op, saanru_wide b, const char* fn, int line) { return (int64_t)(uint64_t)saanru_exact(a, op, b, fn, line); }
"#;

fn arith_checked() -> String {
    let mut s = String::new();
    s.push_str(
        "__attribute__((noreturn, noinline, cold)) static void saanru_overflow(int64_t a, char op, int64_t b, const char* fn, int line) {\n\
         \x20   char msg[96];\n\
         \x20   snprintf(msg, sizeof msg, \"integer overflow: %lld %c %lld\", (long long)a, op, (long long)b);\n\
         \x20   saanru_fail(\"overflow\", fn, msg, line);\n\
         }\n\
         static int64_t saanru_add_i(int64_t a, int64_t b, const char* fn, int line) { int64_t r; if (__builtin_add_overflow(a, b, &r)) saanru_overflow(a, '+', b, fn, line); return r; }\n\
         static int64_t saanru_sub_i(int64_t a, int64_t b, const char* fn, int line) { int64_t r; if (__builtin_sub_overflow(a, b, &r)) saanru_overflow(a, '-', b, fn, line); return r; }\n\
         static int64_t saanru_mul_i(int64_t a, int64_t b, const char* fn, int line) { int64_t r; if (__builtin_mul_overflow(a, b, &r)) saanru_overflow(a, '*', b, fn, line); return r; }\n",
    );
    s.push_str(
        "static int64_t saanru_abs_i(int64_t a, const char* fn, int line) { if (a == INT64_MIN) saanru_fail(\"overflow\", fn, \"integer overflow: abs(-9223372036854775808)\", line); return a < 0 ? -a : a; }\n\
         static int64_t saanru_div_i(int64_t a, int64_t b, const char* fn, int line) {\n\
         \x20   if (b == 0) saanru_fail(\"division by zero\", fn, \"integer division by zero\", line);\n\
         \x20   if (a == INT64_MIN && b == -1) saanru_overflow(a, '/', b, fn, line);\n\
         \x20   return a / b;\n\
         }\n\
         static int64_t saanru_rem_i(int64_t a, int64_t b, const char* fn, int line) {\n\
         \x20   if (b == 0) saanru_fail(\"division by zero\", fn, \"integer remainder by zero\", line);\n\
         \x20   if (a == INT64_MIN && b == -1) saanru_overflow(a, '%', b, fn, line);\n\
         \x20   return a % b;\n\
         }\n",
    );
    s
}

fn arith_fast() -> String {
    let mut s = String::new();
    s.push_str(
        "static int64_t saanru_add_i(int64_t a, int64_t b, const char* fn, int line) { (void)fn; (void)line; return (int64_t)((uint64_t)a + (uint64_t)b); }\n\
         static int64_t saanru_sub_i(int64_t a, int64_t b, const char* fn, int line) { (void)fn; (void)line; return (int64_t)((uint64_t)a - (uint64_t)b); }\n\
         static int64_t saanru_mul_i(int64_t a, int64_t b, const char* fn, int line) { (void)fn; (void)line; return (int64_t)((uint64_t)a * (uint64_t)b); }\n",
    );
    s.push_str(
        "static int64_t saanru_abs_i(int64_t a, const char* fn, int line) { (void)fn; (void)line; return a < 0 ? (int64_t)(0 - (uint64_t)a) : a; }\n\
         static int64_t saanru_div_i(int64_t a, int64_t b, const char* fn, int line) {\n\
         \x20   if (b == 0) saanru_fail(\"division by zero\", fn, \"integer division by zero\", line);\n\
         \x20   if (a == INT64_MIN && b == -1) return INT64_MIN;\n\
         \x20   return a / b;\n\
         }\n\
         static int64_t saanru_rem_i(int64_t a, int64_t b, const char* fn, int line) {\n\
         \x20   if (b == 0) saanru_fail(\"division by zero\", fn, \"integer remainder by zero\", line);\n\
         \x20   if (a == INT64_MIN && b == -1) return 0;\n\
         \x20   return a % b;\n\
         }\n",
    );
    s
}

fn collect_calls_expr(e: &Expr, out: &mut Vec<String>) {
    match &e.kind {
        ExprKind::Call(name, args) => {
            out.push(name.clone());
            for a in args {
                collect_calls_expr(a, out);
            }
        }
        ExprKind::Unary(_, inner)
        | ExprKind::Cast(inner, _)
        | ExprKind::Check(inner, _)
        | ExprKind::ArrayRepeat(inner, _) => {
            collect_calls_expr(inner, out)
        }
        ExprKind::Borrow(inner, _) => collect_calls_expr(inner, out),
        ExprKind::TupleLit(items) => {
            for t in items {
                collect_calls_expr(t, out);
            }
        }
        ExprKind::MethodCall(base, method, args) => {
            // Which type's method it is does not matter here.
            out.push(format!("::{}", method));
            collect_calls_expr(base, out);
            for a in args {
                collect_calls_expr(a, out);
            }
        }
        ExprKind::CallValue(callee, args) => {
            // Unknown code.
            out.push(String::new());
            collect_calls_expr(callee, out);
            for a in args {
                collect_calls_expr(a, out);
            }
        }
        ExprKind::Closure(cl) => collect_calls_block(&cl.body, out),
        ExprKind::Value(b) => collect_calls_block(b, out),
        ExprKind::Binary(_, l, r) => {
            collect_calls_expr(l, out);
            collect_calls_expr(r, out);
        }
        ExprKind::Index(a, b) => {
            collect_calls_expr(a, out);
            collect_calls_expr(b, out);
        }
        ExprKind::Field(a, _) => collect_calls_expr(a, out),
        ExprKind::StructLit(_, _, fs) => {
            for (_, v) in fs {
                collect_calls_expr(v, out);
            }
        }
        ExprKind::ArrayLit(es) => {
            for el in es {
                collect_calls_expr(el, out);
            }
        }
        _ => {}
    }
}

fn collect_calls_block(b: &Block, out: &mut Vec<String>) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Let { init, .. } => collect_calls_expr(init, out),
            StmtKind::Assign { target, value } => {
                collect_calls_expr(target, out);
                collect_calls_expr(value, out);
            }
            StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) => collect_calls_expr(e, out),
            StmtKind::Return(v) => {
                if let Some(e) = v {
                    collect_calls_expr(e, out);
                }
            }
            StmtKind::If { cond, then_block, else_block } => {
                collect_calls_expr(cond, out);
                collect_calls_block(then_block, out);
                if let Some(eb) = else_block {
                    collect_calls_block(eb, out);
                }
            }
            StmtKind::While { cond, body, .. } => {
                collect_calls_expr(cond, out);
                collect_calls_block(body, out);
            }
            StmtKind::Block(inner) => collect_calls_block(inner, out),
            StmtKind::Match { scrutinee, arms } => {
                collect_calls_expr(scrutinee, out);
                for arm in arms {
                    collect_calls_block(&arm.body, out);
                }
            }
            StmtKind::Break | StmtKind::Continue => {}
        }
    }
}

/// Functions that can print, directly or transitively. Everything else is
/// deterministic, since the language has no global mutable state.
fn compute_impure(program: &Program) -> HashSet<String> {
    // Building an enum value is written like a call.
    let all_fns: HashSet<String> = program
        .items
        .iter()
        .flat_map(|i| match i {
            Item::Fn(f) => vec![f.name.clone()],
            Item::Enum(e) => e.variants.iter().map(|(v, _)| format!("{}::{}", e.name, v)).collect(),
            _ => Vec::new(),
        })
        .collect();
    let mut impure: HashSet<String> = program
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Fn(f) if f.is_extern => Some(f.name.clone()),
            _ => None,
        })
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for item in &program.items {
            if let Item::Fn(f) = item {
                if impure.contains(&f.name) {
                    continue;
                }
                let mut calls = Vec::new();
                collect_calls_block(&f.body, &mut calls);
                for c in f.requires.iter().chain(f.ensures.iter()) {
                    collect_calls_expr(c, &mut calls);
                }
                let acts = |c: &String| {
                    if c.starts_with("::") {
                        return impure.iter().any(|f| f.ends_with(c.as_str()));
                    }
                    is_effectful_builtin(c) || impure.contains(c) || (!all_fns.contains(c) && !is_pure_builtin(c))
                };
                if calls.iter().any(acts)
                {
                    impure.insert(f.name.clone());
                    changed = true;
                }
            }
        }
    }
    impure
}

/// Builtins that touch the outside world. A function calling one is impure:
/// never memoized, and loops containing one are never parallelized.
/// Builtins without observable effects. Anything not listed here and not a
/// known Saanru function is treated as an effect, so a new builtin is safe by
/// default (it just blocks parallelization and memoization until listed).
pub fn is_pure_builtin(name: &str) -> bool {
    matches!(
        name,
        "len"
            | "sqrt"
            | "floor"
            | "sin"
            | "cos"
            | "pow"
            | "abs"
            | "min"
            | "max"
            | "str_len"
            | "str_find"
            | "str_contains"
            | "str_eq"
            | "str_from"
            | "str_new"
            | "str_push"
            | "str_concat"
            | "str_slice"
            | "str_raw_slice"
            | "str_byte"
            | "str_bytes"
            | "str_from_bytes"
            | "str_positions"
            | "str_valid_up_to"
            | "str_upper"
            | "str_lower"
            | "str_trim"
            | "hash"
            | "no_entry"
            | "str_parse_int"
            | "str_parse_float"
            | "int_to_str"
            | "float_to_str"
            | crate::ast::JOIN
            | crate::ast::ADD
            | crate::ast::SHOW
            | "float_shortest"
            | "format"
            | "buffer_filled"
            | "buffer_empty"
            | "buffer_grow"
            | "buffer_len"
            | "buffer_get"
            | "buffer_set"
            | "buffer_ptr"
            | "ptr_offset"
            | "ptr_read_i64"
            | "ptr_read_ptr"
            | "ptr_read_str"
            | "cstr_from"
            | "cstr_from_string"
            | "null_ptr"
            | "ptr_is_null"
            | "assert"
    )
}

fn is_effectful_builtin(name: &str) -> bool {
    matches!(
        name,
        "print" | "println" | "file_read" | "file_write" | "read_line" | "arg" | "arg_count" | "env" | "stdin_read_all"
            | "file_exists" | "file_size" | "is_file" | "is_dir" | "remove_file" | "create_dir" | "list_dir" | "file_append"
            | "exec" | "exec_status" | "spawn" | "join" | "thread_await" | "task_start" | "task_attempt" | "task_finally"
            | "port_new" | "port_send" | "port_take"
    )
}

fn block_calls_self(b: &Block, name: &str) -> bool {
    let mut calls = Vec::new();
    collect_calls_block(b, &mut calls);
    calls.iter().any(|c| c == name)
}

/// Turns a Saanru name into a C identifier. Every character outside
/// `[A-Za-z0-9]` becomes `_<hex>_`, which is injective: distinct Saanru names
/// (including generic specializations like `id<i64>`) never collide.
/// The generated C function for a Saanru function.
/// The C type of a `Buffer` element that is stored narrower than its value.
fn packed(t: &Type) -> Option<&'static str> {
    Some(match t {
        Type::I8 => "int8_t",
        Type::I16 => "int16_t",
        Type::I32 => "int32_t",
        Type::U8 => "uint8_t",
        Type::U16 => "uint16_t",
        Type::U32 => "uint32_t",
        _ => return None,
    })
}

pub fn c_name(name: &str) -> String {
    format!("saanru_f_{}", mangle(name))
}

/// What the generated C calls the C function that a program declares as `name`. It is
/// no other's: a header may have the function with other types, and so may a module.
pub fn extern_name(name: &str) -> String {
    format!("saanru_c_{}", mangle(name))
}

/// The same for the C function that an `extern type` is cloned or dropped with.
pub fn keeper_name(symbol: &str) -> String {
    extern_name(&format!("keeper::{symbol}"))
}

pub fn mangle(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else {
            let _ = write!(out, "_{:x}_", c as u32);
        }
    }
    out
}

/// A statement that prints this text.
/// C that prints `s`, or puts it at the end of the text `to`.
fn print_text(s: &str, into: bool) -> String {
    format!("        {}{}, {});\n", if into { "saanru_out_to(to, " } else { "saanru_out(" }, c_string(s), s.len())
}

pub fn c_string(s: &str) -> String {
    let mut out = String::from("\"");
    for b in s.bytes() {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\t' => out.push_str("\\t"),
            b'\r' => out.push_str("\\r"),
            // `??=` and others are another way to write `#` and the like in C.
            b'?' if out.ends_with('?') => out.push_str("\\?"),
            0x20..=0x7e => out.push(b as char),
            other => {
                let _ = write!(out, "\\{:03o}", other);
            }
        }
    }
    out.push('"');
    out
}

/// An `int64_t` constant; INT64_MIN has no literal of its own in C.
fn c_int(n: i128) -> String {
    if n == i64::MIN.into() {
        "INT64_MIN".to_string()
    } else if n > i64::MAX.into() {
        format!("UINT64_C({})", n)
    } else {
        format!("INT64_C({})", n)
    }
}

/// C types for values crossing the C ABI. Saanru stores every integer in
/// 64 bits internally; extern declarations must name the real widths.
fn abi_ctype(t: &Type) -> String {
    match t {
        Type::I8 => "int8_t".to_string(),
        Type::I16 => "int16_t".to_string(),
        Type::I32 => "int32_t".to_string(),
        Type::I64 | Type::IntLit => "int64_t".to_string(),
        Type::U8 => "uint8_t".to_string(),
        Type::U16 => "uint16_t".to_string(),
        Type::U32 => "uint32_t".to_string(),
        Type::U64 => "uint64_t".to_string(),
        Type::F32 => "float".to_string(),
        Type::F64 => "double".to_string(),
        Type::Bool => "bool".to_string(),
        Type::CStr => "const char*".to_string(),
        Type::Ptr => "void*".to_string(),
        Type::Ref(inner, m) if matches!(**inner, Type::Ptr) => {
            if *m {
                "void**".to_string()
            } else {
                "void* const*".to_string()
            }
        }
        Type::Unit => "void".to_string(),
        Type::Named(n) => format!("saanru_s_{}", mangle(n)),
        Type::Ref(inner, m) => {
            let ic = abi_ctype(inner);
            if *m {
                format!("{}*", ic)
            } else {
                format!("const {}*", ic)
            }
        }
        other => format!("saanru_abi_{}", mangle(&other.to_string())),
    }
}

const BLOCKS: &str = include_str!("../runtime/blocks.c");
const FLOATS: &str = include_str!("../runtime/floats.c");
const DIRECTORY: &str = include_str!("../runtime/directory.c");
const DISK: &str = include_str!("../runtime/disk.c");
/// Its functions are `saanru_follow_*`; on macOS it needs CoreServices, which `packages::native` links.
pub const FOLLOW: &str = include_str!("../runtime/follow.c");
const FILES: &str = include_str!("../runtime/files.c");
const INPUT: &str = include_str!("../runtime/input.c");
const POSITIONS: &str = include_str!("../runtime/positions.c");
const TASKS: &str = include_str!("../runtime/task.c");
const LOOPS: &str = include_str!("../runtime/cpu/loop.c");
const LOOP_FAIL: &str = "/* The error of a part, which nothing before it had. */\n__attribute__((noreturn)) static void saanru_loop_fail(saanru_loop_error* e) { if (!e->message) saanru_no_memory(); saanru_fail_with(e->kind, e->fn, e->message, e->line); }\n";
const NET: &str = include_str!("../runtime/net.c");
const TLS: &str = include_str!("../runtime/tls.c");
pub const TLS_PHONE: &str = include_str!("../runtime/tls_phone.c");
/// What `NET` does not have for a page. Its other half is `runtime/web_net.js`.
const PAGE_NET: &str = include_str!("../runtime/web_net.c");
/// Of a page, for `std::settings`. Its other half is `runtime/web_store.js`.
const PAGE_STORE: &str = include_str!("../runtime/web_store.c");
const UI: &str = include_str!("../runtime/ui.c");
/// The same for a page, whose other half is `runtime/web_ui.js`.
const PAGE: &str = include_str!("../runtime/web_ui.c");
/// Its other half is `runtime/window.m`, which `packages::native` compiles.
pub const WINDOW: &str = include_str!("../runtime/window.c");

/// `c` without the parts of the runtime of which `audit` knows what they do.
pub fn without_runtimes(c: &str) -> String {
    [TASKS, LOOPS, LOOP_FAIL, port::HEADER, port::RUNTIME, INPUT, DIRECTORY, DISK, FOLLOW, NET, PAGE_NET, PAGE_STORE, TLS, TLS_PHONE, UI, WINDOW, PAGE, foreign::PYTHON, foreign::JS, foreign::LAUNCHER, foreign::RUST].iter().fold(c.to_string(), |c, part| c.replacen(part, "", 1))
}

/// Whether a C function comes with the runtime, in the file that calls it. Such a function
/// can also take a `str` or a `&mut String`, and return a `String`.
pub fn in_runtime(symbol: &str) -> bool {
    ["saanru_input_", "saanru_disk_", "saanru_follow_", "saanru_store_", "saanru_app_", "saanru_ui_", "saanru_win_", "saanru_page_"].iter().any(|p| symbol.starts_with(p)) || symbol == "saanru_dir_entries" || on_tasks(symbol)
}

/// Whether it needs `task.c`, too.
fn on_tasks(symbol: &str) -> bool {
    ["saanru_task_", "saanru_port_", "saanru_net_", "saanru_tls_", "saanru_win_", "saanru_page_"].iter().any(|p| symbol.starts_with(p))
}

/// How C sees a type: an `extern type` is a pointer there.
pub fn pointers(t: &Type, checked: &Checked) -> Type {
    match t {
        Type::Named(n) if checked.opaque.contains_key(n) => Type::Ptr,
        t if crate::check::port::for_c(t) => Type::Ptr,
        Type::Ref(x, mutable) if pointers(x, checked) != **x => if *mutable { Type::Ref(Box::new(Type::Ptr), true) } else { Type::Ptr },
        t => t.clone(),
    }
}

/// A C parameter declaration, handling function-pointer declarators.
fn abi_param(t: &Type, name: &str) -> String {
    match t {
        Type::Fn(params, ret) => {
            let ps: Vec<String> = params.iter().map(|p| abi_ctype(p)).collect();
            format!("{} (*{})({})", abi_ctype(ret), name, ps.join(", "))
        }
        _ => format!("{} {}", abi_ctype(t), name),
    }
}

/// A literal pattern as a C constant expression, when it is one.
fn const_label(e: &Expr) -> Option<String> {
    match &e.kind {
        ExprKind::Int(n) => Some(c_int((*n).into())),
        ExprKind::Big(n) => Some(c_int((*n).into())),
        ExprKind::Bool(b) => Some(if *b { "1".to_string() } else { "0".to_string() }),
        ExprKind::Unary(UnOp::Neg, inner) => match &inner.kind {
            ExprKind::Int(n) => Some(format!("-INT64_C({})", n)),
            _ => None,
        },
        _ => None,
    }
}

impl<'a> CGen<'a> {
    fn fn_c(&self, name: &str) -> String {
        c_name(name)
    }

    fn local_ty(&self, name: &str) -> Option<Type> {
        for scope in self.locals.iter().rev() {
            if let Some((_, t)) = scope.iter().rev().find(|(n, _)| n == name) {
                return Some(t.clone());
            }
        }
        None
    }

    fn type_of(&self, e: &Expr) -> Type {
        match &e.kind {
            ExprKind::GenericCall(..) | ExprKind::GenericMethod(..) | ExprKind::Try(_) | ExprKind::Ui(_) => Type::Never,
            ExprKind::Big(_) => Type::U64,
            ExprKind::Int(_) => Type::IntLit,
            ExprKind::Float(_) => Type::F64,
            ExprKind::Str(_) => Type::Str,
            ExprKind::Bool(_) => Type::Bool,
            ExprKind::Var(n) => {
                if let Some((en, _)) = self.variants.get(n).map(|(e, v, p)| (e.clone(), (v.clone(), p.clone()))) {
                    Type::Named(en)
                } else if n == "result" && self.result_binding.is_some() {
                    self.cur_ret.clone()
                } else {
                    // A local hides a constant of the same name.
                    match self.local_ty(n) {
                        Some(Type::Ref(inner, _)) => *inner,
                        Some(t) => t,
                        None => self.consts.get(n).map_or(Type::Never, |(ty, _)| ty.clone()),
                    }
                }
            }
            ExprKind::Borrow(x, m) => Type::Ref(Box::new(self.type_of(x)), *m),
            ExprKind::TupleLit(items) if items.is_empty() => Type::Unit,
            ExprKind::TupleLit(items) => {
                // The checker has marked the literals that are another number.
                let part = |e| match self.type_of(e) {
                    Type::IntLit => Type::I64,
                    t => t,
                };
                Type::Tuple(items.iter().map(part).collect())
            }
            ExprKind::Closure(cl) => {
                Type::Fn(cl.params.iter().map(|(_, t)| t.clone()).collect(), Box::new(cl.ret.clone()))
            }
            ExprKind::CallValue(callee, _) => match function_of(self.type_of(callee)) {
                Type::Fn(_, ret) => *ret,
                _ => Type::Never,
            },
            ExprKind::MethodCall(base, method, _) => {
                let bt = self.type_of(base);
                if let Type::Dyn(trait_name) = &bt {
                    return self
                        .checked
                        .traits
                        .get(trait_name)
                        .and_then(|sigs| sigs.iter().find(|s| s.name == *method))
                        .map(|s| s.ret.clone())
                        .unwrap_or(Type::Never);
                }
                let type_name = match bt {
                    Type::Named(n) => n,
                    Type::String | Type::Str => "String".to_string(),
                    _ => return Type::Never,
                };
                self.checked
                    .fns
                    .get(&format!("{}::{}", type_name, method))
                    .map(|sig| sig.ret.clone())
                    .unwrap_or(Type::Never)
            }
            ExprKind::Unary(_, inner) => {
                let t = self.type_of(inner);
                if t == Type::IntLit {
                    Type::I64
                } else {
                    t
                }
            }
            ExprKind::Binary(op, l, r) => match op {
                BinOp::And | BinOp::Or | BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    Type::Bool
                }
                _ => arith_result(&self.type_of(l), &self.type_of(r)),
            },
            ExprKind::Call(name, _) if Lang::of(name).is_some() => match Lang::of(name) {
                Some((Lang::Rust, _)) => self.cur_ret.clone(),
                Some((_, "truth")) => Type::Bool,
                Some((_, "text")) => Type::String,
                Some((_, "len" | "more")) => Type::I64,
                Some((_, "set" | "set_item")) | None => Type::Unit,
                Some((lang, _)) => Type::Foreign(lang),
            },
            ExprKind::Call(name, args) => match name.as_str() {
                "print" | "println" => Type::Unit,
                "len" => Type::I64,
                "sqrt" | "floor" | "sin" | "cos" | "pow" | "str_parse_float" => Type::F64,
                "str_bytes" => crate::check::bytes_type(),
                "str_positions" => crate::check::positions_type(),
                "str_new" | "str_from" | "str_from_bytes" | "str_push" | "str_concat" | "str_slice" | "str_raw_slice" | "str_upper" | "str_lower"
                | "str_trim" | "int_to_str" | "float_to_str" | "float_shortest" | crate::ast::JOIN | crate::ast::ADD | crate::ast::SHOW => Type::String,
                "cstr_from" | "cstr_from_string" => Type::CStr,
                "null_ptr" | "ptr_offset" | "ptr_read_ptr" | "buffer_ptr" => Type::Ptr,
                "ptr_read_i64" => Type::I64,
                "ptr_read_str" => Type::Str,
                "ptr_is_null" => Type::Bool,
                "spawn" => Type::Thread,
                "join" | "thread_await" => Type::Unit,
                "task_start" => Type::Ptr,
                "task_attempt" => Type::String,
                "port_new" => Type::Ptr,
                "port_send" => Type::Bool,
                "port_take" => self.type_of(&args[1]),
                "str_len" => Type::I64,
                "str_byte" => Type::U8,
                "str_find" | "str_valid_up_to" | "str_parse_int" | "hash" => Type::I64,
                "str_contains" | "str_eq" | "file_write" | "file_exists" => Type::Bool,
                "arg_count" | "arg" => if name == "arg" { Type::Str } else { Type::I64 },
                "file_read" | "read_line" | "format" | "env" | "stdin_read_all" | "list_dir" => Type::String,
                "process_id" | "clock_ms" | "monotonic_ms" | "rand_i64" => Type::I64,
                "sleep_ms" => Type::Unit,
                "remove_file" | "create_dir" | "file_append" | "is_file" | "is_dir" => Type::Bool,
                "file_size" => Type::I64,
                "assert" => Type::Unit,
                "exec" => Type::String,
                "exec_status" => Type::I64,
                "buffer_filled" => {
                    let t = if let Some(a) = args.get(1) { self.type_of(a) } else { Type::Never };
                    Type::App("Buffer".to_string(), vec![if t == Type::IntLit { Type::I64 } else { t }])
                }
                "buffer_empty" => Type::App("Buffer".to_string(), vec![Type::Never]),
                "buffer_grow" => match args.as_slice() {
                    // `buffer_empty()` does not say of what.
                    [b, _, x] if self.type_of(b) == Type::App("Buffer".to_string(), vec![Type::Never]) => {
                        let t = self.type_of(x);
                        Type::App("Buffer".to_string(), vec![if t == Type::IntLit { Type::I64 } else { t }])
                    }
                    [b, ..] => self.type_of(b),
                    _ => Type::Never,
                },
                "buffer_len" => Type::I64,
                "buffer_get" => args.first().map(|a| self.buffer_elem_of(&self.type_of(a))).unwrap_or(None).unwrap_or(Type::Never),
                "buffer_set" => Type::Unit,
                "abs" | "min" | "max" => {
                    let mut t = Type::Never;
                    for a in args {
                        let at = self.type_of(a);
                        t = crate::check::join(&t, &at);
                    }
                    if t == Type::IntLit {
                        Type::I64
                    } else {
                        t
                    }
                }
                _ => {
                    if let Some(Type::Fn(_, ret)) = self.local_ty(name) {
                        return *ret;
                    }
                    match self.variants.get(name) {
                        Some((en, _, _)) => Type::Named(en.clone()),
                        None => self.checked.fns.get(name).map(|s| s.ret.clone()).unwrap_or(Type::Never),
                    }
                }
            },
            ExprKind::Index(base, _) => self.indexable_elem_of(&self.type_of(base)).unwrap_or(Type::Never),
            ExprKind::Field(base, field) => match self.type_of(base) {
                Type::Named(n) => self
                    .checked
                    .structs
                    .get(&n)
                    .and_then(|fs| fs.iter().find(|(f, _)| f == field))
                    .map(|(_, t)| match t {
                        Type::Ref(inner, _) => (**inner).clone(),
                        other => other.clone(),
                    })
                    .unwrap_or(Type::Never),
                Type::Tuple(items) => field
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| items.get(i).cloned())
                    .unwrap_or(Type::Never),
                _ => Type::Never,
            },
            ExprKind::StructLit(name, _, _) => Type::Named(name.clone()),
            ExprKind::ArrayLit(els) => {
                let n = els.len();
                let el = els.first().map(|e| self.type_of(e)).unwrap_or(Type::Never);
                Type::Array(Box::new(if el == Type::IntLit { Type::I64 } else { el }), n)
            }
            ExprKind::ArrayRepeat(el, n) => {
                let t = self.type_of(el);
                Type::Array(Box::new(if t == Type::IntLit { Type::I64 } else { t }), *n)
            }
            ExprKind::Cast(_, ty) | ExprKind::Check(_, ty) => ty.clone(),
            ExprKind::Value(_) => self.checked.values.get(&(e as *const Expr as usize)).cloned().unwrap_or(Type::Never),
        }
    }

    fn zero_value(&mut self, t: &Type) -> String {
        let ct = self.reg.ctype(t);
        format!("({}){{0}}", ct)
    }

    fn coerce(&mut self, code: String, from: &Type, to: &Type) -> String {
        if from == to {
            return code;
        }
        if matches!(to, Type::Str) && matches!(from, Type::String) {
            return format!("saanru_string_lent({})", code);
        }
        if let Type::Dyn(trait_name) = to {
            let same = matches!(from, Type::Dyn(t) if t == trait_name);
            if !same {
                let impls = self.dyn_impls.get(trait_name).cloned().unwrap_or_default();
                let from_name = from.to_string();
                if let Some(idx) = impls.iter().position(|t| *t == from_name) {
                    let dyn_c = self.reg.ctype(to);
                    return format!("({}){{ .tag = {}, .u.f{} = {} }}", dyn_c, idx, idx, code);
                }
            }
        }
        if to.is_float() && *from == Type::U64 {
            return format!("(({})(uint64_t)({}))", if *to == Type::F32 { "float" } else { "double" }, code);
        }
        if to.is_float() && from.is_integer() {
            return format!("(({})({}))", if *to == Type::F32 { "float" } else { "double" }, code);
        }
        code
    }

    /// Call this before the C declaration of a variable.
    fn hide(&mut self, name: &str, out: &mut String) {
        if self.in_task || self.in_parallel_body {
            return;
        }
        let found = self.locals.iter().enumerate().rev().find_map(|(i, s)| Some((i, s.iter().rev().find(|(n, _)| n == name)?.1.clone())));
        let Some((at, ty)) = found.filter(|(_, t)| self.owns(t)) else { return };
        self.tmp_counter += 1;
        let old = format!("__hidden_{}", self.tmp_counter);
        let _ = writeln!(out, "        {}* {} = &v_{}; (void){};", self.reg.ctype(&ty), old, name, old);
        self.hidden.push((at, self.locals.len(), name.to_string(), old));
    }

    fn declare_local(&mut self, name: &str, ty: Type) {
        if let Some(scope) = self.locals.last_mut() {
            scope.push((name.to_string(), ty));
        }
    }

    fn function(&mut self, f: &'a FnDecl) -> Result<(), String> {
        if f.is_extern {
            let (symbol, name) = (f.c_symbol.as_ref().unwrap_or(&f.name), &self.externs[&f.name]);
            if in_runtime(symbol) {
                let _ = writeln!(self.protos, "#define {} {}", name, symbol);
                return Ok(());
            }
            let ret = abi_ctype(&pointers(&f.ret, self.checked));
            let params: Vec<String> =
                f.params.iter().map(|(n, t)| abi_param(&pointers(t, self.checked), &format!("v_{}", n))).collect();
            let params = params.join(", ");
            if self.opts.wasm_imports.contains(symbol) {
                let scalar = |t: &Type| t.is_integer() || matches!(t, Type::Bool | Type::F32 | Type::F64);
                if !(f.ret == Type::Unit || scalar(&f.ret)) || !f.params.iter().all(|(_, t)| scalar(t)) {
                    return Err(format!("Wasm host import `{symbol}` takes and returns only scalar numbers, bool or a unit result"));
                }
                let _ = writeln!(self.protos, "extern {ret} {name}({params}) __attribute__((import_module(\"saanru_host\"), import_name(\"{symbol}\")));");
                return Ok(());
            }
            let decl = crate::libc::wrapper(f, symbol, name, &ret, &params, self.opts.wasm)
                .unwrap_or_else(|| format!("extern {} {}({}) SAANRU_SYMBOL(\"{}\");", ret, name, params, symbol));
            let _ = writeln!(self.protos, "{}", decl);
            return Ok(());
        }
        self.kept = f.ensures.iter().flat_map(crate::range::clause_names).collect();
        self.current = None;
        self.in_main = f.name == "main" && self.opts.library.is_none() && self.opts.tests.is_none();
        if self.opts.parallel && self.opts.library.is_none() && !self.opts.memoize {
            if let Some(split) = crate::split::Split::detect(f) {
                let name = self.fn_c(&f.name);
                let _ = writeln!(self.protos, "static int64_t {name}(int64_t);");
                self.bodies.push_str(&split.native(&name, &f.params[0].0));
                return Ok(());
            }
        }
        self.cur_fn = f.name.clone();
        self.cur_ret = f.ret.clone();
        self.current_decl = Some(f);
        // Counted anew in each function, so that the C of one does not change with what stands in others: see `parts.rs`.
        // Closures of its parallel version come after those of the function itself.
        self.tmp_counter = 0;
        self.match_counter = 0;
        if !self.forking { self.closure_counter = 0; }
        self.result_binding = None;
        self.locals = vec![Vec::new()];
        self.hidden.clear();
        self.finalizers = vec![Vec::new()];
        for (pname, pty) in &f.params {
            self.declare_local(pname, pty.clone());
        }

        let ret_c = self.reg.ctype(&f.ret);
        let (mut params, entry) = self.parameters(&f.params)?;
        let params_str = params.join(", ");
        let memo = self.memoizable(f);
        let mut impl_name = if memo { format!("{}_impl", self.fn_c(&f.name)) } else { self.fn_c(&f.name) };
        let mut params_str = params_str;
        if self.forking {
            impl_name.push_str("_par");
            params.insert(0, "saanru_cpu_scope* saanru_s, int saanru_d".to_string());
            params_str = params.join(", ");
            self.protos.push_str(&format!("static {} {}({});\n", ret_c, impl_name, params_str));
        } else {
            self.protos.push_str(&format!("static {} {}({});\n", ret_c, self.fn_c(&f.name), params_str));
        }
        if memo {
            self.protos.push_str(&format!("static {} {}({});\n", ret_c, impl_name, params_str));
        }

        let mut body = String::new();
        if memo {
            body.push_str(&self.memo_wrapper(f, &ret_c, &params_str));
        }
        let head = body.len();
        body.push_str(&format!("static {} {}({}) {{\n{}", ret_c, impl_name, params_str, entry));
        if self.forking {
            body.push_str(&self.fork_guard(f));
        }

        if self.opts.check_contracts && !f.requires.is_empty() {
            for c in &f.requires {
                let cond = self.self_contained(c, &Type::Bool)?;
                let text = c_string(&format!("precondition violated in `{}`: requires {{ {} }}", f.name, crate::check::expr_source(c)));
                let _ = writeln!(
                    body,
                    "    if (!({})) saanru_fail(\"contract\", \"{}\", {}, {});",
                    cond,
                    f.name,
                    text,
                    c.span.code()
                );
            }
        }

        self.return_tails.clear();
        self.block_into(&f.body, &mut body)?;

        // Fall-through epilogue.
        if f.ret == Type::Unit {
            body.push_str("    {\n");
            body.push_str("        saanru_unit __kresult = 0;\n");
            self.ensures_into(f, &mut body)?;
            let params_scope = self.locals.first().cloned().unwrap_or_default();
            self.emit_drops(&mut body, "        ", &params_scope)?;
            body.push_str("        return __kresult;\n");
            body.push_str("    }\n");
        } else {
            let zero = self.zero_value(&f.ret);
            let _ = writeln!(body, "    return {}; /* unreachable: checker requires a return on every path */", zero);
        }
        body.push_str("}\n\n");
        if ["saanru_buf_grown_", "saanru_file_"].iter().any(|c| body[head..].contains(c)) {
            // Runs seldom, and callers such as `push` are small enough to be inlined without it.
            body.insert_str(head, "__attribute__((noinline)) ");
        } else if !self.forking {
            // GCC inlines small functions only where it is asked to. C compilers need little more
            // time and room for that.
            body.insert_str(head + "static ".len(), "inline ");
        }
        self.bodies.push_str(&body);
        self.locals.clear();
        self.current_decl = None;
        Ok(())
    }

    /// Pure, self-recursive, integer-parametered: safe and profitable to cache.
    fn memoizable(&self, f: &FnDecl) -> bool {
        self.opts.memoize
            && !self.impure.contains(&f.name)
            && f.requires.is_empty()
            && f.ensures.is_empty()
            && !f.params.is_empty()
            && f.params.len() <= 4
            && f.params.iter().all(|(_, t)| t.is_integer() || *t == Type::Bool)
            && (f.ret.is_integer() || f.ret == Type::Bool)
            && block_calls_self(&f.body, &f.name)
    }

    /// Direct-mapped cache in front of the real body. Exact key comparison on
    /// every parameter keeps collisions from ever returning a wrong value.
    fn memo_wrapper(&mut self, f: &FnDecl, ret_c: &str, params_str: &str) -> String {
        let id = &mangle(&f.name);
        let n = f.params.len();
        let mut s = String::new();
        s.push_str(&format!("typedef struct {{\n    uint64_t h;\n"));
        for i in 0..n {
            s.push_str(&format!("    int64_t p{};\n", i));
        }
        s.push_str(&format!("    {} r;\n    bool used;\n}} saanru_memo_{}_t;\n", ret_c, id));
        s.push_str(&format!("static SAANRU_PER_THREAD saanru_memo_{0}_t saanru_memo_{0}[4096];\n", id));
        s.push_str(&format!("static {} {}({}) {{\n", ret_c, self.fn_c(id), params_str));
        s.push_str("    uint64_t h = 1469598103934665603ULL;\n");
        for (pname, _) in &f.params {
            s.push_str(&format!("    h = (h ^ (uint64_t)v_{}) * 1099511628211ULL;\n", pname));
        }
        s.push_str("    h ^= h >> 32;\n");
        s.push_str(&format!("    saanru_memo_{0}_t* e = &saanru_memo_{0}[h & 4095u];\n", id));
        let conds: Vec<String> = (0..n).map(|i| format!("e->p{} == (int64_t)v_{}", i, f.params[i].0)).collect();
        s.push_str(&format!(
            "    if (e->used && e->h == h && {}) return e->r;\n",
            conds.join(" && ")
        ));
        let args: Vec<String> = f.params.iter().map(|(p, _)| format!("v_{}", p)).collect();
        s.push_str(&format!("    {} r = {}_impl({});\n", ret_c, self.fn_c(id), args.join(", ")));
        s.push_str("    if (!e->used) {\n        e->used = true;\n        e->h = h;\n");
        for i in 0..n {
            s.push_str(&format!("        e->p{} = (int64_t)v_{};\n", i, f.params[i].0));
        }
        s.push_str("        e->r = r;\n    }\n    return r;\n}\n");
        s
    }

    /// A number or `bool`, computed with temporaries that live and die inside
    /// its own code, for places that have no statement to put them in.
    fn self_contained(&mut self, e: &'a Expr, ty: &Type) -> Result<String, String> {
        self.hoist_stack.push(HoistFrame::default());
        let saved = std::mem::replace(&mut self.hoist_enabled, true);
        let value = self.expr(e, Some(ty));
        self.hoist_enabled = saved;
        let frame = self.hoist_stack.pop().unwrap();
        let value = value?;
        if frame.decls.is_empty() {
            return Ok(value);
        }
        let mut code = String::from("({ ");
        for t in &frame.decls {
            let _ = write!(code, "{} ", t.declared());
        }
        let _ = write!(code, "{} __r = {}; ", self.reg.ctype(ty), value);
        for end in frame.drops.iter().rev() {
            let _ = write!(code, "{} ", end);
        }
        code.push_str("__r; })");
        Ok(code)
    }

    fn ensures_into(&mut self, f: &'a FnDecl, out: &mut String) -> Result<(), String> {
        if !self.opts.check_contracts || f.ensures.is_empty() {
            return Ok(());
        }
        let current = self.current.take();
        let done = self.ensures_after(f, out);
        self.current = current;
        done
    }

    fn ensures_after(&mut self, f: &'a FnDecl, out: &mut String) -> Result<(), String> {
        self.result_binding = Some("__kresult".to_string());
        for c in &f.ensures {
            let cond = self.self_contained(c, &Type::Bool);
            let cond = match cond {
                Ok(c) => c,
                Err(e) => {
                    self.result_binding = None;
                    return Err(e);
                }
            };
            let text = c_string(&format!("postcondition violated in `{}`: ensures {{ {} }}", f.name, crate::check::expr_source(c)));
            let _ = writeln!(
                out,
                "        if (!({})) saanru_fail(\"contract\", \"{}\", {}, {});",
                cond,
                f.name,
                text,
                c.span.code()
            );
        }
        self.result_binding = None;
        Ok(())
    }

    fn block_into(&mut self, b: &'a Block, out: &mut String) -> Result<(), String> {
        out.push_str("    {\n");
        let start = out.len();
        self.push_scope();
        let outer = self.following;
        self.stmts_into(&b.stmts, out)?;
        self.following = outer;
        if !crate::check::always_returns(b) {
            self.ending = self.in_main && self.locals.len() == 2;
            self.emit_scope_end(out, "        ")?;
            self.ending = false;
        }
        if self.current_decl.is_some_and(|f| std::ptr::eq(b, &f.body)) && !self.return_tails.is_empty() {
            self.finish_returns(out, start);
        }
        self.pop_scope();
        out.push_str("    }\n");
        Ok(())
    }

    fn stmt_into(&mut self, s: &'a Stmt, out: &mut String) -> Result<(), String> {
        // Temporaries created while lowering one statement are declared before
        // it and dropped after it - or, on an early return, before the return.
        self.hoist_stack.push(HoistFrame::default());
        let mut body = String::new();
        let takes = self.takes_of(s);
        let takes = std::mem::replace(&mut self.takes, takes);
        let outer = self.current.replace(s);
        let alone = std::mem::replace(&mut self.alone, self.lone.contains(&(s as *const Stmt as usize)));
        let result = self.stmt_into_inner(s, &mut body);
        self.alone = alone;
        self.current = outer;
        self.takes = takes;
        let frame = self.hoist_stack.pop().unwrap();
        result?;
        for t in &frame.decls {
            let _ = writeln!(out, "            {}", t.declared());
        }
        out.push_str(&body);
        for drop in frame.drops.iter().rev() {
            let _ = writeln!(out, "            {}", drop);
        }
        Ok(())
    }

    fn stmt_into_inner(&mut self, s: &'a Stmt, out: &mut String) -> Result<(), String> {
        match &s.kind {
            StmtKind::Let { name, ty, init, .. } => {
                let it = self.type_of(init);
                let final_ty = match ty {
                    Some(t) => t.clone(),
                    None => {
                        if it == Type::IntLit {
                            Type::I64
                        } else {
                            it.clone()
                        }
                    }
                };
                // `let r: &dyn Trait = &concrete;`: the dyn value lives in a
                // hidden variable of this scope, which the binding points at and
                // which is dropped when the scope ends.
                let mut special = false;
                if let Type::Ref(inner, want_mut) = &final_ty {
                    if let Type::Dyn(trait_name) = &**inner {
                        if let ExprKind::Borrow(place, _) = &init.kind {
                            let place_ty = self.type_of(place);
                            if !matches!(&place_ty, Type::Dyn(t) if t == trait_name) {
                                let impls = self.dyn_impls.get(trait_name).cloned().unwrap_or_default();
                                let idx = impls
                                    .iter()
                                    .position(|t| *t == place_ty.to_string())
                                    .ok_or_else(|| format!("type `{}` does not implement `{}`", place_ty, trait_name))?;
                                let dyn_ct = self.reg.ctype(inner);
                                if *want_mut {
                                    self.fix_indexes(place)?;
                                }
                                let mut val = self.expr(place, Some(&place_ty))?;
                                if let Some(cl) = self.clone_fn(&place_ty)? {
                                    val = format!("{}({})", cl, val);
                                }
                                self.tmp_counter += 1;
                                let hidden = format!("__dyn_{}", self.tmp_counter);
                                let owner = self.owner(inner)?;
                                let _ = writeln!(
                                    out,
                                    "        {} v_{}{} = ({}){{ .tag = {}, .u.f{} = {} }};",
                                    dyn_ct, hidden, owner, dyn_ct, idx, idx, val
                                );
                                let ref_ct = self.reg.ctype(&final_ty);
                                let _ = writeln!(out, "        {} v_{} = &v_{};", ref_ct, name, hidden);
                                if *want_mut {
                                    // Copy the (possibly mutated) union member back into the
                                    // place when the scope ends, before the temporary is dropped.
                                    // The indexes are looked at then: see `store_back`.
                                    let place_code = self.place_code(place)?;
                                    self.unfix_indexes(place);
                                    let zero = self.zero_value(&place_ty);
                                    let mut fin = String::new();
                                    if let Some(d) = self.drop_fn(&place_ty)? {
                                        fin.push_str(&format!("{}(&{}); ", d, place_code));
                                    }
                                    fin.push_str(&format!(
                                        "{} = v_{}.u.f{}; v_{}.u.f{} = {};",
                                        place_code, hidden, idx, hidden, idx, zero
                                    ));
                                    if let Some(scope) = self.finalizers.last_mut() {
                                        scope.push(fin);
                                    }
                                }
                                self.declare_local(&hidden, (**inner).clone());
                                self.declare_local(name, final_ty.clone());
                                special = true;
                            }
                        }
                    }
                }
                if !special {
                    let code = self.owned_expr(init, &final_ty)?;
                    let ct = self.reg.ctype(&final_ty);
                    let code = if code.contains(&format!("v_{}", name)) {
                        // `let x = x + 1;` in an inner scope reads the outer
                        // `x`; in C the new one is already visible there.
                        self.tmp_counter += 1;
                        let old = format!("__outer_{}", self.tmp_counter);
                        let _ = writeln!(out, "        {} {} = {};", ct, old, code);
                        old
                    } else {
                        code
                    };
                    self.hide(name, out);
                    let owner = if self.unwinds && !loop_end(name, &final_ty).is_empty() { " SAANRU_OWNER(saanru_js_loop_undo)".to_string() } else { self.owner(&final_ty)? };
                    let _ = writeln!(out, "        {} v_{}{} = {};", ct, name, owner, code);
                    self.declare_local(name, final_ty);
                }
            }
            StmtKind::Assign { target, value } => {
                self.order(&[value, target], None);
                let tt = self.type_of(target);
                if let Some(part) = self.appended(target, value) {
                    self.order_parts(value);
                    // The text that grows is no element itself, so an element stays as it is.
                    let whole = self.in_vec(part);
                    let mut part = self.read_operand(part, &Type::Str, self.acts(part))?;
                    if whole {
                        part = self.hoist_named(&Type::Str, part)?;
                    }
                    let place = self.lvalue(target)?;
                    let _ = writeln!(out, "        saanru_string_grow(&({}), {});", place, part);
                } else if self.owns(&tt) {
                    // Take the new value first (it may read the old one), then
                    // drop the old value and store the new.
                    self.tmp_counter += 1;
                    let n = self.tmp_counter;
                    let ct = self.reg.ctype(&tt);
                    let outer = std::mem::take(&mut self.given);
                    let rhs = self.owned_expr(value, &tt)?;
                    let given = std::mem::replace(&mut self.given, outer);
                    let place = self.lvalue(target)?;
                    let drop = self.drop_fn(&tt)?.unwrap();
                    let own = self.handed(&tt, &format!("__own_{}", n));
                    let _ = writeln!(out, "        {{");
                    let _ = writeln!(out, "            {} __own_{}{} = {};", ct, n, self.owner(&tt)?, rhs);
                    let _ = writeln!(out, "            {}* __ownp_{} = &({});", ct, n, place);
                    // Nothing is left of what the call was given: `s = f(s)`.
                    let gone = matches!(&value.kind, ExprKind::Call(_, args) if args.iter().any(|a| given.contains(&(a as *const Expr as usize)) && crate::check::expr_source(a) == crate::check::expr_source(target)));
                    if !gone {
                        let _ = writeln!(out, "            {}(__ownp_{});", drop, n);
                    }
                    let _ = writeln!(out, "            *__ownp_{} = {};", n, own);
                    let _ = writeln!(out, "        }}");
                } else {
                    let vt = self.type_of(value);
                    let code = self.expr(value, Some(&tt))?;
                    let code = self.coerce(code, &vt, &tt);
                    let place = self.lvalue(target)?;
                    let _ = writeln!(out, "        {} = {};", place, code);
                    if let ExprKind::Var(n) = &target.kind {
                        if self.shared_sums.get(n) == Some(&true) {
                            let _ = writeln!(out, "        __seen_{n} |= saanru_loop_far(v_{n});");
                        }
                    }
                }
            }
            StmtKind::Expr(e) => {
                let t = self.type_of(e);
                // A discarded owning result (e.g. calling a function that
                // returns a String without binding it) must still be dropped.
                let code = self.borrowed_expr(e, Some(&t))?;
                if matches!(&e.kind, ExprKind::Call(n, _) if n == "spawn") {
                    // Nobody can join it.
                    let _ = writeln!(out, "        saanru_thread_leave({});", code);
                } else {
                    let _ = writeln!(out, "        (void)({});", code);
                }
            }
            StmtKind::Give(e) => {
                let (slot, ty) = self.value_slots.last().cloned().ok_or("internal: a value outside an expression")?;
                let code = self.owned_expr(e, &ty)?;
                let _ = writeln!(out, "        {} = {};", slot, code);
            }
            StmtKind::Return(v) => {
                let ret = self.cur_ret.clone();
                let ct = self.reg.ctype(&ret);
                self.gone = match v.as_ref().map(|e| (e, &e.kind)) {
                    Some((e, ExprKind::Var(n))) if self.takes.contains(&(e as *const Expr as usize)) && self.type_of(e) == ret => {
                        Some(n.clone()).filter(|n| self.local_ty(n).as_ref() == Some(&ret))
                    }
                    _ => None,
                };
                let code = match (v, self.gone.clone()) {
                    (_, Some(n)) => self.handed(&ret, &format!("v_{}", n)),
                    (Some(e), None) => self.owned_expr(e, &ret)?,
                    (None, None) => "0".to_string(),
                };
                // `__kresult` has taken the value: it is no longer a temporary of this statement.
                if let Some(f) = self.hoist_stack.last_mut() {
                    f.pending.clear();
                }
                let mut rest = String::new();
                if let Some(f) = self.current_decl {
                    self.ensures_into(f, &mut rest)?;
                }
                let mut tail = String::new();
                // Keep unwind cleanups attached to their C owners. A hidden outer owner is
                // known by a pointer that exists only in the shadowing scope.
                let share = !self.unwinds && !self.in_main && !self.in_closure && !self.in_task
                    && !self.in_parallel_body && !self.forking && self.hidden.is_empty();
                self.emit_all_drops(&mut rest, share.then_some(&mut tail))?;
                self.gone = None;
                let shared = tail.lines().count() >= 2;
                if !shared { rest.push_str(&tail); }
                if shared {
                    let next = self.return_tails.len();
                    let id = self.return_tails.entry(tail).or_insert(next);
                    let _ = writeln!(out, "        {{\n            {ct} __kresult = {code};\n{rest}\x1f{id}\x1f        }}");
                } else if rest.is_empty() {
                    // Without a variable C compilers write a struct to where the caller wants it.
                    let _ = writeln!(out, "        return {};", code);
                } else {
                    let (owner, result) = (self.owner(&ret)?, self.handed(&ret, "__kresult"));
                    let _ = writeln!(out, "        {{\n            {} __kresult{} = {};\n{}            return {};\n        }}", ct, owner, code, rest, result);
                }
            }
            StmtKind::If { cond, then_block, else_block } => {
                let c = self.expr(cond, Some(&Type::Bool))?;
                let _ = writeln!(out, "        if ({}) {{", c);
                self.block_into_inline(then_block, out)?;
                out.push_str("        }");
                if let Some(eb) = else_block {
                    out.push_str(" else {\n");
                    self.block_into_inline(eb, out)?;
                    out.push_str("        }\n");
                } else {
                    out.push('\n');
                }
            }
            StmtKind::While { cond, body, .. } => {
                if self.opts.parallel && !self.in_parallel_body {
                    if let Some(plan) = self.plan_parallel(cond, body) {
                        self.gen_parallel(&plan, out)?;
                        return Ok(());
                    }
                }
                self.serial_while(cond, body, out)?;
            }
            StmtKind::Match { scrutinee, arms } => {
                let st = self.type_of(scrutinee);
                let scrut = self.borrowed_expr(scrutinee, Some(&st))?;
                self.match_counter += 1;
                if !matches::is_switch(arms, &st, self.checked) {
                    return self.match_in_turn(&scrut, &if st == Type::IntLit { Type::I64 } else { st }, arms, out);
                }
                let tmp = format!("__m_{}", self.match_counter);
                match &st {
                    Type::Named(n) if self.enums.contains_key(n) => {
                        let enum_name = n.clone();
                        let variants = self.enums.get(&enum_name).cloned().unwrap_or_default();
                        let ct = self.reg.ctype(&st);
                        // Nothing else sees a value without a name, so what the arms bind moves out
                        // of it, and there may be nothing left to give back.
                        let unnamed = scrut.strip_prefix("__t_").is_some_and(|n| n.bytes().all(|c| c.is_ascii_digit()));
                        if unnamed && self.takes_all(&enum_name, &variants, arms) {
                            if let (Some(drop), Some(f)) = (self.drop_of(&st, &scrut)?, self.hoist_stack.last_mut()) {
                                f.drops.retain(|d| *d != drop);
                            }
                        }
                        let _ = writeln!(out, "        {} {} = {};", ct, tmp, scrut);
                        let _ = writeln!(out, "        switch (({}).tag) {{", tmp);
                        let mut has_wildcard = false;
                        for arm in arms {
                            let alts = pattern_alts(&arm.pattern);
                            let mut emitted_default = false;
                            for alt in alts {
                                match alt {
                                    Pattern::Wildcard => {
                                        has_wildcard = true;
                                        if !emitted_default {
                                            emitted_default = true;
                                            out.push_str("        default: {\n");
                                            self.block_into_inline(&arm.body, out)?;
                                            out.push_str("            break;\n        }\n");
                                        }
                                    }
                                    Pattern::Variant { variant, parts, .. } => {
                                        let payload = variants
                                            .iter()
                                            .find(|(v, _)| v == variant)
                                            .map(|(_, p)| p.clone())
                                            .unwrap_or_default();
                                        let _ = writeln!(
                                            out,
                                            "        case saanru_tag_{}_{}: {{",
                                            mangle(&enum_name),
                                            mangle(variant)
                                        );
                                        self.push_scope();
                                        for (j, b) in parts.iter().filter_map(Pattern::plain_name).enumerate().filter(|(_, b)| *b != "_") {
                                            let pt = payload.get(j).cloned().unwrap_or(Type::Never);
                                            let pct = self.reg.ctype(&pt);
                                            let field = self.payload_at(&format!("({})", tmp), &enum_name, variant, j, &pt);
                                            let owner = self.owner(&pt)?;
                                            self.hide(b, out);
                                            match self.clone_fn(&pt)? {
                                                Some(_) if unnamed && !self.is_boxed(&enum_name, variant, j) => {
                                                    let from = format!("({}).u.{}.f{}", scrut, mangle(variant), j);
                                                    let _ = writeln!(out, "            {} v_{}{} = {}; {} = ({}){{0}};", pct, b, owner, from, from, pct);
                                                }
                                                Some(cl) => {
                                                    let _ = writeln!(out, "            {} v_{}{} = {}({});", pct, b, owner, cl, field);
                                                }
                                                None => {
                                                    let _ = writeln!(out, "            {} v_{} = {};", pct, b, field);
                                                }
                                            }
                                            self.declare_local(b, pt);
                                        }
                                        // The body may declare the names again.
                                        out.push_str("            {\n");
                                        self.block_into_inline(&arm.body, out)?;
                                        out.push_str("            }\n");
                                        if !crate::check::always_returns(&arm.body) {
                                            self.emit_scope_end(out, "            ")?;
                                        }
                                        self.pop_scope();
                                        out.push_str("            break;\n        }\n");
                                    }
                                    _ => {}
                                }
                            }
                        }
                        if !has_wildcard {
                            // The checker has seen an arm for every variant.
                            out.push_str("        default: __builtin_trap();\n");
                        }
                        out.push_str("        }\n");
                    }
                    Type::Str | Type::String => {
                        let _ = writeln!(out, "        {{");
                        let _ = writeln!(out, "            saanru_str {t} = {e};", t = tmp, e = self.coerce(scrut, &st, &Type::Str));
                        let mut first = true;
                        let mut has_wildcard = false;
                        // Non-wildcard arms first; a wildcard arm matches everything after them.
                        let mut items: Vec<(bool, Option<String>, &crate::ast::MatchArm)> = Vec::new();
                        for arm in arms {
                            let alts = pattern_alts(&arm.pattern);
                            let mut conds: Vec<String> = Vec::new();
                            let mut is_wild = false;
                            for alt in alts {
                                match alt {
                                    Pattern::Lit(e) => {
                                        let lit = self.expr(e, Some(&Type::Str))?;
                                        conds.push(format!(
                                            "(({t}).len == ({l}).len && saanru_cmp(({t}).ptr, ({l}).ptr, (size_t)({t}).len) == 0)",
                                            t = tmp,
                                            l = lit
                                        ));
                                    }
                                    Pattern::Wildcard => is_wild = true,
                                    _ => {}
                                }
                            }
                            if is_wild {
                                items.push((true, None, arm));
                            } else if !conds.is_empty() {
                                items.push((false, Some(conds.join(" || ")), arm));
                            }
                        }
                        for (is_wild, cond, arm) in items {
                            if is_wild {
                                has_wildcard = true;
                                out.push_str("            else {\n");
                                self.block_into_inline(&arm.body, out)?;
                                out.push_str("            }\n");
                                first = false;
                            } else if let Some(cond) = cond {
                                let _ = writeln!(
                                    out,
                                    "            {}if ({}) {{",
                                    if first { "" } else { "else " },
                                    cond
                                );
                                self.block_into_inline(&arm.body, out)?;
                                out.push_str("            }\n");
                                first = false;
                            }
                        }
                        if !has_wildcard && first {
                            let _ = writeln!(
                                out,
                                "            saanru_fail(\"type\", \"{}\", \"no match arm matched\", {});",
                                self.cur_fn, s.span.code()
                            );
                        }
                        out.push_str("        }\n");
                    }
                    t if t.is_integer() || *t == Type::Bool => {
                        let _ = writeln!(out, "        switch ((int64_t)({})) {{", scrut);
                        let mut has_wildcard = false;
                        for arm in arms {
                            let alts = pattern_alts(&arm.pattern);
                            let mut labels: Vec<String> = Vec::new();
                            let mut is_default = false;
                            for alt in alts {
                                match alt {
                                    Pattern::Lit(e) => {
                                        // Case labels must be C constant expressions.
                                        let v = match const_label(e) {
                                            Some(v) => v,
                                            None => self.expr(e, Some(&Type::I64))?,
                                        };
                                        labels.push(v);
                                    }
                                    Pattern::Wildcard => is_default = true,
                                    _ => {}
                                }
                            }
                            let mut any = false;
                            for v in &labels {
                                let _ = writeln!(out, "        case (int64_t)({}):", v);
                                any = true;
                            }
                            if is_default {
                                has_wildcard = true;
                                out.push_str("        default:\n");
                                any = true;
                            }
                            if !any {
                                continue;
                            }
                            out.push_str("        {\n");
                            self.block_into_inline(&arm.body, out)?;
                            out.push_str("            break;\n        }\n");
                        }
                        if !has_wildcard {
                            let _ = writeln!(
                                out,
                                "        default: saanru_fail(\"type\", \"{}\", \"no match arm matched\", {});",
                                self.cur_fn, s.span.code()
                            );
                        }
                        out.push_str("        }\n");
                    }
                    other => {
                        return Err(format!("cannot match on `{}` in the C backend (line {})", other, s.span.line))
                    }
                }
            }
            StmtKind::Break => {
                self.emit_loop_exit_drops(out)?;
                match self.loop_stack.last().cloned() {
                    Some((_, _, id)) => {
                        let _ = writeln!(out, "        goto __saanru_break_{};", id);
                    }
                    None => out.push_str("        break;\n"),
                }
            }
            StmtKind::Continue => {
                self.emit_loop_exit_drops(out)?;
                match self.loop_stack.last().cloned() {
                    Some((_, _, id)) => {
                        let _ = writeln!(out, "        goto __saanru_continue_{};", id);
                    }
                    None => out.push_str("        continue;\n"),
                }
            }
            StmtKind::Block(b) => self.block_into(b, out)?,
            // `match_in_turn` has looked at it.
            StmtKind::Guard(_) => {}
        }
        Ok(())
    }

    /// Like `block_into` but without the extra braces (the caller emitted them).
    fn block_into_inline(&mut self, b: &'a Block, out: &mut String) -> Result<(), String> {
        self.push_scope();
        let outer = self.following;
        self.stmts_into(&b.stmts, out)?;
        self.following = outer;
        if !crate::check::always_returns(b) {
            self.emit_scope_end(out, "            ")?;
        }
        self.pop_scope();
        Ok(())
    }

    fn lvalue(&mut self, e: &'a Expr) -> Result<String, String> {
        let known = self.look(e)?;
        let code = self.place_code(e);
        for key in known {
            self.inside.remove(&key);
            self.fixed.remove(&key);
        }
        code
    }

    /// Before the place `e` is read, written or lent: computes and looks at the indexes in it that
    /// C would not keep in order, and gives the addresses that `place_code` knows about then. In a
    /// variable all indexes come first, from left to right, and then the first look at one of them.
    /// In what a call gives, one comes after the other.
    fn look(&mut self, e: &'a Expr) -> Result<Vec<usize>, String> {
        let (mut steps, mut root) = (Vec::new(), e);
        while let ExprKind::Index(base, _) | ExprKind::Field(base, _) = &root.kind {
            if let ExprKind::Index(_, idx) = &root.kind {
                steps.push(Step { at: root, idx, open: !self.checked.proved_bounds.contains(&(root as *const Expr as usize)), shows: false, apart: false });
            }
            root = base;
        }
        let settled = self.settled.contains(&(e as *const Expr as usize));
        if steps.is_empty() || steps.len() == 1 && !settled || !self.hoist_enabled || self.hoist_stack.is_empty() {
            return Ok(Vec::new());
        }
        steps.reverse();
        for s in &mut steps {
            s.shows = self.may_stop(s.idx) || self.acts(s.idx);
            s.apart = s.open && (matches!(&s.at.kind, ExprKind::Index(base, _) if matches!(self.type_of(base), Type::Array(..))) || self.type_of(s.idx) == Type::U64);
        }
        self.order(&steps.iter().map(|s| s.idx).collect::<Vec<_>>(), None);
        for (i, s) in steps.iter().enumerate() {
            if s.shows && steps.iter().enumerate().any(|(j, other)| other.open && i != j) {
                self.keep(s.idx);
            }
        }
        // The looks before this step come now.
        let named = matches!(root.kind, ExprKind::Var(_));
        let now = if settled { steps.len() } else { steps.iter().rposition(|s| s.apart || !named && s.shows).unwrap_or(0) };
        // Of a settled place, also an index that can stop by itself where the look at it is proved.
        if !steps[..now].iter().any(|s| s.open || settled && s.shows) {
            return Ok(Vec::new());
        }
        let mut known = Vec::new();
        if named {
            for s in &steps {
                known.extend(self.fix_index(s.idx)?);
            }
        } else {
            let value = self.place_code(root)?;
            self.fixed.insert(root as *const Expr as usize, value);
            known.push(root as *const Expr as usize);
        }
        for (i, s) in steps.iter().enumerate() {
            known.extend(self.fix_index(s.idx)?);
            if s.open && i < now {
                let code = self.look_code(s.at)?;
                let name = self.hoist_named(&Type::I64, code)?;
                self.inside.insert(s.at as *const Expr as usize, name);
                known.push(s.at as *const Expr as usize);
            }
        }
        Ok(known)
    }

    /// Computes an index now, because the place that it is in is written down more than once.
    fn fix_index(&mut self, idx: &'a Expr) -> Result<Option<usize>, String> {
        let key = idx as *const Expr as usize;
        if self.fixed.contains_key(&key) {
            return Ok(None);
        }
        if !matches!(idx.kind, ExprKind::Int(_) | ExprKind::Var(_)) {
            self.keep(idx);
        }
        let code = self.expr(idx, Some(&Type::I64))?;
        self.fixed.insert(key, code);
        Ok(Some(key))
    }

    /// C for the index of `e`, an `Index`, that stops the program when it is outside.
    fn look_code(&mut self, e: &'a Expr) -> Result<String, String> {
        let ExprKind::Index(base, idx) = &e.kind else { return Err("internal: no index to look at".to_string()) };
        let bt = self.type_of(base);
        let i = self.index_code(idx, e.span)?;
        let place = format!("\"{}\", {}", self.cur_fn, e.span.code());
        if let Type::Array(_, n) = bt {
            return Ok(format!("saanru_idx((int64_t)({i}), {n}, {place})"));
        }
        let helper = self.vec_helper(&bt, e.span)?;
        let base = self.place_code(base)?;
        Ok(format!("saanru_in{helper}(&({base}), (int64_t)({i}), {place})"))
    }

    /// C for the number in `idx`.
    fn index_code(&mut self, idx: &'a Expr, span: Span) -> Result<String, String> {
        let code = self.expr(idx, Some(&Type::I64))?;
        if self.type_of(idx) != Type::U64 {
            return Ok(code);
        }
        Ok(format!("saanru_index_u({}, \"{}\", {})", code, self.cur_fn, span.code()))
    }

    fn place_code(&mut self, e: &'a Expr) -> Result<String, String> {
        match &e.kind {
            ExprKind::Var(n) => match self.local_ty(n) {
                Some(Type::Ref(..)) => Ok(format!("(*v_{})", n)),
                Some(_) => Ok(format!("v_{}", n)),
                None => match self.consts.get(n).cloned() {
                    // Constants have no storage of their own; a compound literal
                    // is an lvalue, so `&CONST` and methods on a constant work.
                    Some((ty, cv)) => {
                        let lit = self.const_c_expr(&ty, &cv);
                        match ty {
                            // const_c_expr already emits a compound literal for str.
                            Type::Str => Ok(lit),
                            _ => Ok(format!("(({}){{{}}})", self.reg.ctype(&ty), lit)),
                        }
                    }
                    None => match &self.result_binding {
                        Some(r) if n == "result" => Ok(r.clone()),
                        // `Size::Small.price()`: a value without a place until now.
                        _ if self.variants.contains_key(n) => {
                            let t = self.type_of(e);
                            let code = self.expr(e, Some(&t))?;
                            self.hoist_named(&t, code)
                        }
                        _ => Ok(format!("v_{}", n)),
                    },
                },
            },
            ExprKind::Index(base, idx) => {
                let bt = self.type_of(base);
                let array = matches!(bt, Type::Array(..));
                if !array && self.indexable_elem_of(&bt).is_none() {
                    return Err(format!("indexing non-array at line {}", e.span.line));
                }
                if let Some(i) = self.inside.get(&(e as *const Expr as usize)).cloned() {
                    return Ok(format!("({}){}.data[{}]", self.place_code(base)?, if array { "" } else { ".v_buf" }, i));
                }
                if !array {
                    return self.vec_slot(base, idx, e.span);
                }
                let base_code = self.place_code(base)?;
                if self.checked.proved_bounds.contains(&(e as *const Expr as usize)) {
                    let it = self.expr(idx, Some(&Type::I64))?;
                    return Ok(self.elided(e as *const Expr as usize, "bounds", format!("({}).data[(int64_t)({})]", base_code, it)));
                }
                Ok(format!("({}).data[{}]", base_code, self.look_code(e)?))
            }
            ExprKind::Field(base, field) => {
                let bt = self.type_of(base);
                // Is the field itself a reference? Then reading/writing it goes
                // through the pointer stored in the struct.
                let is_ref_field = match &bt {
                    Type::Named(n) => self
                        .checked
                        .structs
                        .get(n)
                        .and_then(|fs| fs.iter().find(|(f, _)| f == field))
                        .map(|(_, t)| matches!(t, Type::Ref(..)))
                        .unwrap_or(false),
                    _ => false,
                };
                let base_code = self.place_code(base)?;
                let place = match bt {
                    Type::Tuple(_) => format!("({}).f{}", base_code, field),
                    Type::Named(n) if self.extern_structs.contains(&n) => {
                        format!("({}).{}", base_code, field)
                    }
                    _ => format!("({}).v_{}", base_code, field),
                };
                if is_ref_field {
                    Ok(format!("(*({}))", place))
                } else {
                    Ok(place)
                }
            }
            // `f().x`: the value needs somewhere to be.
            _ if self.hoist_enabled && !self.hoist_stack.is_empty() => {
                if let Some(name) = self.fixed.get(&(e as *const Expr as usize)) {
                    return Ok(name.clone());
                }
                let t = self.type_of(e);
                let code = self.expr_now(e, Some(&t))?;
                self.hoist_named(&t, code)
            }
            _ => Err(format!("invalid assignment target at line {}", e.span.line)),
        }
    }

    /// `code`, trapping when it is outside `ty`'s range. With checks off it
    /// wraps at the type's width instead.
    fn fit(&self, code: String, ty: &Type, span: Span) -> String {
        let Some((lo, hi)) = crate::check::int_type_range(ty) else { return code };
        if !self.opts.check_contracts && !self.opts.bounds_checks {
            return match ty {
                Type::U64 | Type::I64 => code,
                _ => format!("((int64_t)({})({}))", abi_ctype(ty), code),
            };
        }
        format!("saanru_fit({}, {}, {}, \"{}\", {})", code, c_int(lo), c_int(hi), self.cur_fn, span.code())
    }

    /// Whether evaluating `e` can do something other code notices: print, write
    /// a variable or shared storage, or leave the statement.
    fn acts(&self, e: &Expr) -> bool {
        let shares = |a: &Expr| {
            let t = self.type_of(a);
            matches!(t, Type::Ref(_, true)) || matches!(&a.kind, ExprKind::Var(n) if matches!(self.local_ty(n), Some(Type::Ref(_, true)))) || self.has_handle(&t)
        };
        match &e.kind {
            ExprKind::Value(_) | ExprKind::CallValue(..) => return true,
            ExprKind::MethodCall(base, m, args) => {
                let of = match self.type_of(base) {
                    Type::Named(n) => n,
                    t => t.to_string(),
                };
                let suffix = format!("::{}", m);
                let exact = format!("{}{}", of, suffix);
                let impure = if self.checked.fns.contains_key(&exact) { self.impure.contains(&exact) } else { self.impure.iter().any(|f| f.ends_with(&suffix)) };
                let steady = self.checked.steady.contains(&(&**base as *const Expr as usize));
                if !steady && self.checked.may_change_self(m) || impure || shares(base) || args.iter().any(shares) {
                    return true;
                }
            }
            ExprKind::Call(name, args) if !self.variants.contains_key(name) => {
                let known = self.checked.fns.contains_key(name);
                if name == "buffer_set" || is_effectful_builtin(name) || self.impure.contains(name) || self.local_ty(name).is_some() {
                    return true;
                }
                if if known { args.iter().any(shares) } else { !is_pure_builtin(name) } {
                    return true;
                }
            }
            _ => {}
        }
        e.children().into_iter().any(|x| self.acts(x))
    }

    /// Whether the type holds storage that copies of the value share.
    fn has_handle(&self, t: &Type) -> bool {
        self.holds(t, true, &mut HashSet::new(), &|t| matches!(t, Type::App(..) | Type::Fn(..) | Type::Dyn(_)))
    }

    /// Whether a value of type `t` has a part that is a `leaf`, also behind
    /// references if `refs`.
    fn holds(&self, t: &Type, refs: bool, seen: &mut HashSet<String>, leaf: &dyn Fn(&Type) -> bool) -> bool {
        if leaf(t) {
            return true;
        }
        match t {
            Type::Ref(el, _) => refs && self.holds(el, refs, seen, leaf),
            Type::Array(el, _) => self.holds(el, refs, seen, leaf),
            Type::Tuple(items) => items.iter().any(|t| self.holds(t, refs, seen, leaf)),
            Type::Named(n) if seen.insert(n.clone()) => match self.enums.get(n) {
                Some(vs) => vs.iter().any(|(_, p)| p.iter().any(|t| self.holds(t, refs, seen, leaf))),
                None => self.checked.structs.get(n).is_some_and(|fs| fs.iter().any(|(_, t)| self.holds(t, refs, seen, leaf))),
            },
            _ => false,
        }
    }

    fn is_boxed(&self, enum_name: &str, variant: &str, j: usize) -> bool {
        // Most programs have none.
        !self.boxed.is_empty() && self.boxed.contains(&(enum_name.to_string(), variant.to_string(), j))
    }

    /// C for payload `j`, of type `t`, of the enum value `v`.
    fn payload_at(&mut self, v: &str, enum_name: &str, variant: &str, j: usize, t: &Type) -> String {
        let slot = format!("{}.u.{}.f{}", v, mangle(variant), j);
        if self.is_boxed(enum_name, variant, j) {
            format!("(*({}*){})", self.reg.ctype(t), slot)
        } else {
            slot
        }
    }

    /// The function that makes (`new`) or drops (`drop`) the box of a `t`, or
    /// gives a box storage of its own (`own`).
    fn box_fn(&mut self, what: &str, t: &Type) -> Result<String, String> {
        let name = format!("saanru_box_{}_{}", what, mangle(&t.to_string()));
        if !self.emitted_clone.insert(name.clone()) {
            return Ok(name);
        }
        let ct = self.reg.ctype(t);
        let body = match what {
            "new" => format!("static void* {name}({ct} v) {{ {ct}* p = ({ct}*)saanru_hdr_alloc((int64_t)sizeof v); *p = v; return p; }}"),
            "drop" => {
                let _ = writeln!(self.protos, "static void {name}(void** p);");
                let inner = self.drop_fn(t)?.map_or(String::new(), |f| format!("{f}(({ct}*)*p); "));
                format!(
                    "static void {name}(void** p) {{ if (!*p) return; saanru_hdr* h = (saanru_hdr*)*p - 1; if (SAANRU_RC_DEC(h)) {{ {inner}saanru_free(h); }} *p = NULL; }}"
                )
            }
            _ => {
                let (new, drop) = (self.box_fn("new", t)?, self.box_fn("drop", t)?);
                let copy = self.clone_fn(t)?.map_or(String::new(), |f| f.to_string());
                format!(
                    "static void {name}(void** p) {{ if (*p && SAANRU_RC_SHARED((saanru_hdr*)*p - 1)) {{ void* n = {new}({copy}(*({ct}*)*p)); {drop}(p); *p = n; }} }}"
                )
            }
        };
        let _ = writeln!(self.closures, "{body}");
        Ok(name)
    }

    /// Whether evaluating `e` earlier or later makes no difference, given that
    /// what runs in between may change the variables `written`.
    fn still(&self, e: &Expr, written: &[String]) -> bool {
        let kids = |s: &Self| e.children().into_iter().all(|x| s.still(x, written));
        let proved = self.checked.proved_arith.contains(&(e as *const Expr as usize));
        match &e.kind {
            ExprKind::Int(_) | ExprKind::Big(_) | ExprKind::Float(_) | ExprKind::Str(_) | ExprKind::Bool(_) => true,
            ExprKind::Var(n) => !written.contains(n) && !matches!(self.local_ty(n), Some(Type::Ref(..))),
            ExprKind::Borrow(x, _) => root_var(x).is_some() && !self.in_vec(x) && place_indexes(x).iter().all(|i| matches!(i.kind, ExprKind::Int(_))),
            ExprKind::Binary(op, l, r) => {
                let traps = !proved
                    && !(self.type_of(l).is_float() || self.type_of(r).is_float())
                    && matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem | BinOp::Shl | BinOp::Shr);
                !traps && kids(self)
            }
            ExprKind::Unary(UnOp::Neg, x) => (matches!(x.kind, ExprKind::Int(_)) || self.type_of(x).is_float()) && kids(self),
            ExprKind::Check(..) => proved && kids(self),
            ExprKind::Cast(..) => kids(self),
            ExprKind::Unary(..)
            | ExprKind::Field(..)
            | ExprKind::TupleLit(_)
            | ExprKind::ArrayLit(_)
            | ExprKind::ArrayRepeat(..)
            | ExprKind::StructLit(..) => kids(self),
            ExprKind::Call(n, _) if self.variants.contains_key(n) => kids(self),
            _ => false,
        }
    }

    /// The parts of an expression or statement are evaluated left to right, but
    /// C picks its own order for operands and arguments, and temporaries of a
    /// later part come before all of an earlier one. Where that could show,
    /// the earlier part goes into a temporary of its own. It shows when one of them
    /// acts, and when two may stop with an error, because the first error counts.
    /// `own` is the part in whose C the operation itself looks at something, which
    /// comes after all parts.
    fn order(&mut self, parts: &[&Expr], own: Option<usize>) {
        if parts.len() < 2 || !self.hoist_enabled || self.hoist_stack.is_empty() {
            return;
        }
        let acts: Vec<bool> = parts.iter().map(|e| self.acts(e)).collect();
        let stops: Vec<bool> = parts.iter().map(|e| self.may_stop(e)).collect();
        let act = acts.contains(&true);
        if !act && stops.iter().filter(|s| **s).count() + (own.is_some() as usize) < 2 {
            return;
        }
        let writes: Vec<Vec<String>> = parts
            .iter()
            .map(|e| {
                let mut w = Vec::new();
                if act {
                    self.checked.writes(e, &mut w);
                }
                w
            })
            .collect();
        for i in 0..parts.len() {
            let last = own.is_some_and(|at| at != i);
            let clash = acts[i] && last
                || act && (i + 1..parts.len()).any(|j| {
                    (acts[j] && !self.still(parts[i], &writes[j])) || (acts[i] && !self.still(parts[j], &writes[i]))
                });
            if clash {
                self.keep(parts[i]);
            } else if stops[i] && (last || stops[i + 1..].contains(&true)) {
                self.settle(parts[i]);
            }
        }
    }

    /// Marks an expression whose errors have to come when it comes up, while nothing acts before it
    /// is needed. What is in a place can stay there then: only the indexes are looked at.
    fn settle(&mut self, e: &Expr) {
        let place = if let ExprKind::Borrow(x, _) = &e.kind { x } else { e };
        let t = self.type_of(e);
        if !matches!(place.kind, ExprKind::Index(..) | ExprKind::Field(..)) || root_var(place).is_none() {
            self.keep(e);
        } else if t.is_integer() || t.is_float() || t == Type::Bool {
            self.spill.insert(e as *const Expr as usize);
        } else {
            self.settled.insert(place as *const Expr as usize);
        }
    }

    /// Marks an expression to be computed when it comes up. For a place that is
    /// lent, that means the indexes in it.
    fn keep(&mut self, e: &Expr) {
        self.spill.insert(e as *const Expr as usize);
        match &e.kind {
            ExprKind::Borrow(x, _) => {
                self.keep(x);
                // Nothing can change its size while it is lent.
                self.settled.insert(&**x as *const Expr as usize);
            }
            ExprKind::Index(..) | ExprKind::Field(..) => {
                for i in place_indexes(e) {
                    if !matches!(i.kind, ExprKind::Int(_)) {
                        self.spill.insert(i as *const Expr as usize);
                    }
                }
            }
            _ => {}
        }
    }

    /// Marks all parts of a call that does something of its own between or
    /// after its arguments, as `println` does.
    fn keep_all(&mut self, parts: &[&Expr]) {
        if !self.hoist_enabled || self.hoist_stack.is_empty() {
            return;
        }
        if parts.iter().skip(1).any(|e| !self.still(e, &[])) {
            let act = parts.iter().any(|e| self.acts(e));
            for e in parts {
                if act && !self.still(e, &[]) {
                    self.keep(e);
                } else if self.may_stop(e) {
                    self.settle(e);
                }
            }
        }
    }

    /// Whether evaluating `e` can stop with an error. In doubt it can.
    fn may_stop(&self, e: &Expr) -> bool {
        let key = e as *const Expr as usize;
        let here = match &e.kind {
            ExprKind::Int(_) | ExprKind::Big(_) | ExprKind::Float(_) | ExprKind::Str(_) | ExprKind::Bool(_) | ExprKind::Var(_) | ExprKind::Closure(_) => return false,
            ExprKind::Field(..) | ExprKind::Borrow(..) | ExprKind::TupleLit(_) | ExprKind::ArrayLit(_) | ExprKind::ArrayRepeat(..) | ExprKind::StructLit(..) | ExprKind::Unary(UnOp::Not, _) => false,
            ExprKind::Unary(UnOp::Neg, x) => !matches!(x.kind, ExprKind::Int(_)) && !self.type_of(x).is_float(),
            ExprKind::Binary(op, l, r) => {
                matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem | BinOp::Shl | BinOp::Shr)
                    && !self.checked.proved_arith.contains(&key)
                    && !(self.type_of(l).is_float() || self.type_of(r).is_float())
            }
            ExprKind::Check(..) => !self.checked.proved_arith.contains(&key),
            ExprKind::Index(..) => !self.checked.proved_bounds.contains(&key),
            ExprKind::Cast(x, t) => matches!(t, Type::Foreign(_)) || matches!(self.type_of(x), Type::Foreign(_)),
            ExprKind::Call(name, _) if self.variants.contains_key(name) => false,
            ExprKind::Call(name, args) => {
                self.checked.fns.contains_key(name)
                    || self.local_ty(name).is_some()
                    || !match name.as_str() {
                        "str_from" | "str_new" | "str_push" | "str_concat" | "str_trim" | "str_upper" | "str_lower" | "str_len" | "str_find" | "str_contains" | "str_eq" | "str_bytes" => true,
                        "len" | "buffer_len" | "buffer_empty" | "int_to_str" | "float_shortest" | "hash" | "clock_ms" | "monotonic_ms" | "arg_count" | "env" => true,
                        "sqrt" | "floor" | "sin" | "cos" | "pow" | "min" | "max" => true,
                        crate::ast::JOIN | crate::ast::ADD | crate::ast::SHOW => true,
                        "float_to_str" => args.len() == 1,
                        "buffer_get" | "buffer_filled" => self.checked.proved_bounds.contains(&key),
                        _ => false,
                    }
            }
            _ => true,
        };
        here || e.children().into_iter().any(|x| self.may_stop(x))
    }

    /// The same for the statements of `b`.
    fn block_may_stop(&self, b: &Block) -> bool {
        let mut stops = false;
        crate::range::for_each_stmt(b, &mut |s| stops |= crate::range::stmt_exprs(s).iter().any(|e| self.may_stop(e)));
        stops
    }

    /// What a part of `e` owns belongs to nobody while it is on its way into the whole. So no
    /// other part may stop with an error then: those that can come first and get a name, as
    /// does what is owned before one of them.
    fn hold(&mut self, e: &Expr, parts: &[&Expr]) {
        if !self.unwinds || !self.hoist_enabled || self.hoist_stack.is_empty() {
            return;
        }
        // What a function takes of them; a literal takes all.
        let params = match &e.kind {
            ExprKind::Call(name, _) => match self.local_ty(name) {
                Some(Type::Fn(params, _)) => Some(params),
                _ => self.checked.fns.get(name).map(|f| f.params.clone()),
            },
            ExprKind::CallValue(f, _) => match function_of(self.type_of(f)) {
                Type::Fn(params, _) => Some(std::iter::once(Type::Unit).chain(params).collect()),
                _ => None,
            },
            ExprKind::MethodCall(base, name, _) => {
                let of = if let Type::Named(n) = self.type_of(base) { n } else { "String".to_string() };
                self.checked.fns.get(&format!("{of}::{name}")).map(|f| f.params.clone())
            }
            _ => None,
        };
        let taken = |i: usize| match params.as_ref().and_then(|p| p.get(i)) {
            // A temporary goes to a wrapper that lends it.
            Some(Type::Ref(..)) if i > 0 || !matches!(e.kind, ExprKind::MethodCall(..)) => false,
            Some(Type::Ref(..)) => self.owns(&self.type_of(parts[i])) && !self.is_place_read(parts[i]),
            Some(t) => self.owns(t),
            None => self.owns(&self.type_of(parts[i])),
        };
        let stops: Vec<bool> = parts.iter().map(|p| self.may_stop(p)).collect();
        let (checked, stopping) = (self.checks_length(e), stops.iter().filter(|s| **s).count());
        if !(0..parts.len()).any(|i| (checked || stopping > stops[i] as usize) && taken(i)) {
            return;
        }
        let last = if checked { parts.len() } else { stops.iter().rposition(|s| *s).unwrap_or(0) };
        for (i, part) in parts.iter().enumerate() {
            if stops[i] {
                self.settle(part);
            }
            if i < last {
                self.held.insert(*part as *const Expr as usize);
            }
        }
    }

    /// Whether `e` makes a buffer whose length is looked at once all parts are there.
    fn checks_length(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Call(name, _) if name == "buffer_filled" => !self.checked.proved_bounds.contains(&(e as *const Expr as usize)),
            ExprKind::Call(name, _) => name == "buffer_grow",
            _ => false,
        }
    }

    /// C for the length `n` of a new buffer of `e`, looked at.
    fn room(&mut self, e: &Expr, n: String) -> Result<String, String> {
        let code = format!("saanru_room({}, \"{}\", {})", n, self.cur_fn, e.span.code());
        if self.unwinds && !self.hoist_stack.is_empty() { self.hoist_named(&Type::I64, code) } else { Ok(code) }
    }

    fn order_parts(&mut self, e: &'a Expr) {
        self.mark_lent_copies(e);
        match &e.kind {
            ExprKind::Binary(BinOp::And | BinOp::Or, ..) => {}
            // Its message comes after it, if at all.
            ExprKind::Call(name, _) if name == "assert" => {}
            // See `look`.
            ExprKind::Index(..) => {}
            // How far to shift is looked at where it stands.
            ExprKind::Binary(BinOp::Shl | BinOp::Shr, l, r) => {
                let open = !self.checked.proved_arith.contains(&(e as *const Expr as usize));
                self.order(&[l, r], open.then_some(1));
            }
            // What is computed here are the operands: see `unsigned`.
            ExprKind::Check(inner, Type::U64) if matches!(inner.kind, ExprKind::Binary(..)) => self.order_parts(inner),
            ExprKind::Call(name, args) => {
                let parts: Vec<&Expr> = args.iter().collect();
                self.hold(e, &parts);
                // The length of a new buffer, and how many decimals there are.
                let own = match name.as_str() {
                    "buffer_filled" if self.checks_length(e) => Some(0),
                    "buffer_grow" => Some(1),
                    "float_to_str" if args.len() > 1 => Some(1),
                    _ => None,
                };
                self.order(&parts, own.filter(|_| !self.checked.fns.contains_key(name)));
                if matches!(name.as_str(), "print" | "println") {
                    self.keep_all(&parts);
                }
            }
            kind => {
                let parts = e.children();
                if matches!(kind, ExprKind::StructLit(..) | ExprKind::TupleLit(_) | ExprKind::ArrayLit(_) | ExprKind::MethodCall(..) | ExprKind::CallValue(..)) {
                    self.hold(e, &parts);
                }
                self.order(&parts, None);
            }
        }
    }

    /// Include the evidence identity at the C operation that used it, if requested.
    fn elided(&self, ptr: usize, kind: &'static str, c: String) -> String {
        if let Some(id) = self.opts.guard_ids.as_ref().and_then(|ids| ids.get(&(ptr, kind))) {
            let hash = crate::lock::sha256(c.as_bytes());
            self.guard_shapes.borrow_mut().insert((id.clone(), hash.clone()));
            // C compilers do not take any number of parentheses, so those that are there will do.
            let inside = c.strip_prefix('(').filter(|_| in_parentheses(&c));
            format!("(/* saanru elided {id} {hash} */ {}", inside.map_or_else(|| format!("{c})"), str::to_string))
        } else { c }
    }

    /// Lowers `e` to a C expression.
    fn expr(&mut self, e: &'a Expr, expected: Option<&Type>) -> Result<String, String> {
        if let Some(name) = self.fixed.get(&(e as *const Expr as usize)) {
            return Ok(name.clone());
        }
        let code = self.expr_now(e, expected)?;
        // The statements of a value cannot sit in the middle of a C expression
        // that is only partly evaluated.
        let spill = matches!(e.kind, ExprKind::Value(_)) || self.spill.contains(&(e as *const Expr as usize));
        if !spill || !self.hoist_enabled || self.hoist_stack.is_empty() {
            return Ok(code);
        }
        let t = match (self.type_of(e), expected) {
            (Type::IntLit, _) => Type::I64,
            // `buffer_empty()` alone does not say of what.
            (Type::App(_, ts), Some(t)) if ts.contains(&Type::Never) => t.clone(),
            (t, _) => t,
        };
        if !self.owns(&t) {
            self.hoist_named(&t, code)
        } else if self.is_place_read(e) {
            // Whoever asked knows whether it needs a copy.
            Ok(code)
        } else {
            self.hoist_moved(&t, code)
        }
    }

    fn spilled(&self, e: &Expr) -> bool {
        self.hoist_enabled && !self.hoist_stack.is_empty() && self.spill.contains(&(e as *const Expr as usize))
    }

    fn expr_now(&mut self, e: &'a Expr, expected: Option<&Type>) -> Result<String, String> {
        self.order_parts(e);
        let held = self.hoist_stack.last().map_or(0, |f| f.pending.len());
        let returned = self.copy_back.len();
        let mut code = self.expr_code(e, expected)?;
        if self.copy_back.len() > returned {
            let back = self.copy_back.split_off(returned).join(" ");
            let t = self.type_of(e);
            let ct = self.reg.ctype(&t);
            code = format!("({{ {} __r{} = {}; {} {}; }})", ct, self.owner(&t)?, code, back, self.handed(&t, "__r"));
        }
        // This expression has taken what its parts left.
        if let Some(f) = self.hoist_stack.last_mut() {
            f.pending.truncate(held);
        }
        Ok(code)
    }

    /// `if`, `match` or a block as a value: a statement expression whose
    /// branches assign a variable.
    fn value_code(&mut self, e: &'a Expr, b: &'a Block) -> Result<String, String> {
        let ty = match self.type_of(e) {
            Type::IntLit => Type::I64,
            t => t,
        };
        self.tmp_counter += 1;
        let slot = format!("__v_{}", self.tmp_counter);
        let ct = self.reg.ctype(&ty);
        let zero = self.zero_value(&ty);
        let (owner, value) = (self.owner(&ty)?, self.handed(&ty, &slot));
        self.value_slots.push((slot.clone(), ty));
        let failure = self.failure.take();
        let mut code = String::new();
        let done = self.block_into(b, &mut code);
        self.failure = failure;
        self.value_slots.pop();
        done?;
        Ok(format!("({{ {} {}{} = {};\n{}        {}; }})", ct, slot, owner, zero, code, value))
    }

    fn expr_code(&mut self, e: &'a Expr, expected: Option<&Type>) -> Result<String, String> {
        let t = self.type_of(e);
        let code = match &e.kind {
            ExprKind::Value(b) => self.value_code(e, b)?,
            ExprKind::Call(name, _) if name == "buffer_empty" => {
                // Its type comes from where it goes.
                let ty = expected.cloned().unwrap_or_else(|| t.clone());
                return Ok(format!("({}){{0}}", self.reg.ctype(&ty)));
            }
            ExprKind::Call(name, args) if name == "no_entry" => {
                let of = self.type_of(&args[0]);
                let key = self.borrowed_expr(&args[0], Some(&of))?;
                let place = format!("\"{}\", {}", self.cur_fn, e.span.code());
                let stop = match &of {
                    Type::Str | Type::String => format!("saanru_no_key({}, {})", self.coerce(key, &of, &Type::Str), place),
                    Type::U64 => format!("saanru_no_number_key(\"%llu\", (uint64_t)({}), {})", key, place),
                    t if t.is_integer() => format!("saanru_no_number_key(\"%lld\", (uint64_t)({}), {})", key, place),
                    _ => format!("(void)({}), saanru_fail(\"bounds\", \"{}\", \"there is no such key\", {})", key, self.cur_fn, e.span.code()),
                };
                // Its type comes from where it goes.
                let ty = expected.cloned().unwrap_or(Type::Unit);
                return Ok(format!("({}, ({}){{0}})", stop, self.reg.ctype(&ty)));
            }
            ExprKind::Int(n) => {
                if expected.map(|x| x.is_float()).unwrap_or(false) {
                    format!("{}.0", n)
                } else {
                    c_int((*n).into())
                }
            }
            ExprKind::Big(n) => c_int((*n).into()),
            ExprKind::Float(x) => format!("{:?}", x),
            ExprKind::Str(s) => format!("(saanru_str){{ {}, {} }}", c_string(s), s.len()),
            ExprKind::Bool(b) => if *b { "true".to_string() } else { "false".to_string() },
            ExprKind::Var(n) => {
                if let Some((enum_name, variant, _)) = self.variants.get(n).cloned() {
                    format!(
                        "(saanru_s_{}){{ .tag = saanru_tag_{}_{} }}",
                        mangle(&enum_name),
                        mangle(&enum_name),
                        mangle(&variant)
                    )
                } else if n == "result" && self.result_binding.is_some() {
                    match &self.result_binding {
                        Some(b) => b.clone(),
                        None => format!("v_{}", n),
                    }
                } else {
                    match (self.local_ty(n), self.consts.get(n).cloned()) {
                        (Some(Type::Ref(..)), _) => format!("(*v_{})", n),
                        (None, Some((ty, cv))) => self.const_c_expr(&ty, &cv),
                        _ => format!("v_{}", n),
                    }
                }
            }
            ExprKind::Borrow(place, _) => format!("(&{})", self.lvalue(place)?),
            ExprKind::TupleLit(items) if items.is_empty() => "((saanru_unit)0)".to_string(),
            ExprKind::TupleLit(items) => {
                let ct = self.reg.ctype(&t);
                let mut parts = Vec::new();
                for (i, it) in items.iter().enumerate() {
                    let want = match &t {
                        Type::Tuple(ts) => ts.get(i).cloned().unwrap_or(Type::Never),
                        _ => Type::Never,
                    };
                    let c = self.owned_expr(it, &want)?;
                    parts.push(format!(".f{} = {}", i, c));
                }
                format!("({}){{ {} }}", ct, parts.join(", "))
            }
            ExprKind::Closure(cl) => {
                let thread = self.for_threads.contains(&(cl as *const ClosureExpr as usize));
                self.closure_expr(cl, thread)?
            }
            ExprKind::CallValue(callee, args) => {
                let ft = function_of(self.type_of(callee));
                // The call only borrows it: in `pick(true)(4)` somebody has to give it back.
                let callee_c = self.borrowed_expr(callee, Some(&ft))?;
                self.indirect_call(callee_c, &ft, args, e.span)?
            }
            ExprKind::MethodCall(base, method, args) => {
                let bt = self.type_of(base);
                if let Type::Dyn(trait_name) = &bt {
                    return self.dyn_method_call(base, &bt, trait_name, method, args, e.span);
                }
                let type_name = match &bt {
                    Type::Named(n) => n.clone(),
                    Type::String | Type::Str => "String".to_string(),
                    other => {
                        return Err(format!("type `{}` has no methods (line {})", other, e.span.line))
                    }
                };
                let fn_name = format!("{}::{}", type_name, method);
                let sig = self
                    .checked
                    .fns
                    .get(&fn_name)
                    .cloned()
                    .ok_or_else(|| format!("type `{}` has no method `{}`", type_name, method))?;
                let mut parts = Vec::new();
                match sig.params.first() {
                    Some(Type::Ref(inner, want_mut)) => {
                        let is_place = matches!(base.kind, ExprKind::Var(_) | ExprKind::Index(..) | ExprKind::Field(..));
                        if **inner == Type::String && (bt == Type::Str || !*want_mut && self.is_view(base)) {
                            // A `str` receiver calling a `String` method: lend a
                            // temporary `saanru_string` view over the same bytes.
                            // The view owns nothing; the original value keeps
                            // the buffer alive for the duration of the call.
                            parts.push(self.str_receiver_view(base)?);
                        } else if is_place || *want_mut && !matches!(&**inner, Type::Named(n) if self.checked.opaque.contains_key(n)) {
                            let place = self.lend(base, *want_mut)?;
                            parts.push(place);
                        } else {
                            // A temporary receiver has no address to lend, so call a
                            // by-value wrapper that evaluates it exactly once.
                            let helper = format!("saanru_tmp_{}", mangle(&fn_name));
                            if self.emitted_call_helpers.insert(helper.clone()) {
                                let (recv, entry) = self.parameter(&bt, "recv")?;
                                let mut wparams = vec![recv];
                                let mut wargs = vec!["&recv".to_string()];
                                for (i, t) in sig.params.iter().enumerate().skip(1) {
                                    wparams.push(format!("{} a{}", self.reg.ctype(t), i));
                                    wargs.push(format!("a{}", i));
                                }
                                let ret_c = self.reg.ctype(&sig.ret);
                                let mut code = format!("static {} {}({}) {{\n{}", ret_c, helper, wparams.join(", "), entry);
                                code.push_str(&format!("    {} __r{} = {}{});\n", ret_c, self.owner(&sig.ret)?, self.callee_alone(&fn_name), wargs.join(", ")));
                                // The wrapper owns `recv` (a temporary), so it drops it.
                                if let Some(d) = self.drop_of(&bt, "recv")? {
                                    code.push_str(&format!("    {}\n", d));
                                }
                                code.push_str(&format!("    return {};\n}}\n", self.handed(&sig.ret, "__r")));
                                self.closures.push_str(&code);
                            }
                            let receiver = self.owned_expr(base, &bt)?;
                            // The wrapper takes the receiver first.
                            let mut call_parts = vec![receiver];
                            call_parts.extend(parts.clone());
                            parts = call_parts;
                            // And the call itself is the wrapper.
                            let mut tail = Vec::new();
                            for (i, a) in args.iter().enumerate() {
                                let pt = sig.params.get(i + 1).cloned().unwrap_or(Type::Never);
                                let lent = self.ref_arg_code(&pt, a)?;
                                tail.push(match lent {
                                    Some(code) => code,
                                    None => self.owned_expr(a, &pt)?,
                                });
                            }
                            return Ok(format!("{}({})", helper, [parts[0].clone()].into_iter().chain(tail).collect::<Vec<_>>().join(", ")));
                        }
                    }
                    _ => {
                        let c = self.owned_expr(base, &bt)?;
                        parts.push(c);
                    }
                }
                for (i, a) in args.iter().enumerate() {
                    let pt = sig.params.get(i + 1).cloned().unwrap_or(Type::Never);
                    if let Some(code) = self.ref_arg_code(&pt, a)? {
                        parts.push(code);
                        continue;
                    }
                    parts.push(self.owned_expr(a, &pt)?);
                }
                format!("{}{})", self.callee(&fn_name), parts.join(", "))
            }
            ExprKind::Unary(op, inner) => match op {
                UnOp::Neg => {
                    if let (ExprKind::Int(n), false) = (&inner.kind, t.is_float()) {
                        return Ok(format!("INT64_C(-{})", n));
                    }
                    let c = self.expr(inner, Some(&t))?;
                    if t.is_float() {
                        format!("(-({}))", c)
                    } else {
                        let line = e.span.code();
                        let f = self.cur_fn.clone();
                        format!("saanru_sub_i(0, {}, \"{}\", {})", c, f, line)
                    }
                }
                UnOp::Not => {
                    let c = self.expr(inner, Some(&Type::Bool))?;
                    format!("(!({}))", c)
                }
            },
            ExprKind::Binary(op, l, r) => self.binary(*op, l, r, e.span, e as *const Expr as usize)?,
            ExprKind::Call(name, args) => self.call(e, name, args, e.span)?,
            ExprKind::Try(_) => return Err("internal: `?` was not expanded".to_string()),
            ExprKind::Ui(_) => return Err("internal: `ui { }` was not rewritten".to_string()),
            ExprKind::GenericCall(name, _, _) | ExprKind::GenericMethod(_, name, _, _) => {
                return Err(format!("generic call `{}` reached codegen unexpanded (line {})", name, e.span.line))
            }
            ExprKind::Index(base, _) => {
                let bt = self.type_of(base);
                if !matches!(bt, Type::Array(..)) {
                    if let Some(elem) = self.indexable_elem_of(&bt) {
                        let slot = self.lvalue(e)?;
                        return Ok(match self.clone_fn(&elem)? {
                            Some(clone) => format!("{}({})", clone, slot),
                            None if packed(&elem).is_some() => format!("((int64_t){})", slot),
                            None => slot,
                        });
                    }
                }
                self.lvalue(e)?
            }
            ExprKind::Field(_, _) => self.lvalue(e)?,
            ExprKind::StructLit(name, _, fields) => {
                let decl = self.checked.structs.get(name).cloned().ok_or_else(|| format!("unknown struct {}", name))?;
                let mut parts = Vec::new();
                let raw = self.extern_structs.contains(name);
                for (field, x) in fields {
                    let ty = decl.iter().find(|(n, _)| n == field).map(|(_, t)| t);
                    let c = self.owned_expr(x, ty.ok_or_else(|| format!("unknown field {} at line {}", field, e.span.line))?)?;
                    parts.push(format!(".{}{} = {}", if raw { "" } else { "v_" }, field, c));
                }
                format!("(saanru_s_{}){{ {} }}", mangle(name), parts.join(", "))
            }
            ExprKind::ArrayLit(els) => {
                let elem_ty = match &t {
                    Type::Array(el, _) => (**el).clone(),
                    _ => Type::Never,
                };
                let mut parts = Vec::new();
                for el in els {
                    parts.push(self.owned_expr(el, &elem_ty)?);
                }
                let ct = self.reg.ctype(&t);
                format!("({}){{ .data = {{ {} }} }}", ct, parts.join(", "))
            }
            ExprKind::ArrayRepeat(el, n) => {
                let elem_ty = match &t {
                    Type::Array(el, _) => (**el).clone(),
                    _ => Type::Never,
                };
                // The element is evaluated once; every slot after the first
                // gets a copy that is owned separately.
                let v = self.owned_expr(el, &elem_ty)?;
                format!("{}({})", self.repeat_fn(&t, &elem_ty, *n)?, v)
            }
            ExprKind::Check(inner, Type::U64) => self.unsigned(e, inner)?,
            ExprKind::Check(inner, ty) => {
                let c = self.expr(inner, Some(ty))?;
                if self.checked.proved_arith.contains(&(e as *const Expr as usize)) {
                    self.elided(e as *const Expr as usize, "arithmetic", c)
                } else {
                    self.fit(c, ty, e.span)
                }
            }
            ExprKind::Cast(inner, Type::Named(n)) if matches!(self.type_of(inner), Type::Fn(..)) => {
                let ft = self.type_of(inner);
                let (f, ct) = (self.owned_expr(inner, &ft)?, self.reg.ctype(&ft));
                format!("({{ {ct} __f = {f}; {}(saanru_net_function_new((void (*)(void))__f.f, __f.env, __f.drop)); }})", self.taken_fn(n))
            }
            ExprKind::Cast(inner, ft @ Type::Fn(..)) => {
                let from = self.type_of(inner);
                let (kept, ct) = (self.borrowed_expr(inner, Some(&from))?, self.reg.ctype(ft));
                format!("({{ saanru_net_function* __k = (saanru_net_function*)saanru_net_function_get(({kept}).p); ({ct}){{ (__typeof__((({ct}*)0)->f))__k->f, __k->env, __k->drop }}; }})")
            }
            ExprKind::Cast(inner, ty) if matches!(ty, Type::Foreign(_)) || matches!(self.type_of(inner), Type::Foreign(_)) => {
                return self.object_cast(e, inner, ty)?.ok_or_else(|| "internal: no object to convert".to_string());
            }
            ExprKind::Cast(inner, Type::Named(n)) if self.checked.opaque.contains_key(n) => {
                let c = self.expr(inner, Some(&Type::Ptr))?;
                format!("{}({})", self.taken_fn(n), c)
            }
            ExprKind::Cast(inner, Type::Ptr) => {
                let from = self.type_of(inner);
                format!("({}).p", self.borrowed_expr(inner, Some(&from))?)
            }
            ExprKind::Cast(inner, ty) => {
                let from = self.type_of(inner);
                let c = self.expr(inner, Some(ty))?;
                if ty.is_float() {
                    if from == Type::U64 {
                        self.coerce(c, &from, ty)
                    } else if *ty == Type::F32 {
                        format!("((float)({}))", c)
                    } else if from.is_integer() {
                        format!("((double)({}))", c)
                    } else {
                        c
                    }
                } else if ty.is_integer() {
                    if from.is_float() && *ty == Type::U64 {
                        format!("saanru_f2u({})", c)
                    } else if from.is_float() {
                        // Saturates at the target type's range; NaN is 0.
                        match crate::check::int_type_range(ty) {
                            Some((lo, hi)) if *ty != Type::I64 => {
                                format!("saanru_clamp(saanru_f2i({}), {}, {})", c, c_int(lo), c_int(hi))
                            }
                            _ => format!("(saanru_f2i({}))", c),
                        }
                    } else if *ty == Type::U64 {
                        format!("((uint64_t)({}))", c)
                    } else {
                        // Integer-to-integer casts narrow at the target width,
                        // matching the interpreter's truncation.
                        let narrow = match ty {
                            Type::I8 => "(int8_t)",
                            Type::I16 => "(int16_t)",
                            Type::I32 => "(int32_t)",
                            Type::U8 => "(uint8_t)",
                            Type::U16 => "(uint16_t)",
                            Type::U32 => "(uint32_t)",
                            _ => "(int64_t)",
                        };
                        format!("((int64_t){}({}))", narrow, c)
                    }
                } else {
                    c
                }
            }
        };
        Ok(code)
    }

    /// `Check(inner, u64)`: `inner` computed as a `u64`.
    fn unsigned(&mut self, e: &'a Expr, inner: &'a Expr) -> Result<String, String> {
        let proved = |s: &Self, x: &Expr| s.checked.proved_arith.contains(&(x as *const Expr as usize));
        let at = format!("\"{}\", {}", self.cur_fn, e.span.code());
        let (op, l, r) = match &inner.kind {
            ExprKind::Binary(op, l, r) if !matches!(op, BinOp::And | BinOp::Or) => (*op, l, r),
            ExprKind::Unary(UnOp::Neg, x) => {
                let c = self.expr(x, Some(&Type::U64))?;
                return Ok(format!("saanru_sub_u(0, {}, {})", c, at));
            }
            // `abs`, `min`, `max`: one of their arguments.
            _ => return self.expr(inner, Some(&Type::U64)),
        };
        let lc = self.expr(l, Some(&Type::U64))?;
        let rc = self.expr(r, Some(&Type::U64))?;
        let text = crate::check::op_text(op);
        if matches!(op, BinOp::Shl | BinOp::Shr) {
            let n = self.shift_amount(rc, r, proved(self, inner), inner as *const Expr as usize, e.span);
            return Ok(format!("((uint64_t)({}) {} {})", lc, text, n));
        }
        if matches!(op, BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor) {
            return Ok(format!("((uint64_t)({}) {} (uint64_t)({}))", lc, text, rc));
        }
        // `x + -1`
        if !self.never_negative(l) || !self.never_negative(r) {
            return Ok(format!("saanru_mix_u({}, '{}', {}, {})", self.widened(lc, l), text, self.widened(rc, r), at));
        }
        let divides = matches!(op, BinOp::Div | BinOp::Rem);
        let guard = if divides { inner } else { e };
        if proved(self, guard) {
            return Ok(self.elided(guard as *const Expr as usize, "arithmetic", format!("((uint64_t)({}) {} (uint64_t)({}))", lc, text, rc)));
        }
        let name = match op {
            BinOp::Add => "add",
            BinOp::Sub => "sub",
            BinOp::Mul => "mul",
            BinOp::Div => "div",
            _ => "rem",
        };
        Ok(format!("saanru_{}_u({}, {}, {})", name, lc, rc, at))
    }

    /// Whether the type of an operand says that it is not below 0.
    fn never_negative(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Int(n) => *n >= 0,
            _ => matches!(self.type_of(e), Type::U8 | Type::U16 | Type::U32 | Type::U64),
        }
    }

    /// An integer in 128 bits.
    fn widened(&self, code: String, e: &Expr) -> String {
        let ty = if self.type_of(e) == Type::U64 { "uint64_t" } else { "int64_t" };
        format!("(saanru_wide)({})({})", ty, code)
    }

    fn shift_amount(&self, code: String, e: &Expr, proved: bool, ptr: usize, span: Span) -> String {
        if proved {
            return self.elided(ptr, "arithmetic", format!("(int64_t)({})", code));
        }
        let of = if self.type_of(e) == Type::U64 { "_u" } else { "" };
        format!("saanru_shift{}({}, \"{}\", {})", of, code, self.cur_fn, span.code())
    }

    fn binary(&mut self, op: BinOp, l: &'a Expr, r: &'a Expr, span: Span, ptr: usize) -> Result<String, String> {
        let lt = self.type_of(l);
        let rt = self.type_of(r);
        let float = lt.is_float() || rt.is_float();

        match op {
            BinOp::And | BinOp::Or => {
                let lc = self.expr(l, Some(&Type::Bool))?;
                let sym = if op == BinOp::And { "&&" } else { "||" };
                // The right operand is only evaluated when the left one does not
                // decide the result. If lowering it needs temporaries, they
                // must live and die inside that conditional evaluation, so the
                // operand becomes a statement expression.
                let rc = self.self_contained(r, &Type::Bool)?;
                Ok(format!("(({}) {} ({}))", lc, sym, rc))
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let sym = match op {
                    BinOp::Eq => "==",
                    BinOp::Ne => "!=",
                    BinOp::Lt => "<",
                    BinOp::Le => "<=",
                    BinOp::Gt => ">",
                    _ => ">=",
                };
                // Comparisons only read their operands: fresh temporaries are dropped.
                let acts = self.acts(l) || self.acts(r);
                if float {
                    let lc = self.borrowed_expr(l, Some(&Type::F64))?;
                    let rc = self.borrowed_expr(r, Some(&Type::F64))?;
                    let lc = self.coerce(lc, &lt, &Type::F64);
                    let rc = self.coerce(rc, &rt, &Type::F64);
                    Ok(format!("((double)({}) {} (double)({}))", lc, sym, rc))
                } else if matches!(lt, Type::Str | Type::String)
                    && matches!(rt, Type::Str | Type::String)
                    && matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
                {
                    let lc = self.read_operand(l, &Type::Str, acts)?;
                    let rc = self.read_operand(r, &Type::Str, acts)?;
                    Ok(format!("(saanru_str_cmp({}, {}) {} 0)", lc, rc, sym))
                } else if matches!(lt, Type::Array(..) | Type::Tuple(..) | Type::Named(..))
                    && matches!(op, BinOp::Eq | BinOp::Ne)
                {
                    let inner = self.eq_fn(&lt)?;
                    let lc = self.read_operand(l, &lt, acts)?;
                    let rc = self.read_operand(r, &lt, acts)?;
                    if op == BinOp::Eq {
                        Ok(format!("{}({}, {})", inner, lc, rc))
                    } else {
                        Ok(format!("(!{}({}, {}))", inner, lc, rc))
                    }
                } else if matches!(lt, Type::Str | Type::String)
                    && matches!(rt, Type::Str | Type::String)
                    && matches!(op, BinOp::Eq | BinOp::Ne)
                {
                    let lc = self.read_operand(l, &Type::Str, acts)?;
                    let rc = self.read_operand(r, &Type::Str, acts)?;
                    let not = if op == BinOp::Eq { "" } else { "!" };
                    Ok(format!("({}saanru_str_eq({}, {}))", not, lc, rc))
                } else {
                    let lc = self.borrowed_expr(l, Some(&Type::I64))?;
                    let rc = self.borrowed_expr(r, Some(&Type::I64))?;
                    if lt == Type::U64 || rt == Type::U64 {
                        if self.never_negative(l) && self.never_negative(r) {
                            return Ok(format!("((uint64_t)({}) {} (uint64_t)({}))", lc, sym, rc));
                        }
                        return Ok(format!("({} {} {})", self.widened(lc, l), sym, self.widened(rc, r)));
                    }
                    Ok(format!("((int64_t)({}) {} (int64_t)({}))", lc, sym, rc))
                }
            }
            _ if op.is_bitwise() => {
                let lc = self.expr(l, Some(&Type::I64))?;
                let rc = self.expr(r, Some(&Type::I64))?;
                let checked = |rc: String| self.shift_amount(rc, r, self.checked.proved_arith.contains(&ptr), ptr, span);
                Ok(match op {
                    BinOp::Shl => format!("((int64_t)((uint64_t)({}) << {}))", lc, checked(rc)),
                    BinOp::Shr => format!("((int64_t)({}) >> {})", lc, checked(rc)),
                    _ => format!("((int64_t)({}) {} (int64_t)({}))", lc, crate::check::op_text(op), rc),
                })
            }
            _ => {
                if float {
                    let lc = self.expr(l, Some(&Type::F64))?;
                    let rc = self.expr(r, Some(&Type::F64))?;
                    let lc = self.coerce(lc, &lt, &Type::F64);
                    let rc = self.coerce(rc, &rt, &Type::F64);
                    if op == BinOp::Rem {
                        return Ok(format!("fmod((double)({}), (double)({}))", lc, rc));
                    }
                    let sym = crate::check::op_text(op);
                    Ok(format!("((double)({}) {} (double)({}))", lc, sym, rc))
                } else if lt == Type::U64 || rt == Type::U64 {
                    // Only an `i64` has room for the result with a signed number.
                    let lc = self.expr(l, Some(&Type::I64))?;
                    let rc = self.expr(r, Some(&Type::I64))?;
                    let (lc, rc) = (self.widened(lc, l), self.widened(rc, r));
                    Ok(format!("saanru_mix_i({}, '{}', {}, \"{}\", {})", lc, crate::check::op_text(op), rc, self.cur_fn, span.code()))
                } else {
                    // The range analysis proved this cannot overflow.
                    if self.checked.proved_arith.contains(&ptr) {
                        let sym = match op {
                            BinOp::Add => "+",
                            BinOp::Sub => "-",
                            BinOp::Mul => "*",
                            BinOp::Div => "/",
                            _ => "%",
                        };
                        let lc = self.expr(l, Some(&Type::I64))?;
                        let rc = self.expr(r, Some(&Type::I64))?;
                        // The sum of all is in range, but that of a part need not be.
                        if matches!(&l.kind, ExprKind::Var(n) if self.shared_sums.contains_key(n)) {
                            return Ok(self.elided(ptr, "arithmetic", format!("((int64_t)((uint64_t)({}) {} (uint64_t)({})))", lc, sym, rc)));
                        }
                        return Ok(self.elided(ptr, "arithmetic", format!("((int64_t)({}) {} (int64_t)({}))", lc, sym, rc)));
                    }
                    let operand_ty = Type::I64;
                    let lc = self.expr(l, Some(&operand_ty))?;
                    let rc = self.expr(r, Some(&operand_ty))?;
                    let lc = self.coerce(lc, &lt, &operand_ty);
                    let rc = self.coerce(rc, &rt, &operand_ty);
                    let name = match op {
                        BinOp::Add => "add",
                        BinOp::Sub => "sub",
                        BinOp::Mul => "mul",
                        BinOp::Div => "div",
                        _ => "rem",
                    };
                    let f = self.cur_fn.clone();
                    Ok(format!("saanru_{}_i({}, {}, \"{}\", {})", name, lc, rc, f, span.code()))
                }
            }
        }
    }

    fn call(&mut self, e: &'a Expr, name: &str, args: &'a [Expr], span: Span) -> Result<String, String> {
        if let Some((lang, what)) = Lang::of(name) {
            return self.object_op(e, lang, what, args);
        }
        if let ([Expr { kind: ExprKind::Closure(work), .. }], true) = (args, crate::check::port::is_on_thread(name)) {
            self.for_threads.insert(work as *const ClosureExpr as usize);
        }
        // For an index: that it is inside is proved.
        let inside = self.checked.proved_bounds.contains(&(e as *const Expr as usize));
        if let Some((enum_name, variant, payload)) = self.variants.get(name).cloned() {
            let ename = mangle(&enum_name);
            let vname = mangle(&variant);
            let mut parts = Vec::new();
            for (j, a) in args.iter().enumerate() {
                let pt = payload.get(j).cloned().unwrap_or(Type::Never);
                let mut c = self.owned_expr(a, &pt)?;
                if self.is_boxed(&enum_name, &variant, j) {
                    c = format!("{}({})", self.box_fn("new", &pt)?, c);
                }
                parts.push(format!(".f{} = {}", j, c));
            }
            if parts.is_empty() {
                return Ok(format!("(saanru_s_{}){{ .tag = saanru_tag_{}_{} }}", ename, ename, vname));
            }
            return Ok(format!(
                "(saanru_s_{}){{ .tag = saanru_tag_{}_{}, .u.{} = {{ {} }} }}",
                ename,
                ename,
                vname,
                vname,
                parts.join(", ")
            ));
        }
        if self.externs.contains_key(name) {
            let sig = self.checked.fns.get(name).cloned().ok_or_else(|| format!("unknown extern `{}`", name))?;
            let mut parts = Vec::new();
            for (i, a) in args.iter().enumerate() {
                let pt = sig.params.get(i).cloned().unwrap_or(Type::Never);
                parts.push(self.abi_arg(&pt, a)?);
            }
            let symbol = self.externs.get(name).cloned().unwrap_or_else(|| name.to_string());
            let call = format!("{}({})", symbol, parts.join(", "));
            return Ok(match &sig.ret {
                Type::Named(n) if self.checked.opaque.contains_key(n) => format!("{}({})", self.taken_fn(n), call),
                _ => call,
            });
        }
        // A local of function type is called through its value.
        if let Some(t @ Type::Fn(_, _)) = self.local_ty(name) {
            return self.indirect_call(format!("v_{}", name), &t, args, span);
        }
        match name {
            "print" | "println" => {
                if args.is_empty() {
                    return Ok(if name == "println" { "(saanru_out(\"\\n\", 1), (saanru_unit)0)".to_string() } else { "(saanru_unit)0".to_string() });
                }
                let mut parts = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    let at = self.type_of(a);
                    let c = self.borrowed_expr(a, Some(&at))?;
                    if i > 0 {
                        parts.push("saanru_out(\" \", 1)".to_string());
                    }
                    let last = i + 1 == args.len();
                    let code = self.print_code(&at, &c, name == "println" && last)?;
                    parts.push(if last { code } else { format!("(void){}", code) });
                }
                Ok(format!("({})", parts.join(", ")))
            }
            "len" => {
                let at = self.type_of(&args[0]);
                match &at {
                    Type::Array(_, n) if self.acts(&args[0]) || self.may_stop(&args[0]) => {
                        let c = self.borrowed_expr(&args[0], Some(&at))?;
                        Ok(format!("((void)({}), INT64_C({}))", c, n))
                    }
                    Type::Array(_, n) => Ok(format!("INT64_C({})", n)),
                    Type::Str | Type::String => {
                        let c = self.borrowed_expr(&args[0], Some(&at))?;
                        Ok(format!("((int64_t)({}).len)", c))
                    }
                    t if self.indexable_elem_of(t).is_some() => {
                        let c = self.borrowed_expr(&args[0], Some(&at))?;
                        Ok(format!("((int64_t)({}).v_len)", c))
                    }
                    other => Err(format!("len on `{}` (line {})", other, span.line)),
                }
            }
            "buffer_filled" => {
                let n = self.expr(&args[0], Some(&Type::I64))?;
                let mut elem = self.type_of(&args[1]);
                if elem == Type::IntLit {
                    elem = Type::I64;
                }
                let seed = self.owned_expr(&args[1], &elem)?;
                let m = self.buffer_helpers(&elem);
                let n = if inside { self.elided(e as *const Expr as usize, "bounds", n) } else { self.room(e, n)? };
                Ok(format!("saanru_buf_filled_{}({}, {})", m, n, seed))
            }
            "buffer_grow" => {
                let bt = self.type_of(e);
                let elem = self.buffer_elem_of(&bt).ok_or_else(|| "buffer_grow expects a Buffer".to_string())?;
                let m = self.buffer_helpers(&elem);
                let b = self.owned_expr(&args[0], &bt)?;
                let n = self.expr(&args[1], Some(&Type::I64))?;
                if self.checked.vacant.contains_key(&(e as *const Expr as usize)) {
                    return Ok(format!("saanru_buf_grown_{}({}, {})", m, b, self.room(e, n)?));
                }
                let x = self.owned_expr(&args[2], &elem)?;
                Ok(format!("saanru_buf_grown_with_{}({}, {}, {})", m, b, self.room(e, n)?, x))
            }
            "buffer_len" => {
                let bt = self.type_of(&args[0]);
                let elem = self.buffer_elem_of(&bt).ok_or_else(|| "buffer_len expects a Buffer".to_string())?;
                let m = self.buffer_helpers(&elem);
                let code = self.read_buffer(&args[0], &bt)?;
                Ok(format!("saanru_buf_len_{}({})", m, code))
            }
            "buffer_get" => {
                let bt = self.type_of(&args[0]);
                let elem = self.buffer_elem_of(&bt).ok_or_else(|| "buffer_get expects a Buffer".to_string())?;
                let m = self.buffer_helpers(&elem);
                let code = self.read_buffer(&args[0], &bt)?;
                let code = self.kept_buffer(&args[0], &elem, code)?;
                let i = self.expr(&args[1], Some(&Type::I64))?;
                if inside {
                    return Ok(self.elided(e as *const Expr as usize, "bounds", format!("saanru_buf_read_{}({}, {})", m, code, i)));
                }
                let f = self.cur_fn.clone();
                Ok(format!("saanru_buf_get_{}({}, {}, \"{}\", {})", m, code, i, f, span.code()))
            }
            "buffer_set" => {
                let bt = self.type_of(&args[0]);
                let elem = self.buffer_elem_of(&bt).ok_or_else(|| "buffer_set expects a Buffer".to_string())?;
                let m = self.buffer_helpers(&elem);
                let place = match &args[0].kind {
                    ExprKind::Borrow(place, _) => self.lvalue(place)?,
                    _ => self.lvalue(&args[0])?,
                };
                let place = self.kept_buffer(&args[0], &elem, place)?;
                let i = self.expr(&args[1], Some(&Type::I64))?;
                let v = self.owned_expr(&args[2], &elem)?;
                if inside {
                    return Ok(self.elided(e as *const Expr as usize, "bounds", format!("saanru_buf_write_{}((saanru_buf_{}*)&{}, {}, {})", m, m, place, i, v)));
                }
                let f = self.cur_fn.clone();
                Ok(format!("saanru_buf_set_{}((saanru_buf_{}*)&{}, {}, {}, \"{}\", {})", m, m, place, i, v, f, span.code()))
            }
            "cstr_from" => {
                Ok(format!("saanru_cstring_of({})", self.borrowed_str_expr(&args[0])?))
            }
            "cstr_from_string" => {
                let c = self.borrowed_expr(&args[0], Some(&Type::String))?;
                Ok(format!("saanru_cstring_of(saanru_string_lent({}))", c))
            }
            "spawn" => {
                let ft = Type::Fn(Vec::new(), Box::new(Type::Unit));
                let helper = self.spawn_helper(&ft)?;
                let (c, lends) = match &args[0].kind {
                    ExprKind::Closure(cl) => {
                        let lends = crate::ast::free_vars(&cl.body, &[]).iter().any(|n| matches!(self.local_ty(n), Some(Type::Ref(..))));
                        (self.closure_expr(cl, true)?, lends)
                    }
                    _ => (self.owned_expr(&args[0], &ft)?, false),
                };
                Ok(format!("{}({}, {})", helper, c, lends))
            }
            "join" | "thread_await" => {
                let c = self.expr(&args[0], Some(&Type::Thread))?;
                Ok(format!("saanru_{}({})", if name == "join" { "thread_join" } else { "thread_await" }, c))
            }
            "task_start" => {
                let ft = Type::Fn(Vec::new(), Box::new(Type::Unit));
                let work = self.owned_expr(&args[0], &ft)?;
                let lends = self.expr(&args[1], Some(&Type::Bool))?;
                let ct = self.reg.ctype(&ft);
                Ok(format!("({{ {ct} __f = {work}; saanru_task_start(__f.f, __f.env, __f.drop, {lends}); }})"))
            }
            "task_attempt" => {
                let ft = Type::Fn(Vec::new(), Box::new(Type::Unit));
                let work = self.owned_expr(&args[0], &ft)?;
                let ct = self.reg.ctype(&ft);
                Ok(format!("({{ {ct} __f = {work}; saanru_task_attempt(__f.f, __f.env, __f.drop); }})"))
            }
            "task_finally" => {
                let ft = Type::Fn(Vec::new(), Box::new(Type::Unit));
                let work = self.borrowed_expr(&args[0], Some(&ft))?;
                let cleanup = self.borrowed_expr(&args[1], Some(&ft))?;
                let ct = self.reg.ctype(&ft);
                Ok(format!("({{ {ct} __w = {work}, __c = {cleanup}; saanru_finally(__w.f, __w.env, __c.f, __c.env); }})"))
            }
            "port_new" | "port_send" | "port_take" => self.port_op(e, name, args),
            "null_ptr" => Ok("((void*)0)".to_string()),
            "buffer_ptr" => {
                let code = match &args[0].kind {
                    ExprKind::Borrow(place, _) => self.lvalue(place)?,
                    _ => self.lvalue(&args[0])?,
                };
                Ok(format!("((void*)(({}).data))", code))
            }
            "ptr_offset" => {
                let p = self.expr(&args[0], Some(&Type::Ptr))?;
                let n = self.expr(&args[1], Some(&Type::I64))?;
                Ok(format!("((void*)((char*)({}) + ({})))", p, n))
            }
            "ptr_read_i64" => {
                let p = self.expr(&args[0], Some(&Type::Ptr))?;
                Ok(format!("(*(int64_t*)({}))", p))
            }
            "ptr_read_ptr" => {
                let p = self.expr(&args[0], Some(&Type::Ptr))?;
                Ok(format!("(*(void**)({}))", p))
            }
            "ptr_read_str" => {
                let p = self.expr(&args[0], Some(&Type::Ptr))?;
                Ok(format!("saanru_ptr_read_str({})", p))
            }
            "ptr_is_null" => {
                let c = self.expr(&args[0], Some(&Type::Ptr))?;
                Ok(format!("(({}) == NULL)", c))
            }
            "stdin_read_all" => Ok(format!("saanru_stdin_read_all(\"{}\", {})", self.cur_fn, span.code())),
            "exec" => {
                let c = self.borrowed_str_expr(&args[0])?;
                Ok(format!("saanru_exec({})", c))
            }
            "exec_status" => {
                let c = self.borrowed_str_expr(&args[0])?;
                Ok(format!("saanru_exec_status({})", c))
            }
            "assert" => {
                let c = self.expr(&args[0], Some(&Type::Bool))?;
                // The message is made only when it is needed, and nothing comes after it.
                self.hoist_stack.push(HoistFrame::default());
                let saved = std::mem::replace(&mut self.hoist_enabled, true);
                let m = self.borrowed_str_expr(&args[1]);
                self.hoist_enabled = saved;
                let frame = self.hoist_stack.pop().unwrap();
                let fail = format!("saanru_assert_fail(\"{}\", {}, {})", self.cur_fn, m?, span.code());
                if frame.decls.is_empty() {
                    return Ok(format!("(({}) || ({}, 0))", c, fail));
                }
                let first: String = frame.decls.iter().map(|t| t.declared() + " ").collect();
                Ok(format!("(({}) || ({{ {}{}; 0; }}))", c, first, fail))
            }
            "process_id" => Ok("((int64_t)getpid())".to_string()),
            "clock_ms" => Ok("saanru_clock_ms()".to_string()),
            "monotonic_ms" => Ok("saanru_monotonic_ms()".to_string()),
            "sleep_ms" => {
                let c = self.expr(&args[0], Some(&Type::I64))?;
                Ok(format!("{}({})", if self.has_tasks { "saanru_task_sleep" } else { "saanru_sleep_ms" }, c))
            }
            "rand_i64" => {
                let lo = self.expr(&args[0], Some(&Type::I64))?;
                let hi = self.expr(&args[1], Some(&Type::I64))?;
                Ok(format!("saanru_rand_i64({}, {})", lo, hi))
            }
            "env" => {
                let c = self.borrowed_expr(&args[0], Some(&Type::Str))?;
                Ok(format!("saanru_env_var({})", c))
            }
            crate::ast::JOIN | crate::ast::ADD => {
                let [first, ..] = args else { return Ok("saanru_string_new()".to_string()) };
                // One that is new already is the whole.
                if args.len() == 1 && matches!(&first.kind, ExprKind::Call(n, _) if n == crate::ast::SHOW) {
                    return self.owned_expr(first, &Type::String);
                }
                let mut parts = Vec::new();
                for a in args {
                    parts.push(self.borrowed_str_expr(a)?);
                }
                Ok(match parts.as_slice() {
                    [one] => format!("saanru_string_of({})", one),
                    all => format!("saanru_join({}, (saanru_str[]){{ {} }})", all.len(), all.join(", ")),
                })
            }
            crate::ast::SHOW => self.shown(e, args),
            "str_new" => Ok("saanru_string_new()".to_string()),
            "str_from" => {
                Ok(format!("saanru_string_of({})", self.borrowed_str_expr(&args[0])?))
            }
            "str_push" => {
                let a = self.owned_expr(&args[0], &Type::String)?;
                let b = self.expr_str(&args[1])?;
                Ok(format!("saanru_string_with({}, {})", a, b))
            }
            "str_concat" => {
                let a = self.owned_expr(&args[0], &Type::String)?;
                let b = self.owned_expr(&args[1], &Type::String)?;
                Ok(format!("saanru_string_concat({}, {})", a, b))
            }
            "str_len" => {
                let a = self.read_text(args, 0)?;
                Ok(format!("((int64_t)({}).len)", a))
            }
            "str_slice" | "str_raw_slice" => {
                let a = self.read_text(args, 0)?;
                let b = self.expr(&args[1], Some(&Type::I64))?;
                let c = self.expr(&args[2], Some(&Type::I64))?;
                let of = if self.views.contains(&(e as *const Expr as usize)) { "saanru_str" } else { "saanru_string" };
                Ok(format!("{}{}({}, {}, {}, \"{}\", {})", of, &name["str".len()..], a, b, c, self.cur_fn, span.code()))
            }
            "str_byte" => {
                let a = self.read_text(args, 0)?;
                let i = self.expr(&args[1], Some(&Type::I64))?;
                if inside {
                    return Ok(self.elided(e as *const Expr as usize, "bounds", format!("saanru_str_read({}, {})", a, i)));
                }
                Ok(format!("saanru_str_byte({}, {}, \"{}\", {})", a, i, self.cur_fn, span.code()))
            }
            "str_bytes" => {
                let a = self.read_text(args, 0)?;
                let ct = self.reg.ctype(&crate::check::bytes_type());
                Ok(format!("({{ saanru_str __s = {a}; ({ct}){{ saanru_bytes_of(__s), __s.len }}; }})"))
            }
            "str_positions" => {
                let a = self.read_text(args, 0)?;
                let b = self.read_text(args, 1)?;
                let from = self.expr(&args[2], Some(&Type::I64))?;
                let to = self.expr(&args[3], Some(&Type::I64))?;
                let ct = self.reg.ctype(&crate::check::positions_type());
                Ok(format!("({{ {ct} __b; __b.data = saanru_positions({a}, {b}, {from}, {to}, &__b.len); __b; }})"))
            }
            "str_valid_up_to" => {
                let a = self.read_text(args, 0)?;
                Ok(format!("({{ saanru_str __s = {a}; saanru_utf8_end((const uint8_t*)__s.ptr, __s.len); }})"))
            }
            "str_from_bytes" => {
                let bt = crate::check::bytes_type();
                let b = self.read_buffer(&args[0], &bt)?;
                let n = self.expr(&args[1], Some(&Type::I64))?;
                let ct = self.reg.ctype(&bt);
                Ok(format!("({{ {ct} __b = {b}; saanru_text_of(__b.data, __b.len, {n}, \"{}\", {}); }})", self.cur_fn, span.code()))
            }
            "str_find" => {
                let a = self.read_text(args, 0)?;
                let b = self.read_text(args, 1)?;
                let from = args.get(2).map_or(Ok("0".to_string()), |n| self.expr(n, Some(&Type::I64)))?;
                Ok(format!("saanru_string_find({}, {}, {})", a, b, from))
            }
            "str_contains" => {
                let a = self.read_text(args, 0)?;
                let b = self.read_text(args, 1)?;
                Ok(format!("(saanru_string_find({}, {}, 0) >= 0)", a, b))
            }
            "hash" => {
                let t = self.type_of(&args[0]);
                let text = matches!(t, Type::Str | Type::String);
                let t = if text { Type::Str } else { t };
                let v = self.read_operand(&args[0], &t, self.acts(&args[0]))?;
                Ok(format!("((int64_t){})", self.hash_code(&t, "0", &v)?))
            }
            "str_eq" => {
                let a = self.read_text(args, 0)?;
                let b = self.read_text(args, 1)?;
                Ok(format!("saanru_str_eq({}, {})", a, b))
            }
            "str_upper" => {
                let a = self.borrowed_expr(&args[0], Some(&Type::Str))?;
                Ok(format!("saanru_string_map({}, 1)", a))
            }
            "str_lower" => {
                let a = self.borrowed_expr(&args[0], Some(&Type::Str))?;
                Ok(format!("saanru_string_map({}, 0)", a))
            }
            "str_trim" => {
                let a = self.borrowed_expr(&args[0], Some(&Type::Str))?;
                let part = if self.views.contains(&(e as *const Expr as usize)) { "saanru_str_trim" } else { "saanru_string_trim" };
                Ok(format!("{}({})", part, a))
            }
            "str_parse_int" => {
                let a = self.borrowed_expr(&args[0], Some(&Type::Str))?;
                let f = self.cur_fn.clone();
                Ok(format!("saanru_string_parse_int({}, \"{}\", {})", a, f, span.code()))
            }
            "str_parse_float" => {
                let a = self.borrowed_expr(&args[0], Some(&Type::Str))?;
                Ok(format!("saanru_parse_float({}, \"{}\", {})", a, self.cur_fn, span.code()))
            }
            "int_to_str" => {
                let a = self.expr(&args[0], Some(&Type::I64))?;
                let kind = if self.type_of(&args[0]) == Type::U64 { "u64" } else { "i64" };
                if self.views.contains(&(e as *const Expr as usize)) {
                    return Ok(format!("saanru_digits_{}((uint64_t[3]){{ 0 }}, {})", kind, a));
                }
                Ok(format!("saanru_string_from_{}({})", kind, a))
            }
            "float_to_str" => {
                let a = self.expr(&args[0], Some(&Type::F64))?;
                let decimals = match args.get(1) {
                    Some(n) => format!("saanru_decimals((int64_t)({}), \"{}\", {})", self.expr(n, Some(&Type::I64))?, self.cur_fn, span.code()),
                    None => "6".to_string(),
                };
                Ok(format!("saanru_string_from_f64((double)({}), {})", a, decimals))
            }
            "float_shortest" => {
                let a = self.expr(&args[0], Some(&Type::F64))?;
                Ok(format!("saanru_string_shortest((double)({}))", a))
            }
            "format" => {
                let tmpl = self.borrowed_str_expr(&args[0])?;
                let arr_ty = self.type_of(&args[1]);
                let arr = self.owned_expr(&args[1], &arr_ty)?;
                let n = match arr_ty {
                    Type::Array(_, n) => n,
                    _ => 0,
                };
                let f = self.cur_fn.clone();
                Ok(format!("saanru_format({}, ({}).data, {}, \"{}\", {})", tmpl, arr, n, f, span.code()))
            }
            "arg_count" => Ok("((int64_t)saanru_argc)".to_string()),
            "arg" => {
                let i = self.expr(&args[0], Some(&Type::I64))?;
                Ok(format!("saanru_arg((int64_t)({}))", i))
            }
            "file_read" => {
                let a = self.borrowed_expr(&args[0], Some(&Type::Str))?;
                let f = self.cur_fn.clone();
                let Some(from) = args.get(1) else { return Ok(format!("saanru_file_read({}, \"{}\", {})", a, f, span.code())) };
                let from = self.expr(from, Some(&Type::I64))?;
                let size = args.get(2).map_or(Ok("INT64_MAX".to_string()), |n| self.expr(n, Some(&Type::I64)))?;
                let end = args.get(3).map_or(Ok("(saanru_str){ \"\\n\", 1 }".to_string()), |s| self.borrowed_expr(s, Some(&Type::Str)))?;
                Ok(format!("saanru_file_part({}, {}, {}, {}, \"{}\", {})", a, from, size, end, f, span.code()))
            }
            "file_write" => {
                let a = self.borrowed_expr(&args[0], Some(&Type::Str))?;
                let b = self.borrowed_expr(&args[1], Some(&Type::Str))?;
                Ok(format!("saanru_file_write({}, {})", a, b))
            }
            "list_dir" => {
                let a = self.borrowed_str_expr(&args[0])?;
                Ok(format!("saanru_list_dir({})", a))
            }
            "remove_file" => {
                let a = self.borrowed_str_expr(&args[0])?;
                Ok(format!("saanru_remove_file({})", a))
            }
            "file_size" => {
                let a = self.borrowed_expr(&args[0], Some(&Type::Str))?;
                Ok(format!("saanru_file_size({})", a))
            }
            "is_file" => {
                let a = self.borrowed_expr(&args[0], Some(&Type::Str))?;
                Ok(format!("saanru_is_file({})", a))
            }
            "is_dir" => {
                let a = self.borrowed_expr(&args[0], Some(&Type::Str))?;
                Ok(format!("saanru_is_dir({})", a))
            }
            "create_dir" => {
                let a = self.borrowed_str_expr(&args[0])?;
                Ok(format!("saanru_create_dir({})", a))
            }
            "file_append" => {
                let a = self.borrowed_str_expr(&args[0])?;
                let b = self.borrowed_expr(&args[1], Some(&Type::Str))?;
                Ok(format!("saanru_file_append({}, {})", a, b))
            }
            "file_exists" => {
                let a = self.borrowed_expr(&args[0], Some(&Type::Str))?;
                Ok(format!("saanru_file_exists({})", a))
            }
            "read_line" => Ok(format!("saanru_read_line(\"{}\", {})", self.cur_fn, span.code())),
            "sqrt" | "floor" | "sin" | "cos" => {
                let c = self.expr(&args[0], Some(&Type::F64))?;
                let at = self.type_of(&args[0]);
                let c = self.coerce(c, &at, &Type::F64);
                Ok(format!("{}((double)({}))", name, c))
            }
            "pow" => {
                let a = self.expr(&args[0], Some(&Type::F64))?;
                let at = self.type_of(&args[0]);
                let a = self.coerce(a, &at, &Type::F64);
                let b = self.expr(&args[1], Some(&Type::F64))?;
                let bt = self.type_of(&args[1]);
                let b = self.coerce(b, &bt, &Type::F64);
                Ok(format!("pow((double)({}), (double)({}))", a, b))
            }
            "abs" => {
                let at = self.type_of(&args[0]);
                let c = self.expr(&args[0], Some(&at))?;
                if at == Type::U64 {
                    Ok(c)
                } else if at.is_integer() {
                    Ok(format!("saanru_abs_i({}, \"{}\", {})", c, self.cur_fn, span.code()))
                } else {
                    Ok(format!("fabs({})", c))
                }
            }
            "min" | "max" => {
                let at = self.type_of(&args[0]);
                let bt = self.type_of(&args[1]);
                let common = match crate::check::join(&at, &bt) {
                    t if t.is_float() => Type::F64,
                    Type::U64 => Type::U64,
                    _ => Type::I64,
                };
                let a = self.expr(&args[0], Some(&common))?;
                let a = self.coerce(a, &at, &common);
                let b = self.expr(&args[1], Some(&common))?;
                let b = self.coerce(b, &bt, &common);
                let suffix = match common {
                    Type::F64 => "d",
                    Type::U64 => "u",
                    _ => "i",
                };
                Ok(format!("saanru_{}_{}({}, {})", name, suffix, a, b))
            }
            _ => {
                let sig = self.checked.fns.get(name).cloned().ok_or_else(|| format!("unknown function `{}`", name))?;
                let mut parts = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    let pt = sig.params.get(i).cloned().unwrap_or(Type::Never);
                    if let Some(code) = self.ref_arg_code(&pt, a)? {
                        parts.push(code);
                        continue;
                    }
                    if pt == Type::Str && self.is_lent_text(a) {
                        parts.push(format!("saanru_text(&{})", self.lvalue(a)?));
                        continue;
                    }
                    parts.push(self.owned_expr(a, &pt)?);
                }
                let callee = match self.externs.get(name) {
                    Some(symbol) => format!("{}(", symbol),
                    None => self.callee(name),
                };
                Ok(format!("{}{})", callee, parts.join(", ")))
            }
        }
    }

    /// A closure becomes a top-level C function plus a heap-allocated
    /// environment holding the captured values.
    fn buffer_elem_of(&self, t: &Type) -> Option<Type> {
        match t {
            Type::App(name, args) if name == "Buffer" && args.len() == 1 => Some(args[0].clone()),
            Type::Ref(inner, _) => self.buffer_elem_of(inner),
            _ => None,
        }
    }

    /// The end of the names of the functions that look at an index of a `bt`, a `Vec`. `saanru_at`
    /// gives the element, and `saanru_in` the index.
    fn vec_helper(&mut self, bt: &Type, span: Span) -> Result<String, String> {
        let elem = self.indexable_elem_of(bt).ok_or_else(|| format!("cannot index `{}` (line {})", bt, span.line))?;
        let (vc, ec) = (self.reg.ctype(bt), self.reg.stored_ctype(&elem));
        let helper = format!("_{}", mangle(&bt.to_string()));
        if self.emitted_call_helpers.insert(format!("saanru_at{helper}")) {
            let has_len = matches!(&bt, Type::Named(n) if self.checked.structs.get(n).is_some_and(|fs| fs.iter().any(|(f, t)| f == "len" && t.is_integer())));
            let len = if has_len { "v->v_len < v->v_buf.len ? v->v_len : v->v_buf.len" } else { "v->v_buf.len" };
            let _ = writeln!(self.closures, "static inline int64_t saanru_in{helper}(const {vc}* v, int64_t i, const char* fn, int line) {{");
            let _ = writeln!(self.closures, "    int64_t n = {len};");
            self.closures.push_str("    if (!saanru_in(i, n)) saanru_outside(\"index %lld out of bounds for Vec of length %lld\", i, n, fn, line);\n    return i;\n}\n");
            let _ = writeln!(self.closures, "static inline {ec}* saanru_at{helper}(const {vc}* v, int64_t i, const char* fn, int line) {{ return &v->v_buf.data[saanru_in{helper}(v, i, fn, line)]; }}");
        }
        Ok(helper)
    }

    /// The element `base[idx]` of a `Vec`, as a C place. Only the elements up to
    /// its length exist; the rest of the buffer holds fillers.
    fn vec_slot(&mut self, base: &'a Expr, idx: &'a Expr, span: Span) -> Result<String, String> {
        let helper = self.vec_helper(&self.type_of(base), span)?;
        let base_code = self.place_code(base)?;
        let it = self.index_code(idx, span)?;
        Ok(format!("(*saanru_at{}(&({}), (int64_t)({}), \"{}\", {}))", helper, base_code, it, self.cur_fn, span.code()))
    }

    /// Per-element-type heap buffer helpers, emitted once.
    fn buffer_helpers(&mut self, elem: &Type) -> String {
        let m = mangle(&elem.to_string());
        if !self.emitted_buffer_helpers.insert(m.clone()) {
            return m;
        }
        let ec = self.reg.ctype(elem);
        let sc = self.reg.stored_ctype(elem);
        let bt = self.reg.ctype(&Type::App("Buffer".to_string(), vec![elem.clone()]));
        let clone = self.clone_fn(elem).unwrap_or(None);
        let drop = self.drop_fn(elem).unwrap_or(None);
        let mut code = String::new();

        // Construction: the seed is owned by this function (callers clone at
        // the call site) and every element gets its own reference.
        let _ = writeln!(code, "static {} saanru_buf_filled_{}(int64_t n, {} seed) {{", bt, m, ec);
        let _ = writeln!(code, "    {} b;", bt);
        code.push_str("    b.len = n;\n");
        if elem.is_integer() || *elem == Type::Bool {
            let _ = writeln!(code, "    if (n > 0 && seed == 0) {{ b.data = ({}*)saanru_hdr_zeros((int64_t)sizeof({}) * n); return b; }}", sc, sc);
        }
        let _ = writeln!(
            code,
            "    b.data = n > 0 ? ({}*)saanru_hdr_alloc((int64_t)sizeof({}) * n) : NULL;",
            sc, sc
        );
        if let Some(cl) = &clone {
            let _ = writeln!(code, "    for (int64_t i = 0; i < n; i++) b.data[i] = {}(seed);", cl);
            let _ = writeln!(code, "    {}(&seed);", drop.as_ref().unwrap());
        } else {
            code.push_str("    for (int64_t i = 0; i < n; i++) b.data[i] = seed;\n");
        }
        code.push_str("    return b;\n}\n");

        // The same elements in a storage of its own, with room for `n`. If nobody else has
        // them they move there. What the new places hold is only zeros, or copies of `x`.
        let _ = writeln!(code, "__attribute__((noinline)) static {bt} saanru_buf_grown_{m}({bt} b, int64_t n) {{");
        let _ = writeln!(code, "    int64_t size = (int64_t)sizeof({sc});\n    if (n < b.len) n = b.len;\n    {bt} to = {{ NULL, n }};\n    if (n == 0) return to;");
        let _ = writeln!(code, "    if (!b.data) {{ to.data = ({sc}*)saanru_hdr_zeros(n * size); return to; }}\n    saanru_hdr* h = (saanru_hdr*)b.data - 1;\n    if (!SAANRU_RC_ALONE(h)) {{\n        to.data = ({sc}*)saanru_hdr_alloc(n * size);");
        match &clone {
            Some(cl) => {
                let _ = writeln!(code, "        for (int64_t i = 0; i < b.len; i++) to.data[i] = {cl}(b.data[i]);");
            }
            None => code.push_str("        saanru_copy(to.data, b.data, (size_t)(b.len * size));\n"),
        }
        let buffer_drop = self.drop_fn(&Type::App("Buffer".to_string(), vec![elem.clone()])).unwrap_or(None).unwrap_or_default();
        let _ = writeln!(code, "        {}(&({bt}){{ b.data, b.len }});", buffer_drop);
        let _ = writeln!(code, "    }} else {{\n        h = (saanru_hdr*)saanru_grown(h, sizeof *h + (size_t)(b.len * size), saanru_block_size(n * size));\n        if (!h) saanru_no_memory();\n        to.data = ({sc}*)(h + 1);\n    }}");
        code.push_str("    saanru_zero((char*)(to.data + b.len), (size_t)((n - b.len) * size));\n    return to;\n}\n");
        let _ = writeln!(code, "static {bt} saanru_buf_grown_with_{m}({bt} b, int64_t n, {ec} x) {{\n    {bt} to = saanru_buf_grown_{m}(b, n);");
        match (&clone, &drop) {
            (Some(cl), Some(d)) => {
                let _ = writeln!(code, "    for (int64_t i = b.len; i < to.len; i++) to.data[i] = {cl}(x);\n    {d}(&x);");
            }
            _ => code.push_str("    for (int64_t i = b.len; i < to.len; i++) to.data[i] = x;\n"),
        }
        code.push_str("    return to;\n}\n");

        let _ = writeln!(code, "static int64_t saanru_buf_len_{}({} b) {{ return b.len; }}", m, bt);

        // Reading an element returns an owned value.
        let clone = clone.unwrap_or_default();
        let _ = writeln!(code, "static inline {} saanru_buf_read_{}({} b, int64_t i) {{ return {}(b.data[i]); }}", ec, m, bt, clone);
        let _ = writeln!(code, "static inline {} saanru_buf_get_{}({} b, int64_t i, const char* fn, int line) {{", ec, m, bt);
        code.push_str("    if (!saanru_in(i, b.len)) saanru_outside(\"index %lld out of bounds for buffer of length %lld\", i, b.len, fn, line);\n");
        let _ = writeln!(code, "    return saanru_buf_read_{}(b, i);\n}}", m);

        // Writing an element takes ownership of `v` and releases the old one.
        let _ = writeln!(code, "static inline void saanru_buf_write_{}({}* b, int64_t i, {} v) {{", m, bt, ec);
        match &drop {
            // Mostly there was none, as in a `Vec` that grows.
            Some(_) if *elem == Type::String => code.push_str("    saanru_string old = b->data[i];\n    b->data[i] = v;\n    if (old.ptr) saanru_string_drop(old);\n}\n"),
            Some(d) => { let _ = writeln!(code, "    {}(&b->data[i]);\n    b->data[i] = v;\n}}", d); }
            None => code.push_str("    b->data[i] = v;\n}\n"),
        }
        let _ = writeln!(code, "static inline void saanru_buf_set_{}({}* b, int64_t i, {} v, const char* fn, int line) {{", m, bt, ec);
        // Nobody else would give `v` back.
        let undo = drop.as_ref().filter(|_| self.unwinds).map_or(String::new(), |d| format!("{ec} x = v; {d}(&x); "));
        let _ = writeln!(code, "    if (!saanru_in(i, b->len)) {{ {undo}saanru_outside(\"index %lld out of bounds for buffer of length %lld\", i, b->len, fn, line); }}");
        let _ = writeln!(code, "    saanru_buf_write_{}(b, i, v);\n}}", m);
        self.closures.push_str(&code);
        m
    }

    /// Converts a Saanru argument into what the C ABI expects.
    fn abi_arg(&mut self, pt: &Type, a: &'a Expr) -> Result<String, String> {
        if let Some(port) = self.port_arg(pt, a)? {
            return Ok(port);
        }
        match pt {
            Type::CStr => {
                let c = self.borrowed_expr(a, Some(&Type::CStr))?;
                Ok(format!("({}).ptr", c))
            }
            Type::Ref(inner, _) if matches!(**inner, Type::Ptr) => match &a.kind {
                ExprKind::Borrow(place, _) => {
                    let place = self.lvalue(place)?;
                    Ok(format!("(&{})", place))
                }
                _ => self.expr(a, Some(pt)),
            },
            Type::Ref(inner, mutable) if matches!(&**inner, Type::Named(n) if self.checked.opaque.contains_key(n)) => {
                let value = match &a.kind {
                    ExprKind::Borrow(place, true) => self.lvalue(place)?,
                    // Out of a `Vec` it is counted, so that it stays while C has it.
                    ExprKind::Borrow(value, false) => self.borrowed_expr(value, Some(inner))?,
                    _ => self.expr(a, Some(pt))?,
                };
                Ok(format!("{}({}).p", if *mutable { "&" } else { "" }, value))
            }
            Type::Str => self.expr_str(a),
            Type::Ref(inner, true) if **inner == Type::String => match self.ref_arg_code(pt, a)? {
                Some(code) => Ok(code),
                None => self.expr(a, Some(pt)),
            },
            Type::Ptr => self.expr(a, Some(&Type::Ptr)),
            Type::Fn(params, ret) => {
                let ft = pt.clone();
                let helper = self.call_helper(&ft)?;
                let id = self.callback_counter;
                self.callback_counter += 1;
                let sig_c = self.reg.ctype(&ft);
                let slot = format!("saanru_cb_slot_{}", id);
                let tramp = format!("saanru_cb_{}", id);
                let abi_ret = abi_ctype(ret);
                let abi_params: Vec<String> =
                    params.iter().enumerate().map(|(i, t)| format!("{} a{}", abi_ctype(t), i)).collect();
                let call_args: Vec<String> = (0..params.len()).map(|i| format!("a{}", i)).collect();
                if self.callback_counter == 1 {
                    self.closures.push_str(CALLBACKS);
                }
                let mut code = format!("static SAANRU_CB_SLOT {} {};\n", sig_c, slot);
                // Its values are counted, and its tasks have their turns, as if no other thread had them.
                let away = format!("if (!SAANRU_CB_HERE({slot})) saanru_fail(\"unsupported\", \"{}\", {}, {});", self.cur_fn, c_string(CALLED_AWAY), a.span.code());
                if **ret == Type::Unit {
                    let _ = writeln!(
                        code,
                        "static void {}({}) {{ {away} (void){}({}, {}); }}",
                        tramp,
                        abi_params.join(", "),
                        helper,
                        slot,
                        call_args.join(", ")
                    );
                } else {
                    let _ = writeln!(
                        code,
                        "static {} {}({}) {{ {away} return ({}){}({}, {}); }}",
                        abi_ret,
                        tramp,
                        abi_params.join(", "),
                        abi_ctype(ret),
                        helper,
                        slot,
                        call_args.join(", ")
                    );
                }
                self.closures.push_str(&code);
                // A temporary closure is dropped at the end of the statement
                // (after the synchronous C call); a variable stays owned by it.
let closure_code = self.borrowed_expr(a, Some(&ft))?;
                Ok(format!("({} = {}, SAANRU_CB_GIVEN(), {})", slot, closure_code, tramp))
            }
            _ => {
                let at = self.type_of(a);
                let c = self.expr(a, Some(pt))?;
                Ok(self.coerce(c, &at, pt))
            }
        }
    }

    /// The receiver of a `String` method called on a `str` value: a temporary
    /// `saanru_string` over the borrowed bytes.
    /// `String`
    /// methods take `&self` and only read through it; the buffer stays owned by
    /// the original value.
    fn str_receiver_view(&mut self, base: &'a Expr) -> Result<String, String> {
        let code = self.expr_str(base)?;
        if let Some(name) = self.hoist(&Type::Str, code.clone()) {
            return Ok(format!("(&(saanru_string){{ (char*){0}.ptr, {0}.len }})", name));
        }
        Ok(format!("(&(saanru_string){{ (char*)({0}).ptr, ({0}).len }})", code))
    }

    /// The same for what looks at the bytes: they are where a `Vec<u8>` has them.
    fn bytes_view(&mut self, e: &'a Expr) -> Result<String, String> {
        let e = if let ExprKind::Borrow(x, _) = &e.kind { x } else { e };
        let code = self.expr_str(e)?;
        let name = self.hoist(&Type::Str, code).ok_or("internal: text is lent outside of a statement")?;
        let ct = self.reg.ctype(&Type::Named(crate::check::BYTES.to_string()));
        Ok(format!("(&({ct}){{ .v_buf = {{ (uint8_t*){name}.ptr, {name}.len }}, .v_len = {name}.len, .v_cap = {name}.len }})"))
    }

    fn expr_str(&mut self, e: &'a Expr) -> Result<String, String> {
        self.borrowed_expr(e, Some(&Type::Str))
    }

    /// Calls a trait method on a `dyn Trait` value: a switch over the tag
    /// dispatches to each impl's method.
    fn dyn_method_call(
        &mut self,
        base: &'a Expr,
        bt: &Type,
        trait_name: &str,
        method: &str,
        args: &'a [Expr],
        span: Span,
    ) -> Result<String, String> {
        let sigs = self.checked.traits.get(trait_name).cloned().unwrap_or_default();
        let sig = sigs
            .iter()
            .find(|m| m.name == method)
            .cloned()
            .ok_or_else(|| format!("trait `{}` has no method `{}`", trait_name, method))?;
        let impls = self.dyn_impls.get(trait_name).cloned().unwrap_or_default();
        let dyn_c = self.reg.ctype(bt);
        let helper = format!("saanru_vcall_{}_{}", mangle(trait_name), mangle(method));

        if self.emitted_vcalls.insert(helper.clone()) {
            let ret_c = self.reg.ctype(&sig.ret);
            let self_const = matches!(sig.self_mut, Some(false));
            let mut params_c = vec![format!("{}{}* self", if self_const { "const " } else { "" }, dyn_c)];
            for (i, t) in sig.params.iter().enumerate() {
                params_c.push(format!("{} a{}", self.reg.ctype(t), i));
            }
            let arg_names: Vec<String> = (0..sig.params.len()).map(|i| format!("a{}", i)).collect();
            let mut code = format!("static {} {}({}) {{\n", ret_c, helper, params_c.join(", "));
            code.push_str("    switch (self->tag) {\n");
            for (i, ty_name) in impls.iter().enumerate() {
                let callee = format!("{}::{}", ty_name, method);
                if !self.checked.fns.contains_key(&callee) {
                    continue;
                }
                let callee_c = self.fn_c(&callee);
                let ty = type_from_name(ty_name);
                let recv = match sig.self_mut {
                    Some(_) => format!("(&self->u.f{})", i),
                    None => match self.clone_fn(&ty)? {
                        Some(cl) => format!("{}(self->u.f{})", cl, i),
                        None => format!("self->u.f{}", i),
                    },
                };
                let mut call_args = vec![recv];
                call_args.extend(arg_names.iter().cloned());
                let _ = writeln!(code, "    case {}: return {}({});", i, callee_c, call_args.join(", "));
            }
            code.push_str("    }\n");
            let zero = self.zero_value(&sig.ret);
            let _ = writeln!(code, "    return {};", zero);
            code.push_str("}\n");
            self.closures.push_str(&code);
        }

        let is_place = matches!(base.kind, ExprKind::Var(_) | ExprKind::Index(..) | ExprKind::Field(..));
        if is_place {
            let mut parts = vec![self.lend(base, sig.self_mut == Some(true))?];
            for (i, a) in args.iter().enumerate() {
                let pt = sig.params.get(i).cloned().unwrap_or(Type::Never);
                let code = match self.ref_arg_code(&pt, a)? {
                    Some(c) => c,
                    None => self.owned_expr(a, &pt)?,
                };
                parts.push(code);
            }
            return Ok(format!("{}({})", helper, parts.join(", ")));
        }

        // A temporary receiver: call a by-value wrapper that takes ownership.
        let wrap = format!("{}_v", helper);
        if self.emitted_vcalls.insert(wrap.clone()) {
            let ret_c = self.reg.ctype(&sig.ret);
            let (own, entry) = self.parameter(bt, "self")?;
            let mut wparams = vec![own];
            for (i, t) in sig.params.iter().enumerate() {
                wparams.push(format!("{} a{}", self.reg.ctype(t), i));
            }
            let arg_names: Vec<String> = (0..sig.params.len()).map(|i| format!("a{}", i)).collect();
            let extra = if arg_names.is_empty() {
                String::new()
            } else {
                format!(", {}", arg_names.join(", "))
            };
            let mut code = format!("static {} {}({}) {{\n{}", ret_c, wrap, wparams.join(", "), entry);
            let _ = writeln!(code, "    {} __r{} = {}(&self{});", ret_c, self.owner(&sig.ret)?, helper, extra);
            if let Some(d) = self.drop_of(bt, "self")? {
                let _ = writeln!(code, "    {}", d);
            }
            let _ = writeln!(code, "    return {};\n}}", self.handed(&sig.ret, "__r"));
            self.closures.push_str(&code);
        }
        let receiver = self.owned_expr(base, bt)?;
        let mut tail = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let pt = sig.params.get(i).cloned().unwrap_or(Type::Never);
            let code = match self.ref_arg_code(&pt, a)? {
                Some(c) => c,
                None => self.owned_expr(a, &pt)?,
            };
            tail.push(code);
        }
        let mut call_parts = vec![receiver];
        call_parts.extend(tail);
        let _ = span;
        Ok(format!("{}({})", wrap, call_parts.join(", ")))
    }

    /// Whether `e` is inside an element of a `Vec`.
    fn in_vec(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Index(b, _) => self.checked.vec_reads.contains(&(e as *const Expr as usize)) || self.in_vec(b),
            ExprKind::Field(b, _) => self.in_vec(b),
            _ => false,
        }
    }

    /// Whether a value of type `t` could lead to a `Buffer` of one of `elems`.
    fn reaches(&self, t: &Type, elems: &[Type], seen: &mut Vec<String>) -> bool {
        match t {
            Type::App(n, args) if n == "Buffer" => args.iter().any(|a| elems.contains(a) || self.reaches(a, elems, seen)),
            // What is captured or behind a trait is unknown.
            Type::App(..) | Type::Fn(..) | Type::Dyn(_) => true,
            Type::Array(el, _) | Type::Ref(el, _) => self.reaches(el, elems, seen),
            Type::Tuple(items) => items.iter().any(|t| self.reaches(t, elems, seen)),
            Type::Named(n) => {
                if seen.contains(n) {
                    return false;
                }
                seen.push(n.clone());
                match self.enums.get(n) {
                    Some(vs) => vs.iter().any(|(_, p)| p.iter().any(|t| self.reaches(t, elems, seen))),
                    None => self.checked.structs.get(n).is_some_and(|fs| fs.iter().any(|(_, t)| self.reaches(t, elems, seen))),
                }
            }
            _ => false,
        }
    }

    /// Finds the places inside a `Vec` that the call `e` lends but whose storage
    /// something else in the call may reach. Copies of a `Vec` share storage, so
    /// the callee could free the element while it holds a pointer to it.
    fn mark_lent_copies(&mut self, e: &'a Expr) {
        let (parts, unknown): (Vec<&Expr>, bool) = match &e.kind {
            ExprKind::Call(name, args) => (args.iter().collect(), self.local_ty(name).is_some()),
            ExprKind::CallValue(_, args) => (args.iter().collect(), true),
            ExprKind::MethodCall(base, _, args) => (std::iter::once(&**base).chain(args).collect(), false),
            _ => return,
        };
        for (i, part) in parts.iter().enumerate() {
            let place = match &part.kind {
                ExprKind::Borrow(x, _) => x,
                _ => *part,
            };
            if !self.in_vec(place) {
                continue;
            }
            let mut elems = Vec::new();
            let mut at = place;
            while let ExprKind::Index(b, _) | ExprKind::Field(b, _) = &at.kind {
                if self.checked.vec_reads.contains(&(at as *const Expr as usize)) {
                    elems.push(self.type_of(at));
                }
                at = b;
            }
            // A reference is to a whole `int64_t`, which a packed element is not.
            let is_packed = matches!(place.kind, ExprKind::Index(..)) && packed(&self.type_of(place)).is_some();
            let shared = unknown
                || is_packed
                || self.reaches(&self.type_of(place), &elems, &mut Vec::new())
                || parts.iter().enumerate().any(|(j, other)| {
                    i != j && (self.acts(other) || self.reaches(&self.type_of(other), &elems, &mut Vec::new()))
                });
            let key = place as *const Expr as usize;
            if shared {
                self.lent_copies.insert(key);
            } else {
                self.lent_copies.remove(&key);
            }
        }
    }

    /// Whether the argument `a` is text inside a `Vec` that stays there during the
    /// call, so that the callee can look at it without a copy.
    fn is_lent_text(&self, a: &Expr) -> bool {
        self.in_vec(a)
            && root_var(a).is_some()
            && self.type_of(a) == Type::String
            && !self.spilled(a)
            && !self.lent_copies.contains(&(a as *const Expr as usize))
    }

    /// The address of a place, for the duration of a call.
    fn lend(&mut self, place: &'a Expr, mutable: bool) -> Result<String, String> {
        if !self.lent_copies.contains(&(place as *const Expr as usize)) {
            if self.spilled(place) {
                // Nothing can change its size while it is lent, whatever the other parts do.
                self.settled.insert(place as *const Expr as usize);
            }
            let code = format!("(&{})", self.lvalue(place)?);
            if self.spilled(place) && root_var(place).is_none() && self.may_stop(place) {
                // A part of what a call gives, which stays where it is until the statement ends.
                return self.hoist_named(&Type::Ref(Box::new(self.type_of(place)), mutable), code);
            }
            return Ok(code);
        }
        if mutable {
            self.fix_indexes(place)?;
        }
        let t = self.type_of(place);
        let mut value = self.lvalue(place)?;
        if let Some(clone) = self.clone_fn(&t)? {
            value = format!("{}({})", clone, value);
        }
        let name = self.hoist_named(&t, value)?;
        if mutable {
            self.store_back(place, &t, &name)?;
        }
        Ok(format!("(&{})", name))
    }

    /// Computes the indexes in `place` now, for a place that is used twice.
    fn fix_indexes(&mut self, place: &'a Expr) -> Result<(), String> {
        for i in place_indexes(place) {
            if !matches!(i.kind, ExprKind::Int(_)) {
                let code = self.expr(i, Some(&Type::I64))?;
                let name = self.hoist_named(&Type::I64, format!("(int64_t)({})", code))?;
                self.fixed.insert(i as *const Expr as usize, name);
            }
        }
        Ok(())
    }

    fn unfix_indexes(&mut self, place: &Expr) {
        for i in place_indexes(place) {
            self.fixed.remove(&(i as *const Expr as usize));
        }
    }

    /// After the call, moves the value in the C variable `from` to `place`,
    /// whose indexes were fixed. They are looked at again: `look` would do that before the call.
    fn store_back(&mut self, place: &'a Expr, t: &Type, from: &str) -> Result<(), String> {
        let to = self.place_code(place)?;
        self.unfix_indexes(place);
        let code = match self.drop_fn(t)? {
            Some(drop) => {
                let ct = self.reg.ctype(t);
                let zero = self.zero_value(t);
                format!("{{ {ct}* __to = &{to}; {ct} __old = *__to; *__to = {from}; {from} = {zero}; {drop}(&__old); }}")
            }
            None => format!("{} = {};", to, from),
        };
        self.copy_back.push(code);
        Ok(())
    }

    /// Lowers an argument for a reference parameter, or returns None when the
    /// parameter is not a reference. A `&Concrete`/`&mut Concrete` argument
    /// for `&dyn Trait` materialises a temporary `dyn` value; for `&mut dyn`
    /// the result is copied back into the place after the call.
    fn ref_arg_code(&mut self, pt: &Type, a: &'a Expr) -> Result<Option<String>, String> {
        let (inner, want_mut) = match pt {
            Type::Ref(inner, m) => (inner.as_ref(), *m),
            _ => return Ok(None),
        };
        match &a.kind {
            ExprKind::Var(n) => Ok(Some(format!("v_{}", n))),
            ExprKind::Borrow(place, _) => {
                if let Type::Dyn(trait_name) = inner {
                    let place_ty = self.type_of(place);
                    if !matches!(&place_ty, Type::Dyn(t) if t == trait_name) {
                        let impls = self.dyn_impls.get(trait_name).cloned().unwrap_or_default();
                        let idx = impls
                            .iter()
                            .position(|t| *t == place_ty.to_string())
                            .ok_or_else(|| format!("type `{}` does not implement `{}`", place_ty, trait_name))?;
                        let dyn_c = self.reg.ctype(inner);
                        if want_mut {
                            self.fix_indexes(place)?;
                        }
                        let mut val = self.expr(place, Some(&place_ty))?;
                        if self.is_place_read(place) {
                            if let Some(cl) = self.clone_fn(&place_ty)? {
                                val = format!("{}({})", cl, val);
                            }
                        }
                        let init = format!("({}){{ .tag = {}, .u.f{} = {} }}", dyn_c, idx, idx, val);
                        let name = self.hoist_named(inner, init)?;
                        if want_mut {
                            self.store_back(place, &place_ty, &format!("{}.u.f{}", name, idx))?;
                        }
                        return Ok(Some(format!("(&{})", name)));
                    }
                }
                let named = match &place.kind {
                    // Not an enum variant or a function.
                    ExprKind::Var(n) => {
                        self.local_ty(n).is_some() || self.consts.contains_key(n) || n == "result" && self.result_binding.is_some()
                    }
                    _ => self.is_place_read(place) || self.in_vec(place),
                };
                if !named {
                    // A temporary lives until the statement ends.
                    let t = match self.type_of(place) {
                        Type::IntLit => inner.clone(),
                        t => t,
                    };
                    let code = self.expr_now(place, Some(&t))?;
                    return Ok(Some(format!("(&{})", self.hoist_named(&t, code)?)));
                }
                Ok(Some(self.lend(place, want_mut)?))
            }
            ExprKind::Call(n, args) if *n == Lang::Rust.op("bytes") => self.bytes_view(&args[0]).map(Some),
            _ => Err(format!("argument is not a borrow or reference (line {})", a.span.line)),
        }
    }

    fn indirect_call(
        &mut self,
        callee_code: String,
        ft: &Type,
        args: &'a [Expr],
        span: Span,
    ) -> Result<String, String> {
        let (params, _ret) = match ft {
            Type::Fn(p, r) => (p.clone(), (**r).clone()),
            other => return Err(format!("cannot call `{}` (line {})", other, span.line)),
        };
        let helper = self.call_helper(ft)?;
        let mut parts = vec![callee_code];
        for (i, a) in args.iter().enumerate() {
            let pt = params.get(i).cloned().unwrap_or(Type::Never);
            let code = match self.ref_arg_code(&pt, a)? {
                Some(code) => code,
                None => self.owned_expr(a, &pt)?,
            };
            parts.push(code);
        }
        Ok(format!("{}({})", helper, parts.join(", ")))
    }

    /// C literal for a constant value of type `ty`.
fn const_c_expr(&self, ty: &Type, cv: &ConstValue) -> String {
        match cv {
            ConstValue::Int(n) => {
                c_int(*n)
            }
            ConstValue::Float(x) => format!("{:?}", x),
            ConstValue::Bool(b) => (if *b { "true" } else { "false" }).to_string(),
            ConstValue::Str(v) => {
                let _ = ty;
                format!("(saanru_str){{ {}, {} }}", c_string(v), v.len())
            }
        }
    }

    /// Emits (once) the box, pthread trampoline and spawn function for a
    /// `fn()` closure, and returns the spawn function's name.
    fn spawn_helper(&mut self, ft: &Type) -> Result<String, String> {
        let call = self.call_helper(ft)?;
        let drop = self.drop_fn(ft)?.unwrap_or_default();
        let ct = self.reg.ctype(ft);
        let name = format!("saanru_thread_spawn_{}", mangle(&ft.to_string()));
        if self.emitted_call_helpers.insert(name.clone()) {
            let mut code = String::new();
            code.push_str("typedef struct { ");
            code.push_str(&ct);
            code.push_str(" c;\n#ifdef SAANRU_LIBRARY\n    saanru_call* call;\n#endif\n} saanru_thread_box;\n");
            code.push_str("static void* saanru_thread_start(void* arg) {\n");
            code.push_str("    saanru_thread_box* b = (saanru_thread_box*)arg;\n    SAANRU_THREAD_GUARD();\n");
            code.push_str("#ifdef SAANRU_LIBRARY\n    saanru_now = b->call;\n#endif\n");
            code.push_str(&format!("    {}(b->c);\n", call));
            if !drop.is_empty() {
                code.push_str(&format!("    {}(&b->c);\n", drop));
            }
            code.push_str("    SAANRU_THREAD_END();\n");
            code.push_str("    saanru_free(b);\n#ifdef SAANRU_LIBRARY\n    saanru_call_leave(saanru_now, false);\n#endif\n    return NULL;\n}\n");
            code.push_str(&format!("static saanru_thread {}({} c, bool lends) {{\n", name, ct));
            code.push_str("    SAANRU_THREAD_BEGIN();\n    saanru_thread_box* b = (saanru_thread_box*)saanru_malloc(sizeof(saanru_thread_box));\n");
            code.push_str("    if (!b) saanru_no_memory();\n");
            code.push_str("    b->c = c;\n#ifdef SAANRU_LIBRARY\n    b->call = saanru_call_enter();\n#endif\n");
            let undo = if drop.is_empty() { String::new() } else { format!("{}(&b->c); ", drop) };
            let _ = write!(
                code,
                r#"#ifdef SAANRU_LIBRARY
    if (b->call) {{
        saanru_spawned* s = (saanru_spawned*)malloc(sizeof *s);
        bool ok = false;
        if (s) {{
            s->call = b->call;
            SAANRU_LOCK(s->call);
            ok = saanru_thread_new(&s->t, saanru_thread_start, b) == 0;
            if (ok) return saanru_spawned_new(s, lends);
            SAANRU_UNLOCK(s->call);
            free(s);
        }}
        {undo}saanru_free(b);
        saanru_call_leave(saanru_now, false);
        saanru_fail("unsupported", "spawn", "cannot start thread", 0);
    }}
#endif
    (void)lends;
    pthread_t th;
    if (saanru_thread_new(&th, saanru_thread_start, b) != 0) {{
        {undo}saanru_free(b);
        saanru_fail("unsupported", "spawn", "cannot start thread", 0);
    }}
#ifdef SAANRU_UNWINDS
    if (lends) saanru_task_lend_thread(th);
#endif
    return (saanru_thread)(uintptr_t)th;
}}
"#
            );
            // The system takes back its stack when it ends. What a library has started is counted elsewhere.
            code.push_str("__attribute__((unused)) static void saanru_thread_leave(saanru_thread t) {\n#ifdef SAANRU_LIBRARY\n    if (t & 1) return;\n#endif\n    pthread_detach((pthread_t)t);\n}\n");
            code.push_str("static void saanru_thread_join(saanru_thread t) {\n");
            code.push_str("#ifdef SAANRU_LIBRARY\n    if (t & 1) { saanru_spawned_join((saanru_spawned*)(t - 1)); return; }\n#endif\n");
            code.push_str("    pthread_t th = (pthread_t)t;\n");
            code.push_str("    SAANRU_WAITS();\n    pthread_join(th, NULL);\n#ifdef SAANRU_UNWINDS\n    saanru_task_thread_back(th);\n#endif\n");
            if self.has_ports {
                // What the thread has sent comes before what this one does next, as in the interpreter.
                code.push_str("    if (saanru_here) saanru_ports_rung(saanru_here);\n");
            }
            code.push_str("}\n");
            if self.has_tasks {
                // Another thread waits for it, and this one goes on with other tasks. The errand ends in any case before an
                // error leaves, so nobody else has to wait for the thread from here on.
                code.push_str("static void saanru_thread_ends(void* t) { pthread_join(*(pthread_t*)t, NULL); }\n");
                code.push_str("__attribute__((unused)) static void saanru_thread_await(saanru_thread t) {\n    pthread_t th = (pthread_t)t;\n");
                code.push_str("#ifdef SAANRU_UNWINDS\n    saanru_task_thread_back(th);\n#endif\n    SAANRU_WAITS();\n    saanru_task_errand(saanru_thread_ends, &th);\n}\n");
            }
            self.closures.push_str(&code);
        }
        Ok(name)
    }

    /// Emits (once) and returns the name of the thin helper that invokes a
    /// closure value of type `ft`.
    fn call_helper(&mut self, ft: &Type) -> Result<String, String> {
        let (params, ret) = match ft {
            Type::Fn(p, r) => (p.clone(), (**r).clone()),
            other => return Err(format!("cannot call `{}`", other)),
        };
        let sig_c = self.reg.ctype(ft);
        let helper = format!("saanru_call_{}", mangle(&ft.to_string()));
        if self.emitted_call_helpers.insert(helper.clone()) {
            let ret_c = self.reg.ctype(&ret);
            let decl_params: String =
                params.iter().enumerate().map(|(i, t)| format!(", {} a{}", self.reg.ctype(t), i)).collect();
            let call_args: String = (0..params.len()).map(|i| format!(", a{}", i)).collect();
            let code =
                format!("static {} {}({} c{}) {{ return c.f(c.env{}); }}\n", ret_c, helper, sig_c, decl_params, call_args);
            self.closures.push_str(&code);
        }
        Ok(helper)
    }

    /// Whether the thread that `cl` starts, and this one until it joins that,
    /// only read what the shared reference `name` leads to. Another task of this one could
    /// make a second handle to it and write, so none may have a turn meanwhile.
    fn only_read_meanwhile(&self, cl: &ClosureExpr, name: &str, t: &Type) -> bool {
        if !self.sharing.only_reads(&cl.body.stmts, name, t) {
            return false;
        }
        let threads = |s: &Stmt, which: &str| match &s.kind {
            StmtKind::Let { init: e, .. } | StmtKind::Expr(e) => match &e.kind {
                // What a thread is given is separated from everything else.
                ExprKind::Call(f, args) if f == "spawn" => which == f && matches!(args[0].kind, ExprKind::Closure(_)),
                ExprKind::Call(f, args) if f == "join" => which == f && matches!(args[0].kind, ExprKind::Var(_)),
                _ => false,
            },
            _ => false,
        };
        self.following.iter().take_while(|s| !threads(s, "join")).all(|s| {
            if self.waits.as_ref().is_some_and(|w| w.at(s)) {
                return false;
            }
            let alone = Block { stmts: vec![s.clone()], span: s.span };
            threads(s, "spawn")
                || crate::ast::free_vars(&alone, &[]).iter().all(|n| match self.local_ty(n) {
                    Some(t) => !self.sharing.has_handle(&t) || self.sharing.only_reads(&alone.stmts, n, &t),
                    None => true,
                })
        })
    }

    /// The function that gives a value storage of its own, so that writing to
    /// it goes unnoticed elsewhere. `None` for types without a `Buffer`.
    fn own_fn(&mut self, t: &Type) -> Result<Option<String>, String> {
        self.each_buffer("own", t)
    }

    /// The function that tells whether no other handle leads to the storage of
    /// a value.
    fn alone_fn(&mut self, t: &Type) -> Result<Option<String>, String> {
        self.each_buffer("alone", t)
    }

    fn each_buffer(&mut self, what: &str, t: &Type) -> Result<Option<String>, String> {
        if !self.sharing.has_buffer(t) {
            return Ok(None);
        }
        let own = what == "own";
        let name = format!("saanru_{}_{}", what, mangle(&t.to_string()));
        if !self.emitted_own.insert(name.clone()) {
            return Ok(Some(name));
        }
        let ct = self.reg.ctype(t);
        let head = format!("static {} {}({}* v)", if own { "void" } else { "bool" }, name, ct);
        let _ = writeln!(self.protos, "{};", head);
        // One step, for the part of the value at `at`.
        let step = |f: &str, at: String| if own { format!("{}(&{});", f, at) } else { format!("if (!{}(&{})) return false;", f, at) };
        let mut body = format!("{} {{\n", head);
        match t {
            Type::App(_, args) => {
                let inner = self.each_buffer(what, &args[0])?;
                body.push_str("    if (!v->data) return");
                body.push_str(if own { ";\n" } else { " true;\n" });
                let shared = "SAANRU_RC_SHARED((saanru_hdr*)v->data - 1)";
                if own {
                    let copy = match self.clone_fn(&args[0])? {
                        Some(f) => format!("for (int64_t i = 0; i < n.len; i++) n.data[i] = {}(v->data[i]);", f),
                        None => "saanru_copy(n.data, v->data, (size_t)n.len * sizeof *n.data);".to_string(),
                    };
                    let drop = self.drop_fn(t)?.unwrap();
                    let _ = writeln!(
                        body,
                        "    if ({shared}) {{\n        {ct} n = {{ (__typeof__(v->data))saanru_hdr_alloc(v->len * (int64_t)sizeof *v->data), v->len }};\n        {copy}\n        {drop}(v);\n        *v = n;\n    }}"
                    );
                } else {
                    let _ = writeln!(body, "    if ({}) return false;", shared);
                }
                if let Some(f) = inner {
                    let _ = writeln!(body, "    for (int64_t i = 0; i < v->len; i++) {{ {} }}", step(&f, "v->data[i]".to_string()));
                }
            }
            Type::Array(el, n) => {
                let f = self.each_buffer(what, el)?.unwrap();
                let _ = writeln!(body, "    for (int64_t i = 0; i < {}; i++) {{ {} }}", n, step(&f, "v->data[i]".to_string()));
            }
            Type::Tuple(items) => {
                for (i, it) in items.iter().enumerate() {
                    if let Some(f) = self.each_buffer(what, it)? {
                        let _ = writeln!(body, "    {}", step(&f, format!("v->f{}", i)));
                    }
                }
            }
            Type::Dyn(tr) => {
                body.push_str("    switch (v->tag) {\n");
                for (i, n) in self.dyn_impls.get(tr).cloned().unwrap_or_default().iter().enumerate() {
                    if let Some(f) = self.each_buffer(what, &type_from_name(n))? {
                        let _ = writeln!(body, "    case {}: {} break;", i, step(&f, format!("v->u.f{}", i)));
                    }
                }
                body.push_str("    }\n");
            }
            Type::Named(n) if n == crate::check::port::PORT_END => body.push_str(if own { "    saanru_port_move(&v->p);\n" } else { "    if (v->p) return false;\n" }),
            Type::Named(n) => {
                if let Some(variants) = self.enums.get(n).cloned() {
                    body.push_str("    switch (v->tag) {\n");
                    for (vn, payload) in &variants {
                        let _ = write!(body, "    case saanru_tag_{}_{}:", mangle(n), mangle(vn));
                        for (j, pt) in payload.iter().enumerate() {
                            if let Some(f) = self.each_buffer(what, pt)? {
                                if self.is_boxed(n, vn, j) {
                                    let slot = format!("v->u.{}.f{}", mangle(vn), j);
                                    let alone = if own {
                                        format!("{}(&{});", self.box_fn("own", pt)?, slot)
                                    } else {
                                        format!("if (SAANRU_RC_SHARED((saanru_hdr*){} - 1)) return false;", slot)
                                    };
                                    let _ = write!(body, " {}", alone);
                                }
                                let at = self.payload_at("(*v)", n, vn, j, pt);
                                let _ = write!(body, " {}", step(&f, at));
                            }
                        }
                        body.push_str(" break;\n");
                    }
                    body.push_str("    }\n");
                } else {
                    for (field, ft) in self.checked.structs.get(n).cloned().unwrap_or_default() {
                        if let Some(f) = self.each_buffer(what, &ft)? {
                            let _ = writeln!(body, "    {}", step(&f, format!("v->v_{}", field)));
                        }
                    }
                }
            }
            _ => {}
        }
        body.push_str(if own { "}\n" } else { "    return true;\n}\n" });
        self.closures.push_str(&body);
        Ok(Some(name))
    }

    /// A closure value. One for a `thread` runs once, and shares no storage
    /// that anyone could write meanwhile.
    /// A closure is a function of its own, outside the tasks of this one.
    fn closure_expr(&mut self, cl: &'a ClosureExpr, borrow: bool) -> Result<String, String> {
        let forking = std::mem::replace(&mut self.forking, false);
        let outside = std::mem::replace(&mut self.in_closure, true);
        let takes = std::mem::take(&mut self.takes);
        let failure = self.failure.take();
        let code = self.closure_code(cl, borrow);
        self.failure = failure;
        self.takes = takes;
        self.in_closure = outside;
        self.forking = forking;
        code
    }

    fn closure_code(&mut self, cl: &'a ClosureExpr, thread: bool) -> Result<String, String> {
        let id = format!("{}_{}", mangle(&self.cur_fn), self.closure_counter);
        self.closure_counter += 1;

        let frees = crate::ast::free_vars(&cl.body, &cl.params);
        let mut caps: Vec<(String, Type)> = Vec::new();
        for name in frees {
            match self.local_ty(&name) {
                Some(t) => caps.push((name, t)),
                // A constant, function or enum variant: nothing to capture.
                None => {}
            }
        }

        // Environment struct.
        let env_name = format!("saanru_env_{}", id);
        let mut fields = String::new();
        let mut deps = Vec::new();
        for (n, t) in &caps {
            let ct = self.reg.ctype(t);
            deps.push(ct.clone());
            let _ = writeln!(fields, "    {} c_{};", ct, n);
            if let (true, Type::Ref(inner, false)) = (thread, t) {
                if self.sharing.has_buffer(inner) {
                    // What `c_` refers to, when that may not be shared.
                    let it = self.reg.ctype(inner);
                    let _ = writeln!(fields, "    {} o_{};", it, n);
                    deps.push(it);
                }
            }
        }
        self.reg.add(
            env_name.clone(),
            format!("typedef struct {{\n    saanru_hdr hdr;\n{}}} {};", fields, env_name),
            deps,
        );

        // Environment constructor clones the captured values; the freer drops them.
        let mut pre = String::new();
        let mut env_params = Vec::new();
        let mut env_args = Vec::new();
        for (n, t) in &caps {
            let ct = self.reg.ctype(t);
            env_params.push(format!("{} c_{}", ct, n));
            // A thread takes what moves into it, so nobody else holds it.
            env_args.push(if thread && self.owns(t) && !crate::check::is_copy(t) {
                format!("({{ {ct} __m = v_{n}; memset(&v_{n}, 0, sizeof v_{n}); __m; }})")
            } else {
                format!("v_{}", n)
            });
        }
        let _ = writeln!(pre, "static void* saanru_env_new_{}({}) {{", id, env_params.join(", "));
        let _ = writeln!(pre, "    {}* e = ({}*)saanru_malloc(sizeof({}));", env_name, env_name, env_name);
        pre.push_str("    if (!e) saanru_no_memory();\n");
        pre.push_str("    e->hdr.rc = 1;\n");
        for (n, t) in &caps {
            match self.clone_fn(t)? {
                Some(f) if !thread || crate::check::is_copy(t) => {
                    let _ = writeln!(pre, "    e->c_{} = {}(c_{});", n, f, n);
                }
                _ => {
                    let _ = writeln!(pre, "    e->c_{} = c_{};", n, n);
                }
            }
            if !thread {
                continue;
            }
            match t {
                Type::Ref(inner, false) if self.sharing.has_buffer(inner) => {
                    let clone = self.clone_fn(inner)?.unwrap();
                    let own = self.own_fn(inner)?.unwrap();
                    let _ = writeln!(pre, "    memset(&e->o_{n}, 0, sizeof e->o_{n});");
                    let copy = format!("e->o_{n} = {clone}(*c_{n}); {own}(&e->o_{n}); e->c_{n} = &e->o_{n};");
                    if self.only_read_meanwhile(cl, n, inner) {
                        let alone = self.alone_fn(inner)?.unwrap();
                        let ct = self.reg.ctype(inner);
                        let _ = writeln!(pre, "    if (!{alone}(({ct}*)c_{n})) {{ {copy} }}");
                    } else {
                        let _ = writeln!(pre, "    {copy}");
                    }
                }
                Type::Ref(inner, true) => {
                    if let Some(own) = self.own_fn(inner)? {
                        let _ = writeln!(pre, "    {}(c_{});", own, n);
                    }
                }
                _ => {
                    if let Some(own) = self.own_fn(t)? {
                        let _ = writeln!(pre, "    {}(&e->c_{});", own, n);
                    }
                }
            }
        }
        pre.push_str("    return e;\n}\n");
        // Freer: drops the captured values and the environment itself.
        let _ = writeln!(pre, "static void saanru_env_free_{}(void* env) {{", id);
        let _ = writeln!(pre, "    {}* e = ({}*)env;", env_name, env_name);
        for (n, t) in &caps {
            if let Some(d) = self.drop_fn(t)? {
                let _ = writeln!(pre, "    {}(&e->c_{});", d, n);
            }
            if let (true, Type::Ref(inner, false)) = (thread, t) {
                if self.sharing.has_buffer(inner) {
                    let _ = writeln!(pre, "    {}(&e->o_{});", self.drop_fn(inner)?.unwrap(), n);
                }
            }
        }
        pre.push_str("    saanru_free(e);\n}\n");

        // The closure function itself.
        let ret_c = self.reg.ctype(&cl.ret);
        let (params_c, entry) = self.parameters(&cl.params)?;
        let mut sig = format!("static {} saanru_clo_{}(void* env_", ret_c, id);
        for p in &params_c {
            sig.push_str(", ");
            sig.push_str(p);
        }
        sig.push_str(") {\n");
        sig.push_str(&entry);

        let saved_locals = std::mem::replace(&mut self.locals, vec![Vec::new()]);
        let saved_hidden = std::mem::take(&mut self.hidden);
        let saved_task = std::mem::replace(&mut self.in_task, false);
        let saved_main = std::mem::replace(&mut self.in_main, false);
        // A closure body is a separate C function: the enclosing function's
        // finalizers, hoisted temporaries, loop labels and parallel flag do
        // not apply inside it.
        let saved_finalizers = std::mem::replace(&mut self.finalizers, vec![Vec::new()]);
        let saved_hoist = std::mem::take(&mut self.hoist_stack);
        let saved_loops = std::mem::take(&mut self.loop_stack);
        let saved_in_parallel = std::mem::replace(&mut self.in_parallel_body, false);
        for (n, t) in &caps {
            self.declare_local(n, t.clone());
        }
        for (n, t) in &cl.params {
            self.declare_local(n, t.clone());
        }
        let saved_ret = std::mem::replace(&mut self.cur_ret, cl.ret.clone());
        let saved_decl = self.current_decl.take();

        let mut body = sig;
        let _ = writeln!(body, "    {}* env = ({}*)env_;", env_name, env_name);
        for (n, t) in &caps {
            let (ct, owner) = (self.reg.ctype(t), self.owner(t)?);
            // The local must own its own reference: the drop at return decrements it.
            match self.clone_fn(t)? {
                Some(_) if thread => {
                    let _ = writeln!(body, "    {ct} v_{n}{owner} = env->c_{n}; memset(&env->c_{n}, 0, sizeof env->c_{n});");
                }
                Some(cl) => {
                    let _ = writeln!(body, "    {} v_{}{} = {}(env->c_{});", ct, n, owner, cl, n);
                }
                None => {
                    let _ = writeln!(body, "    {} v_{} = env->c_{};", ct, n, n);
                }
            }
        }
        let gen = self.block_into(&cl.body, &mut body);
        // Fall-through epilogue (unit closures may reach the end).
        if cl.ret == Type::Unit {
            let scope = self.locals.first().cloned().unwrap_or_default();
            self.emit_drops(&mut body, "    ", &scope)?;
            body.push_str("    return 0;\n");
        } else {
            let z = self.zero_value(&cl.ret);
            let _ = writeln!(body, "    return {}; /* unreachable */", z);
        }
        body.push_str("}\n");

        self.locals = saved_locals;
        self.hidden = saved_hidden;
        self.in_task = saved_task;
        self.in_main = saved_main;
        self.finalizers = saved_finalizers;
        self.hoist_stack = saved_hoist;
        self.loop_stack = saved_loops;
        self.in_parallel_body = saved_in_parallel;
        self.cur_ret = saved_ret;
        self.current_decl = saved_decl;
        gen?;

        self.closures.push_str(&pre);
        self.closures.push_str(&body);

        let sig_ty = Type::Fn(cl.params.iter().map(|(_, t)| t.clone()).collect(), Box::new(cl.ret.clone()));
        let sig_c = self.reg.ctype(&sig_ty);
        Ok(format!(
            "({}){{ .f = saanru_clo_{}, .env = saanru_env_new_{}({}), .drop = saanru_env_free_{} }}",
            sig_c,
            id,
            id,
            env_args.join(", "),
            id
        ))
    }

    /// Runs a `main` that returns a `Result`: an `Err` goes to stderr and makes
    /// the exit status 1.
    fn failing_main(&mut self, t: &Type) -> Result<String, String> {
        let Type::Named(name) = t else { return Err("internal: `main` returns no enum".to_string()) };
        let payload = |v: &str| self.enums[name].iter().find(|(n, _)| n == v).map(|(_, p)| p[0].clone()).unwrap_or(Type::Unit);
        let (ok, err) = (payload("Ok"), payload("Err"));
        let at = self.payload_at("r", name, "Err", 0, &err);
        let print = self.print_stmt(&err, &at)?;
        let drop = self.drop_fn(t)?.map_or(String::new(), |d| format!("{}(&r); ", d));
        let code = if ok.is_integer() { "(int)r.u.Ok.f0" } else { "0" };
        Ok(format!(
            "{} r = saanru_f_main(); int code = 1; if (r.tag == saanru_tag_{}_Err) {{ fflush(stdout); dup2(2, 1); printf(\"error: \"); {}; printf(\"\\n\"); fflush(stdout); }} else {{ code = {}; }} {}return code;",
            self.reg.ctype(t),
            mangle(name),
            print,
            code,
            drop
        ))
    }

    /// A C expression that prints `code` of type `t` (no newline).
    fn print_stmt(&mut self, t: &Type, code: &str) -> Result<String, String> {
        self.put(t, code, false)
    }

    /// The same, or with `into` one that adds it to the text that `to` points to.
    fn put(&mut self, t: &Type, code: &str, into: bool) -> Result<String, String> {
        let put = |kind: &str, code: &str| if into { format!("saanru_put_to{}(to, {})", kind, code) } else { format!("saanru_put{}({})", kind, code) };
        match t {
            Type::U64 => Ok(put("_u64", code)),
            t if t.is_integer() => Ok(put("_i64", code)),
            Type::F32 | Type::F64 => Ok(put("_f64", &format!("(double)({})", code))),
            Type::Bool => Ok(put("_bool", code)),
            Type::Str | Type::String => {
                let view = self.coerce(code.to_string(), t, &Type::Str);
                Ok(put("", &view))
            }
            Type::CStr if into => Ok(put("", &format!("saanru_ptr_read_str((void*)({}).ptr)", code))),
            Type::CStr => Ok(format!("fputs(({}).ptr, stdout)", code)),
            Type::Ptr if into => Ok(put("_ptr", code)),
            Type::Ptr => Ok(format!("printf(\"%p\", {})", code)),
            Type::Foreign(lang) => Ok(format!("{}_put({})", foreign::prefix(*lang), code)),
            // The code may be a call.
            Type::Unit => Ok(format!("((void)({}), {}\"()\", 2))", code, if into { "saanru_out_to(to, " } else { "saanru_out(" })),
            Type::Array(..) | Type::Named(_) | Type::Tuple(_) | Type::Dyn(_) => {
                let f = self.render_fn(t, into)?;
                Ok(format!("{}({}{})", f, if into { "to, " } else { "" }, code))
            }
            other => Err(format!("printing values of type `{}` is not supported by the C backend yet", other)),
        }
    }

    /// C for the text of a value: see `SHOW`. A view where `is_view` says so.
    fn shown(&mut self, e: &'a Expr, args: &'a [Expr]) -> Result<String, String> {
        let t = match self.type_of(&args[0]) {
            Type::Ref(t, _) => *t,
            Type::IntLit => Type::I64,
            t => t,
        };
        let layout = args.get(1).and_then(|l| if let ExprKind::Str(l) = &l.kind { crate::text::Layout::parse(l) } else { None });
        let number = t.is_numeric();
        let laid = layout.map(|l| {
            use crate::text::Side;
            let side = match l.side {
                Side::Own if number => '>',
                Side::Own | Side::Left => '<',
                Side::Middle => '^',
                Side::Right => '>',
                Side::Zeros => '0',
            };
            let fill = l.fill.to_string();
            let most = l.most.filter(|_| !number).map_or(-1, |n| n as i64);
            format!("(saanru_layout){{ {{ {}, {} }}, '{}', {}, {} }}", c_string(&fill), fill.len(), side, l.width, most)
        });
        // `saanru_put_to(to, view)`, or a view that is laid out.
        let view = match &t {
            Type::Str | Type::String => Some(self.borrowed_expr(&args[0], Some(&Type::Str))?),
            Type::Bool => Some(format!("saanru_bool_text({})", self.expr(&args[0], Some(&t))?)),
            Type::U64 => Some(format!("saanru_digits_u64((uint64_t[3]){{ 0 }}, {})", self.expr(&args[0], Some(&t))?)),
            t if t.is_integer() => Some(format!("saanru_digits_i64((uint64_t[3]){{ 0 }}, {})", self.expr(&args[0], Some(&Type::I64))?)),
            _ => None,
        };
        let is_view = self.views.contains(&(e as *const Expr as usize));
        Ok(match (view, laid, &t) {
            (Some(view), None, _) if is_view => view,
            (Some(view), None, _) => format!("saanru_string_of({})", view),
            (Some(view), Some(laid), _) => format!("saanru_laid(saanru_string_new(), {}, {})", view, laid),
            (None, laid, Type::F32 | Type::F64) => {
                let decimals = layout.and_then(|l| l.most).unwrap_or(6);
                let x = self.expr(&args[0], Some(&Type::F64))?;
                match laid.filter(|_| layout.is_some_and(|l| l.width > 0)) {
                    Some(laid) => format!("saanru_laid_f64((double)({}), {}, {})", x, decimals, laid),
                    None => format!("saanru_string_from_f64((double)({}), {})", x, decimals),
                }
            }
            (None, laid, _) => {
                let code = self.borrowed_expr(&args[0], Some(&t))?;
                let whole = format!("({{ saanru_string __text = saanru_string_new(), *to = &__text; {}; __text; }})", self.put(&t, &code, true)?);
                laid.map_or(whole.clone(), |laid| format!("saanru_laid_own({}, {})", whole, laid))
            }
        })
    }

    fn print_code(&mut self, t: &Type, code: &str, newline: bool) -> Result<String, String> {
        let stmt = self.print_stmt(t, code)?;
        Ok(match (newline, stmt.strip_prefix("saanru_put(")) {
            (true, Some(text)) => format!("(saanru_put_line({}, (saanru_unit)0)", text),
            (true, None) => format!("({}, saanru_out(\"\\n\", 1), (saanru_unit)0)", stmt),
            (false, _) => format!("({}, (saanru_unit)0)", stmt),
        })
    }

    /// Emits (once) a `bool f(T a, T b)` that compares two values of type
    /// `t` structurally, and returns its name.
    fn eq_fn(&mut self, t: &Type) -> Result<String, String> {
        let name = format!("saanru_eq_{}", mangle(&t.to_string()));
        if !self.emitted_eq.insert(name.clone()) {
            return Ok(name);
        }
        let ct = self.reg.ctype(t);
        // A type may contain itself through a `Buffer`.
        let _ = writeln!(self.protos, "static bool {}({} a, {} b);", name, ct, ct);
        let mut body = format!("static bool {}({} a, {} b) {{\n", name, ct, ct);
        match t {
            Type::I8 | Type::I16 | Type::I32 | Type::I64 | Type::IntLit | Type::U8 | Type::U16 | Type::U32
            | Type::U64 | Type::F32 | Type::F64 | Type::Bool | Type::Ptr => {
                body.push_str("    return a == b;\n");
            }
            Type::Str | Type::String => {
                body.push_str("    return a.len == b.len && saanru_cmp(a.ptr, b.ptr, (size_t)a.len) == 0;\n");
            }
            Type::Array(elem, n) => {
                let inner = self.eq_fn(elem)?;
                let _ = writeln!(
                    body,
                    "    for (int64_t i = 0; i < {}; i++) {{ if (!{}(a.data[i], b.data[i])) return false; }}",
                    n, inner
                );
                body.push_str("    return true;\n");
            }
            Type::Tuple(items) => {
                for (i, it) in items.iter().enumerate() {
                    let inner = self.eq_fn(it)?;
                    let _ = writeln!(body, "    if (!{}(a.f{}, b.f{})) return false;", inner, i, i);
                }
                body.push_str("    return true;\n");
            }
            Type::Named(n) => {
                if let Some(variants) = self.enums.get(n).cloned() {
                    body.push_str("    if (a.tag != b.tag) return false;\n    switch (a.tag) {\n");
                    for (vname, payload) in &variants {
                        let _ = writeln!(body, "    case saanru_tag_{}_{}: {{", mangle(n), mangle(vname));
                        for (j, pt) in payload.iter().enumerate() {
                            let inner = self.eq_fn(pt)?;
                            let (x, y) = (self.payload_at("a", n, vname, j, pt), self.payload_at("b", n, vname, j, pt));
                            let _ = writeln!(body, "        if (!{}({}, {})) return false;", inner, x, y);
                        }
                        body.push_str("        break;\n    }\n");
                    }
                    body.push_str("    }\n    return true;\n");
                } else {
                    let fields = self.checked.structs.get(n).cloned().unwrap_or_default();
                    let raw = self.extern_structs.contains(n);
                    for (fname, ft) in &fields {
                        let inner = self.eq_fn(ft)?;
                        let acc = |x: &str| {
                            if raw {
                                format!("{}.{}", x, fname)
                            } else {
                                format!("{}.v_{}", x, fname)
                            }
                        };
                        let _ = writeln!(body, "    if (!{}({}, {})) return false;", inner, acc("a"), acc("b"));
                    }
                    body.push_str("    return true;\n");
                }
            }
            Type::Unit | Type::Never | Type::Param(_) => body.push_str("    return true;\n"),
            Type::Foreign(lang) => {
                let _ = writeln!(body, "    return {}_same(a, b);", foreign::prefix(*lang));
            }
            other => return Err(format!("cannot compare values of type `{}`", other)),
        }
        body.push_str("}\n");
        self.closures.push_str(&body);
        Ok(name)
    }

    /// A C expression for the hash of `v`, which has type `t`, after what `h` stands for.
    fn hash_code(&mut self, t: &Type, h: &str, v: &str) -> Result<String, String> {
        Ok(match t {
            Type::Str | Type::String => format!("saanru_hash_text({}, {})", h, self.coerce(v.to_string(), t, &Type::Str)),
            Type::Unit => format!("((void)({}), {})", v, h),
            t if t.is_integer() || *t == Type::Bool => format!("saanru_mix({}, (uint64_t)({}))", h, v),
            _ => format!("{}({}, {})", self.hash_fn(t)?, h, v),
        })
    }

    /// Emits (once) a `uint64_t f(uint64_t h, T v)` that hashes an aggregate the way the
    /// interpreter does, and returns its name.
    fn hash_fn(&mut self, t: &Type) -> Result<String, String> {
        let name = format!("saanru_hash_{}", mangle(&t.to_string()));
        if !self.emitted_hash.insert(name.clone()) {
            return Ok(name);
        }
        let ct = self.reg.ctype(t);
        // An enum may contain itself.
        let _ = writeln!(self.protos, "static uint64_t {}(uint64_t h, {} v);", name, ct);
        let mut body = format!("static uint64_t {}(uint64_t h, {} v) {{\n", name, ct);
        match t {
            Type::Array(elem, n) => {
                let code = self.hash_code(elem, "h", "v.data[i]")?;
                let _ = writeln!(body, "    for (int64_t i = 0; i < {}; i++) h = {};", n, code);
            }
            Type::Tuple(items) => {
                for (i, it) in items.iter().enumerate() {
                    let code = self.hash_code(it, "h", &format!("v.f{}", i))?;
                    let _ = writeln!(body, "    h = {};", code);
                }
            }
            Type::Named(n) => match self.enums.get(n).cloned() {
                Some(variants) => {
                    body.push_str("    switch (v.tag) {\n");
                    for (vname, payload) in &variants {
                        // The name of a variant counts, not its number.
                        let _ = writeln!(body, "    case saanru_tag_{}_{}:", mangle(n), mangle(vname));
                        let _ = writeln!(body, "        h = saanru_hash_text(h, (saanru_str){{ \"{}\", {} }});", vname, vname.len());
                        for (j, pt) in payload.iter().enumerate() {
                            let at = self.payload_at("v", n, vname, j, pt);
                            let code = self.hash_code(pt, "h", &at)?;
                            let _ = writeln!(body, "        h = {};", code);
                        }
                        body.push_str("        break;\n");
                    }
                    body.push_str("    }\n");
                }
                None => {
                    let raw = self.extern_structs.contains(n);
                    for (fname, ft) in self.checked.structs.get(n).cloned().unwrap_or_default() {
                        let at = format!("v.{}{}", if raw { "" } else { "v_" }, fname);
                        let code = self.hash_code(&ft, "h", &at)?;
                        let _ = writeln!(body, "    h = {};", code);
                    }
                }
            },
            other => return Err(format!("cannot hash values of type `{}`", other)),
        }
        body.push_str("    return h;\n}\n");
        self.closures.push_str(&body);
        Ok(name)
    }

    /// Emits (once) a `void f(T v)` that prints an aggregate the same way the
    /// interpreter renders it, and returns its name.
    fn render_fn(&mut self, t: &Type, into: bool) -> Result<String, String> {
        let name = format!("saanru_{}_{}", if into { "t" } else { "p" }, mangle(&t.to_string()));
        if !self.emitted_prints.insert(name.clone()) {
            return Ok(name);
        }
        let ct = self.reg.ctype(t);
        // A type may contain itself through a `Buffer`.
        let to = if into { "saanru_string* to, " } else { "" };
        let _ = writeln!(self.protos, "static void {}({}{} v);", name, to, ct);
        let mut body = format!("static void {}({}{} v) {{\n", name, to, ct);
        match t {
            Type::Tuple(items) => {
                body.push_str(&print_text("(", into));
                for (i, it) in items.iter().enumerate() {
                    if i > 0 {
                        body.push_str(&print_text(", ", into));
                    }
                    let c = self.put(it, &format!("v.f{}", i), into)?;
                    let _ = writeln!(body, "    {};", c);
                }
                body.push_str(&print_text(")", into));
            }
            Type::Array(elem, n) => {
                body.push_str(&print_text("[", into));
                let _ = writeln!(body, "    for (int64_t i = 0; i < {}; i++) {{", n);
                let _ = write!(body, "    if (i){}", print_text(", ", into));
                let elem_code = self.put(elem, "v.data[i]", into)?;
                let _ = writeln!(body, "        {};\n    }}", elem_code);
                body.push_str(&print_text("]", into));
            }
            Type::Dyn(trait_name) => {
                let impls = self.dyn_impls.get(trait_name).cloned().unwrap_or_default();
                body.push_str("    switch (v.tag) {\n");
                for (i, ty_name) in impls.iter().enumerate() {
                    let _ = writeln!(body, "    case {}: {{", i);
                    let concrete = type_from_name(ty_name);
                    let c = self.put(&concrete, &format!("v.u.f{}", i), into)?;
                    let _ = writeln!(body, "        {};", c);
                    body.push_str("        break;\n    }\n");
                }
                body.push_str("    }\n");
            }
            Type::Named(n) => {
                if let Some(variants) = self.enums.get(n).cloned() {
                    body.push_str("    switch (v.tag) {\n");
                    for (vname, payload) in &variants {
                        let _ = writeln!(body, "    case saanru_tag_{}_{}: {{", mangle(n), mangle(vname));
                        body.push_str(&print_text(&format!("{}::{}{}", n, vname, if payload.is_empty() { "" } else { "(" }), into));
                        for (j, pt) in payload.iter().enumerate() {
                            if j > 0 {
                                body.push_str(&print_text(", ", into));
                            }
                            let access = self.payload_at("v", n, vname, j, pt);
                            let c = self.put(pt, &access, into)?;
                            let _ = writeln!(body, "        {};", c);
                        }
                        if !payload.is_empty() {
                            body.push_str(&print_text(")", into));
                        }
                        body.push_str("        break;\n    }\n");
                    }
                    body.push_str("    }\n");
                } else {
                    let fields = self.checked.structs.get(n).cloned().unwrap_or_default();
                    let raw = self.extern_structs.contains(n);
                    body.push_str(&print_text(&format!("{} {{ ", n), into));
                    for (k, (fname, ft)) in fields.iter().enumerate() {
                        body.push_str(&print_text(&format!("{}{}: ", if k > 0 { ", " } else { "" }, fname), into));
                        let access = format!("v.{}{}", if raw { "" } else { "v_" }, fname);
                        let c = self.put(ft, &access, into)?;
                        let _ = writeln!(body, "    {};", c);
                    }
                    body.push_str(&print_text(" }", into));
                }
            }
            other => return Err(format!("cannot render `{}`", other)),
        }
        body.push_str("}\n");
        self.closures.push_str(&body);
        Ok(name)
    }
}

// ---------------------------------------------------------------------------
// Automatic parallelization of provably independent loops
//
// A `while i < bound` loop is parallelized only when every variable it writes
// is one of:
//   * the induction variable, written exactly once as `i = i + 1`,
//   * a variable declared inside the loop body (private per iteration),
//   * an integer reduction `acc = acc <op> e` whose only reads are its own
//     reduction statements, with <op> associative (+, *, &, |, ^).
// It must also have no effects, no break/continue/return, no writes through an
// index or field to an outer variable, and no shadowing. Anything else runs
// serially: refusing to parallelize is always sound.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Facts {
    reads: HashMap<String, usize>,
    writes: HashMap<String, usize>,
    declared: HashSet<String>,
    shapes: Vec<Shape>,
    /// Writes of the form `a[i] = v` to an outer root, with the index.
    disjoint: Vec<(String, Expr)>,
    /// Reads of the form `a[idx]` on an outer root, with the index.
    index_reads: Vec<(String, Expr)>,
    control: bool,
    effect: bool,
    bad_write: bool,
}

#[derive(Clone)]
struct Shape {
    var: String,
    op: Option<BinOp>,
    /// The expression with this operation, as a key of `Checked`.
    key: usize,
    rhs_reads: bool,
    rhs_one: bool,
}

struct Plan<'x> {
    ind: String,
    bound: &'x Expr,
    cond: &'x Expr,
    body: &'x Block,
    captured: Vec<(String, Type)>,
    /// Whether it is a sum or a product that may overflow, too.
    reductions: Vec<(String, BinOp, bool)>,
    /// Whose elements each iteration writes at its own index.
    written: Vec<String>,
}

fn expr_mentions(e: &Expr, name: &str) -> bool {
    match &e.kind {
        ExprKind::Var(n) => n == name,
        ExprKind::Unary(_, x) | ExprKind::Cast(x, _) | ExprKind::Check(x, _) | ExprKind::ArrayRepeat(x, _) => expr_mentions(x, name),
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => expr_mentions(a, name) || expr_mentions(b, name),
        ExprKind::Field(a, _) | ExprKind::Borrow(a, _) => expr_mentions(a, name),
        ExprKind::MethodCall(base, _, args) => expr_mentions(base, name) || args.iter().any(|a| expr_mentions(a, name)),
        ExprKind::TupleLit(items) => items.iter().any(|a| expr_mentions(a, name)),
        // A closure may capture `name`; be conservative.
        ExprKind::Closure(cl) => crate::ast::free_vars(&cl.body, &cl.params).iter().any(|n| n == name),
        ExprKind::Call(_, args) | ExprKind::ArrayLit(args) => args.iter().any(|a| expr_mentions(a, name)),
        ExprKind::StructLit(_, _, fs) => fs.iter().any(|(_, v)| expr_mentions(v, name)),
        ExprKind::Value(b) => crate::ast::free_vars(b, &[]).iter().any(|n| n == name),
        ExprKind::CallValue(callee, args) => expr_mentions(callee, name) || args.iter().any(|a| expr_mentions(a, name)),
        _ => false,
    }
}

/// True when `root` appears anywhere in `e` except as the argument of `len`.
fn uses_root_outside_len(e: &Expr, root: &str) -> bool {
    match &e.kind {
        ExprKind::Var(n) => n == root,
        // Inside `len(...)` the root is only measured, never read.
        ExprKind::Call(name, _) if name == "len" => false,
        ExprKind::Call(_, args) | ExprKind::ArrayLit(args) => args.iter().any(|a| uses_root_outside_len(a, root)),
        ExprKind::Unary(_, x) | ExprKind::Cast(x, _) | ExprKind::Check(x, _) | ExprKind::ArrayRepeat(x, _) | ExprKind::Borrow(x, _) => {
            uses_root_outside_len(x, root)
        }
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
            uses_root_outside_len(a, root) || uses_root_outside_len(b, root)
        }
        ExprKind::Field(a, _) => uses_root_outside_len(a, root),
        ExprKind::MethodCall(base, _, args) => {
            uses_root_outside_len(base, root) || args.iter().any(|a| uses_root_outside_len(a, root))
        }
        ExprKind::CallValue(callee, args) => {
            uses_root_outside_len(callee, root) || args.iter().any(|a| uses_root_outside_len(a, root))
        }
        ExprKind::StructLit(_, _, fs) => fs.iter().any(|(_, v)| uses_root_outside_len(v, root)),
        ExprKind::TupleLit(items) => items.iter().any(|v| uses_root_outside_len(v, root)),
        ExprKind::Closure(_) | ExprKind::Value(_) => expr_mentions(e, root),
        _ => false,
    }
}

/// Flattens `Or` patterns into their alternatives.
fn pattern_alts(pat: &Pattern) -> Vec<&Pattern> {
    let mut out = Vec::new();
    fn go<'a>(p: &'a Pattern, out: &mut Vec<&'a Pattern>) {
        match p {
            Pattern::Or(alts) => {
                for a in alts {
                    go(a, out);
                }
            }
            other => out.push(other),
        }
    }
    go(pat, &mut out);
    out
}

/// The indexes inside a place, outermost container first.
fn place_indexes(e: &Expr) -> Vec<&Expr> {
    match &e.kind {
        ExprKind::Field(base, _) => place_indexes(base),
        ExprKind::Index(base, idx) => {
            let mut out = place_indexes(base);
            out.push(idx);
            out
        }
        _ => Vec::new(),
    }
}

fn root_var(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Var(n) => Some(n),
        ExprKind::Index(b, _) | ExprKind::Field(b, _) => root_var(b),
        _ => None,
    }
}

/// Where each part of a loop starts.
fn red_identity(op: BinOp) -> &'static str {
    match op {
        BinOp::Mul => "INT64_C(1)",
        BinOp::BitAnd => "INT64_C(-1)",
        _ => "INT64_C(0)",
    }
}

impl<'a> CGen<'a> {
    fn serial_while(&mut self, cond: &'a Expr, body: &'a Block, out: &mut String) -> Result<(), String> {
        // A loop condition is evaluated on every iteration, so its temporaries
        // are declared and dropped inside the loop head, not hoisted out.
        self.hoist_stack.push(HoistFrame::default());
        let saved = self.hoist_enabled;
        self.hoist_enabled = true;
        let c = self.expr(cond, Some(&Type::Bool));
        self.hoist_enabled = saved;
        let frame = self.hoist_stack.pop().unwrap();
        let c = c?;

        // Loop labels: `break`/`continue` inside a `match` (a C `switch`)
        // must target the loop, not the switch, and must drop locals first.
        self.tmp_counter += 1;
        let loop_id = self.tmp_counter;
        self.loop_stack.push((self.locals.len(), self.hoist_stack.len(), loop_id));
        let result = (|| -> Result<(), String> {
            // A `goto` must not jump over the declaration of a variable that has a cleanup.
            if frame.decls.is_empty() {
                let _ = writeln!(out, "        while ({}) {{ {{", c);
                self.block_into_inline(body, out)?;
                let _ = writeln!(out, "            }} __saanru_continue_{}: ;", loop_id);
                out.push_str("        }\n");
                return Ok(());
            }
            out.push_str("        while (1) {\n");
            for t in &frame.decls {
                let _ = writeln!(out, "            {}", t.declared());
            }
            let _ = writeln!(out, "            bool __c = {};", c);
            for end in frame.drops.iter().rev() {
                let _ = writeln!(out, "            {}", end);
            }
            out.push_str("            if (!__c) break; {\n");
            self.block_into_inline(body, out)?;
            let _ = writeln!(out, "            }} __saanru_continue_{}: ;", loop_id);
            out.push_str("        }\n");
            Ok(())
        })();
        self.loop_stack.pop();
        result?;
        let _ = writeln!(out, "        __saanru_break_{}: ;", loop_id);
        Ok(())
    }

    /// Drops locals and hoisted temporaries declared inside the innermost loop
    /// (used before `break` / `continue` jump out of it).
fn emit_loop_exit_drops(&mut self, out: &mut String) -> Result<(), String> {
        let (locals_depth, hoist_depth, _) = match self.loop_stack.last().cloned() {
            Some(x) => x,
            None => return Ok(()),
        };
        for scope in self.finalizers.iter().skip(locals_depth).rev() {
            for f in scope.iter().rev() {
                let _ = writeln!(out, "            {}", f);
            }
        }
        for frame in self.hoist_stack.iter().skip(hoist_depth).rev() {
            for drop in frame.drops.iter().rev().chain(frame.pending.iter().rev()) {
                let _ = writeln!(out, "            {}", drop);
            }
        }
        self.drop_scopes(locals_depth, out, None)
    }

    fn count_reads(&self, e: &Expr, facts: &mut Facts) {
        match &e.kind {
            ExprKind::Var(n) => *facts.reads.entry(n.clone()).or_insert(0) += 1,
            ExprKind::Call(name, args) if matches!(name.as_str(), "buffer_set" | "buffer_get") => {
                let place = if let ExprKind::Borrow(x, _) = &args[0].kind { x } else { &args[0] };
                match (&place.kind, root_var(place)) {
                    // Like `a[i] = v` and `a[i]`.
                    (ExprKind::Var(root), _) => {
                        if name == "buffer_get" {
                            facts.index_reads.push((root.clone(), args[1].clone()));
                            self.count_reads(place, facts);
                        } else if !facts.declared.contains(root) {
                            *facts.writes.entry(root.clone()).or_insert(0) += 1;
                            facts.disjoint.push((root.clone(), args[1].clone()));
                        }
                    }
                    (_, Some(root)) => {
                        facts.bad_write |= name == "buffer_set" && !facts.declared.contains(root);
                        self.count_reads(place, facts);
                    }
                    _ => self.count_reads(place, facts),
                }
                for a in &args[1..] {
                    self.count_reads(a, facts);
                }
            }
            ExprKind::Call(name, args) => {
                if is_effectful_builtin(name) || self.impure.contains(name) {
                    facts.effect = true;
                } else if !self.checked.fns.contains_key(name.as_str()) && !is_pure_builtin(name) {
                    // A call through a function value: unknown code runs, and
                    // the callee is itself read.
                    facts.effect = true;
                    *facts.reads.entry(name.clone()).or_insert(0) += 1;
                }
                for a in args {
                    self.count_reads(a, facts);
                }
            }
            ExprKind::Unary(_, x) | ExprKind::Cast(x, _) | ExprKind::Check(x, _) | ExprKind::ArrayRepeat(x, _) => self.count_reads(x, facts),
            ExprKind::CallValue(callee, args) => {
                // Unknown code runs.
                facts.effect = true;
                self.count_reads(callee, facts);
                for a in args {
                    self.count_reads(a, facts);
                }
            }
            ExprKind::TupleLit(items) => {
                for a in items {
                    self.count_reads(a, facts);
                }
            }
            ExprKind::Closure(cl) => {
                // Creating a closure reads its captured variables.
                for n in crate::ast::free_vars(&cl.body, &cl.params) {
                    *facts.reads.entry(n).or_insert(0) += 1;
                }
            }
            ExprKind::MethodCall(base, _, args) => {
                // A method may write through `&mut self`, so treat the
                // receiver as a potential write unless it is loop-local.
                if let Some(root) = root_var(base) {
                    if !facts.declared.contains(root) {
                        facts.bad_write = true;
                    }
                }
                self.count_reads(base, facts);
                for a in args {
                    self.count_reads(a, facts);
                }
            }
            ExprKind::Borrow(x, m) => {
                if *m {
                    if let Some(root) = root_var(x) {
                        if !facts.declared.contains(root) {
                            facts.bad_write = true;
                        }
                    }
                    self.count_place_reads(x, facts);
                } else {
                    self.count_reads(x, facts);
                }
            }
            ExprKind::Binary(_, a, b) => {
                self.count_reads(a, facts);
                self.count_reads(b, facts);
            }
            ExprKind::Index(a, b) => {
                if let ExprKind::Var(root) = &a.kind {
                    facts.index_reads.push((root.clone(), (**b).clone()));
                }
                self.count_reads(a, facts);
                self.count_reads(b, facts);
            }
            ExprKind::Field(a, _) => self.count_reads(a, facts),
            ExprKind::StructLit(_, _, fs) => {
                for (_, v) in fs {
                    self.count_reads(v, facts);
                }
            }
            ExprKind::ArrayLit(es) => {
                for x in es {
                    self.count_reads(x, facts);
                }
            }
            // Statements inside an expression: not worth splitting up.
            ExprKind::Value(_) => facts.control = true,
            _ => {}
        }
    }

    fn count_place_reads(&self, e: &Expr, facts: &mut Facts) {
        match &e.kind {
            ExprKind::Index(b, i) => {
                self.count_reads(i, facts);
                self.count_place_reads(b, facts);
            }
            ExprKind::Field(b, _) => self.count_place_reads(b, facts),
            _ => {}
        }
    }

    fn walk_block_facts(&self, b: &Block, facts: &mut Facts) {
        self.walk_block_facts_at(b, facts, 0);
    }

    fn walk_block_facts_at(&self, b: &Block, facts: &mut Facts, loop_depth: usize) {
        for s in &b.stmts {
            self.walk_stmt_facts_at(s, facts, loop_depth);
        }
    }

    fn walk_stmt_facts_at(&self, s: &Stmt, facts: &mut Facts, loop_depth: usize) {
        match &s.kind {
            StmtKind::Let { name, init, .. } => {
                self.count_reads(init, facts);
                facts.declared.insert(name.clone());
            }
            StmtKind::Assign { target, value } => {
                match &target.kind {
                    ExprKind::Var(v) => {
                        let (op, rhs_reads, rhs_one) = match &value.kind {
                            ExprKind::Binary(op, l, r) if matches!(&l.kind, ExprKind::Var(n) if n == v) => {
                                (Some(*op), expr_mentions(r, v), matches!(r.kind, ExprKind::Int(1)))
                            }
                            _ => (None, expr_mentions(value, v), false),
                        };
                        facts.shapes.push(Shape { var: v.clone(), op, key: value as *const Expr as usize, rhs_reads, rhs_one });
                        *facts.writes.entry(v.clone()).or_insert(0) += 1;
                    }
                    _ => {
                        if let Some(root) = root_var(target) {
                            *facts.writes.entry(root.to_string()).or_insert(0) += 1;
                            if !facts.declared.contains(root) {
                                // `a[i] = v` is a candidate for a disjoint parallel
                                // write; anything else is a real dependency.
                                match &target.kind {
                                    ExprKind::Index(base, idx) if matches!(&base.kind, ExprKind::Var(n) if n == root) => {
                                        facts.disjoint.push((root.to_string(), (**idx).clone()));
                                    }
                                    _ => facts.bad_write = true,
                                }
                            }
                        }
                        self.count_place_reads(target, facts);
                    }
                }
                self.count_reads(value, facts);
            }
            StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) => self.count_reads(e, facts),
            StmtKind::Return(v) => {
                facts.control = true;
                if let Some(e) = v {
                    self.count_reads(e, facts);
                }
            }
            StmtKind::If { cond, then_block, else_block } => {
                self.count_reads(cond, facts);
                self.walk_block_facts_at(then_block, facts, loop_depth);
                if let Some(eb) = else_block {
                    self.walk_block_facts_at(eb, facts, loop_depth);
                }
            }
            StmtKind::While { cond, body, .. } => {
                self.count_reads(cond, facts);
                self.walk_block_facts_at(body, facts, loop_depth + 1);
            }
            // break/continue inside a nested loop cannot leave the loop being
            // analysed; `return` always can.
            StmtKind::Break | StmtKind::Continue => {
                if loop_depth == 0 {
                    facts.control = true;
                }
            }
            StmtKind::Block(b) => self.walk_block_facts_at(b, facts, loop_depth),
            StmtKind::Match { scrutinee, arms } => {
                self.count_reads(scrutinee, facts);
                for arm in arms {
                    for b in arm.pattern.binding_names() {
                        facts.declared.insert(b);
                    }
                    self.walk_block_facts_at(&arm.body, facts, loop_depth);
                }
            }
        }
    }

    fn plan_parallel<'x>(&self, cond: &'x Expr, body: &'x Block) -> Option<Plan<'x>> {
        let (ind, bound) = match &cond.kind {
            ExprKind::Binary(BinOp::Lt, l, r) => match &l.kind {
                ExprKind::Var(i) => (i.clone(), r.as_ref()),
                _ => return None,
            },
            _ => return None,
        };
        let counts = |t: &Type| t.is_integer() && *t != Type::U64;
        if !counts(&self.local_ty(&ind)?) || self.type_of(bound) == Type::U64 {
            return None;
        }

        let mut facts = Facts::default();
        self.count_reads(cond, &mut facts);
        if facts.control {
            return None;
        }
        let mut facts = Facts::default();
        self.walk_block_facts(body, &mut facts);
        if facts.control || facts.effect || facts.bad_write {
            return None;
        }

        let written: Vec<String> =
            facts.writes.keys().filter(|v| !facts.declared.contains(*v)).cloned().collect();

        // Induction variable: exactly one write, exactly `i = i + 1`.
        if *facts.writes.get(&ind).unwrap_or(&0) != 1 {
            return None;
        }
        let ind_shapes: Vec<&Shape> = facts.shapes.iter().filter(|s| s.var == ind).collect();
        if ind_shapes.len() != 1 {
            return None;
        }
        let sh = ind_shapes[0];
        if sh.op != Some(BinOp::Add) || !sh.rhs_one || sh.rhs_reads {
            return None;
        }

        let mut reductions = Vec::new();
        let mut disjoint_roots: Vec<String> = Vec::new();
        for v in &written {
            if *v == ind {
                continue;
            }
            let cands: Vec<&(String, Expr)> = facts.disjoint.iter().filter(|(r, _)| r == v).collect();
            if !cands.is_empty() {
                // Every write must index by the induction variable, nothing
                // else may touch the root, and it must be a handle so worker
                // threads share the storage instead of copying it.
                let handle = matches!(self.local_ty(v), Some(Type::Ref(_, true)) | Some(Type::App(_, _)));
                // Reads of the same element `a[i]` stay within the iteration;
                // any other access to the root could race with another thread.
                let indexed_reads: Vec<&Expr> =
                    facts.index_reads.iter().filter(|(r, _)| r == v).map(|(_, i)| i).collect();
                let reads_are_same_index = *facts.reads.get(v).unwrap_or(&0) == indexed_reads.len()
                    && indexed_reads.iter().all(|i| matches!(&i.kind, ExprKind::Var(n) if n == &ind));
                let ok = handle
                    && cands.iter().all(|(_, idx)| matches!(&idx.kind, ExprKind::Var(n) if n == &ind))
                    && reads_are_same_index
                    && *facts.writes.get(v).unwrap_or(&0) == cands.len();
                if !ok {
                    return None;
                }
                disjoint_roots.push(v.clone());
                continue;
            }
            if self.local_ty(v)? != Type::I64 {
                return None;
            }
            let shapes: Vec<&Shape> = facts.shapes.iter().filter(|s| s.var == *v).collect();
            if shapes.is_empty() {
                return None;
            }
            let op = shapes[0].op?;
            if !matches!(op, BinOp::Add | BinOp::Mul | BinOp::BitAnd | BinOp::BitOr) {
                return None;
            }
            if shapes.iter().any(|s| s.op != Some(op) || s.rhs_reads) {
                return None;
            }
            // Every read of the variable must be the one inside its own
            // reduction assignment; otherwise the value feeds something else.
            if *facts.reads.get(v).unwrap_or(&0) != shapes.len() {
                return None;
            }
            let checks = self.opts.check_contracts || self.opts.bounds_checks;
            let open = checks && matches!(op, BinOp::Add | BinOp::Mul) && shapes.iter().any(|s| !self.checked.proved_arith.contains(&s.key));
            reductions.push((v.clone(), op, open));
        }
        // One thread may have to run the loop again, so an element must not come from what it was.
        if reductions.iter().any(|(_, _, open)| *open) && disjoint_roots.iter().any(|root| facts.index_reads.iter().any(|(r, _)| r == root)) {
            return None;
        }

        // The bound is evaluated once, so it must not depend on anything the
        // loop writes. A disjointly written handle may still appear inside
        // `len(...)`: element writes never change a length.
        let mut bound_facts = Facts::default();
        self.count_reads(bound, &mut bound_facts);
        if bound_facts.effect {
            return None;
        }
        for v in bound_facts.reads.keys() {
            if !written.contains(v) {
                continue;
            }
            if !disjoint_roots.contains(v) || uses_root_outside_len(bound, v) {
                return None;
            }
        }

        // Shadowing an outer local inside the loop makes the flat analysis
        // unsound, so refuse it.
        for name in &facts.declared {
            if self.local_ty(name).is_some() {
                return None;
            }
        }

        let mut captured = Vec::new();
        for (name, count) in &facts.reads {
            if *count == 0 || written.contains(name) || facts.declared.contains(name) || *name == ind {
                continue;
            }
            let ty = match self.local_ty(name) {
                Some(t) => t,
                None => {
                    if self.consts.contains_key(name) {
                        continue;
                    }
                    return None;
                }
            };
            captured.push((name.clone(), ty));
        }
        // Iterations only read what is not theirs alone.
        for (name, ty) in &captured {
            let writable = matches!(ty, Type::Ref(_, true)) || self.sharing.has_handle(ty);
            if writable && !self.sharing.only_reads(&body.stmts, name, ty) {
                return None;
            }
        }
        for name in &disjoint_roots {
            let ty = self.local_ty(name)?;
            captured.push((name.clone(), ty));
        }
        captured.sort_by(|a, b| a.0.cmp(&b.0));
        captured.dedup_by(|a, b| a.0 == b.0);
        // Worker threads would need to clone and drop owning captures; until
        // then such loops stay serial, which is always sound.
        if captured.iter().any(|(_, t)| self.owns(t)) {
            return None;
        }

        Some(Plan { ind, bound, cond, body, captured, reductions, written: disjoint_roots })
    }

    fn gen_parallel(&mut self, plan: &Plan<'a>, out: &mut String) -> Result<(), String> {
        let k = self.par_counter;
        self.par_counter += 1;

        // Body, generated once and reused by the worker and the serial path.
        self.in_parallel_body = true;
        self.shared_sums = plan.reductions.iter().map(|(name, _, open)| (name.clone(), *open)).collect();
        let forking = std::mem::replace(&mut self.forking, false);
        let mut body_code = String::new();
        self.push_scope();
        for s in &plan.body.stmts {
            self.stmt_into(s, &mut body_code)?;
        }
        if !crate::check::always_returns(plan.body) {
            self.emit_scope_end(&mut body_code, "            ")?;
        }
        self.pop_scope();
        self.in_parallel_body = false;
        self.shared_sums.clear();
        self.forking = forking;

        let ind = plan.ind.clone();
        let again = plan.reductions.iter().any(|(_, _, open)| *open);
        // Before all that uses it, which may be a closure.
        let mut w = String::from("typedef struct {\n    int64_t start;\n    int64_t end;\n");
        for (name, ty) in &plan.captured {
            let ct = self.reg.ctype(ty);
            w.push_str(&format!("    {}{} cap_{};\n", ct, if is_wide(ty) { "*" } else { "" }, name));
        }
        for (name, _, open) in &plan.reductions {
            let _ = writeln!(w, "    int64_t acc_{name};");
            if *open { let _ = writeln!(w, "    uint64_t seen_{name};"); }
        }
        w.push_str("    saanru_loop_error error;\n");
        w.push_str(&format!("}} saanru_par_{}_task;\n", k));
        let _ = writeln!(w, "static void saanru_par_{k}_part(void* arg);\nstatic void* saanru_par_{k}_worker(void* arg);");
        self.protos.push_str(&w);
        w.clear();
        w.push_str(&format!("static void saanru_par_{}_part(void* arg) {{\n", k));
        w.push_str(&format!("    saanru_par_{0}_task* t = (saanru_par_{0}_task*)arg;\n", k));
        w.push_str(&format!("    int64_t v_{} = t->start;\n", ind));
        for (name, ty) in &plan.captured {
            w.push_str(&format!("    {} v_{} = {}t->cap_{};\n", self.reg.ctype(ty), name, if is_wide(ty) { "*" } else { "" }, name));
        }
        for (name, op, open) in &plan.reductions {
            let _ = writeln!(w, "    int64_t v_{} = {};", name, red_identity(*op));
            if *open { let _ = writeln!(w, "    uint64_t __seen_{name} = 0;"); }
        }
        w.push_str(&format!("    while (v_{} < t->end) {{\n", ind));
        w.push_str(&body_code);
        w.push_str("    }\n");
        for (name, _, open) in &plan.reductions {
            w.push_str(&format!("    t->acc_{} = v_{};\n", name, name));
            if *open { let _ = writeln!(w, "    t->seen_{name} = __seen_{name};"); }
        }
        let _ = writeln!(w, "}}\nstatic void* saanru_par_{k}_worker(void* arg) {{\n    SAANRU_THREAD_GUARD();\n    saanru_loop_run(saanru_par_{k}_part, arg, &((saanru_par_{k}_task*)arg)->error);\n    return NULL;\n}}\n");
        self.workers.push_str(&w);

        let bound_code = self.self_contained(plan.bound, &Type::I64)?;
        let cond_code = self.self_contained(plan.cond, &Type::Bool)?;
        out.push_str("        {\n");
        out.push_str(&format!("            int64_t __start_{0} = v_{1};\n", k, ind));
        out.push_str(&format!("            int64_t __end_{0} = {1};\n", k, bound_code));
        out.push_str(&format!(
            "            uint64_t __span_{0} = (uint64_t)__end_{0} - (uint64_t)__start_{0};\n",
            k
        ));
        out.push_str(&format!("            int64_t __t_{0} = 1;\n", k));
        out.push_str(&format!(
            "            if (__end_{0} > __start_{0} && __span_{0} >= 64 && __span_{0} <= (UINT64_C(1) << 40)) {{\n",
            k
        ));
        let _ = writeln!(out, "                __t_{k} = {};", if self.block_may_stop(plan.body) { "saanru_thread_count()" } else { "saanru_threads(true)" });
        for name in &plan.written {
            // Reads elsewhere in the loop could reach the same storage.
            let Some(Type::Ref(t, _)) = self.local_ty(name) else { continue };
            if let Some(alone) = self.alone_fn(&t)? {
                out.push_str(&format!("                if (!{}(v_{})) __t_{} = 1;\n", alone, name, k));
            }
        }
        out.push_str(&format!(
            "                if ((uint64_t)__t_{0} > __span_{0}) __t_{0} = (int64_t)__span_{0};\n",
            k
        ));
        out.push_str("            }\n");
        let _ = writeln!(out, "            bool __alone_{k} = __t_{k} <= 1;");
        let _ = writeln!(out, "            if (!__alone_{k}) {{");
        out.push_str(&format!(
            "                saanru_par_{0}_task __tasks_{0}[SAANRU_MAX_THREADS];\n",
            k
        ));
        out.push_str(&format!(
            "                pthread_t __threads_{0}[SAANRU_MAX_THREADS];\n                bool __ran_{0}[SAANRU_MAX_THREADS];\n",
            k
        ));
        out.push_str(&format!("                for (int64_t __j_{0} = 0; __j_{0} < __t_{0}; __j_{0}++) {{\n", k));
        out.push_str(&format!(
            "                    __tasks_{0}[__j_{0}].start = __start_{0} + (int64_t)(__span_{0} * (uint64_t)__j_{0} / (uint64_t)__t_{0});\n",
            k
        ));
        out.push_str(&format!(
            "                    __tasks_{0}[__j_{0}].end = __start_{0} + (int64_t)(__span_{0} * (uint64_t)(__j_{0} + 1) / (uint64_t)__t_{0});\n",
            k
        ));
        for (name, ty) in &plan.captured {
            out.push_str(&format!("                    __tasks_{}[__j_{}].cap_{} = {}v_{};\n", k, k, name, if is_wide(ty) { "&" } else { "" }, name));
        }
        out.push_str(&format!(
            "                    __ran_{0}[__j_{0}] = saanru_thread_new(&__threads_{0}[__j_{0}], saanru_par_{0}_worker, &__tasks_{0}[__j_{0}]) != 0;\n                    if (__ran_{0}[__j_{0}]) saanru_loop_run(saanru_par_{0}_part, &__tasks_{0}[__j_{0}], &__tasks_{0}[__j_{0}].error);\n",
            k
        ));
        out.push_str("                }\n");
        out.push_str(&format!(
            "                for (int64_t __j_{0} = 0; __j_{0} < __t_{0}; __j_{0}++) if (!__ran_{0}[__j_{0}]) pthread_join(__threads_{0}[__j_{0}], NULL);\n",
            k
        ));
        for (name, ..) in &plan.reductions {
            let _ = writeln!(out, "                int64_t __acc_{name} = v_{name};");
        }
        let _ = writeln!(out, "                for (int64_t __j_{k} = 0; __j_{k} < __t_{k}{}; __j_{k}++) {{", if again { format!(" && !__alone_{k}") } else { String::new() });
        let task = format!("__tasks_{k}[__j_{k}]");
        // Without sums that is the error that one thread would have found first. With them, that one may be an overflow.
        if again {
            let _ = writeln!(out, "                    if ({task}.error.failed) __alone_{k} = true;");
        } else {
            let _ = writeln!(out, "                    if ({task}.error.failed) saanru_loop_fail(&{task}.error);");
        }
        for (name, op, open) in &plan.reductions {
            let _ = if *open {
                let add = if *op == BinOp::Mul { "saanru_loop_mul" } else { "saanru_loop_add" };
                writeln!(out, "                    if (!__alone_{k} && !{add}(&__acc_{name}, {task}.acc_{name}, {task}.seen_{name})) __alone_{k} = true;")
            } else {
                let sign = match op { BinOp::Mul => "*", BinOp::BitAnd => "&", BinOp::BitOr => "|", _ => "+" };
                writeln!(out, "                    __acc_{name} = (int64_t)((uint64_t)__acc_{name} {sign} (uint64_t){task}.acc_{name});")
            };
        }
        out.push_str("                }\n");
        if again {
            let _ = writeln!(out, "                for (int64_t __j_{k} = 0; __j_{k} < __t_{k}; __j_{k}++) if ({task}.error.failed) free({task}.error.message);");
            let _ = writeln!(out, "                if (!__alone_{k}) {{");
        } else {
            out.push_str("                {\n");
        }
        for (name, ..) in &plan.reductions {
            let _ = writeln!(out, "                    v_{name} = __acc_{name};");
        }
        let _ = writeln!(out, "                    v_{ind} = __end_{k};\n                }}");
        let _ = writeln!(out, "            }}\n            if (__alone_{k}) {{");
        for (name, _, open) in &plan.reductions {
            if *open { let _ = writeln!(out, "                uint64_t __seen_{name} = 0; (void)__seen_{name};"); }
        }
        let _ = writeln!(out, "                while ({}) {{", cond_code);
        out.push_str(&body_code);
        out.push_str("                }\n");
        out.push_str("            }\n");
        out.push_str("        }\n");
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Heap deallocation: reference-counted heap values with scope-exit drops.
//
// Ownership model in generated C:
//   * Every variable of an owning type (String, Buffer<T>, closure, or an
//     aggregate containing one) owns one heap reference.
//   * Transferring a value into a variable, argument, field, element or return
//     clones it when the source is a place; fresh expression results already
//     own their reference.
//   * Scope exit, assignment and return drop every owning variable exactly
//     once. Drop helpers zero the value so a second drop is a no-op.
//   * Temporaries inside a single expression are not dropped yet; binding them
//     to a variable makes them managed.
// ---------------------------------------------------------------------------

impl<'a> CGen<'a> {
    /// Element type of an indexable type: an array, or a Vec-like struct
    /// (one with a `buf: Buffer<T>` field).
    fn indexable_elem_of(&self, t: &Type) -> Option<Type> {
        crate::check::indexable_elem(t, &self.checked.structs)
    }

    /// Whether values of this type own heap memory.
    fn owns(&self, t: &Type) -> bool {
        self.holds(t, false, &mut HashSet::new(), &|t| match t {
            Type::String | Type::CStr | Type::Fn(..) | Type::Foreign(_) => true,
            Type::App(base, _) => base == "Buffer",
            Type::Dyn(tr) => self.dyn_impls.get(tr).is_some_and(|impls| impls.iter().any(|n| self.owns(&type_from_name(n)))),
            Type::Named(n) => self.boxed.iter().any(|(e, _, _)| e == n) || self.checked.opaque.contains_key(n),
            _ => false,
        })
    }

    /// The function that makes Saanru the owner of a pointer from C, for an `extern type`.
    fn taken_fn(&mut self, n: &str) -> String {
        let name = format!("saanru_taken_{}", mangle(n));
        if self.emitted_clone.insert(name.clone()) {
            let ct = self.reg.ctype(&Type::Named(n.to_string()));
            let owners = if self.checked.opaque[n].clone.is_none() { ", saanru_hdr_alloc(0)" } else { "" };
            let _ = writeln!(self.protos, "static {ct} {name}(void* p);");
            let _ = writeln!(self.closures, "static {ct} {name}(void* p) {{ {ct} v = {{ p{owners} }}; return v; }}");
        }
        name
    }

    /// What to call for the C function that an `extern type` is cloned or dropped with.
    fn keeper(&mut self, symbol: &str) -> String {
        if in_runtime(symbol) {
            return symbol.to_string();
        }
        let name = keeper_name(symbol);
        if self.emitted_drop.insert(name.clone()) {
            let _ = writeln!(self.protos, "extern void {}(void* p) SAANRU_SYMBOL(\"{}\");", name, symbol);
        }
        name
    }

    /// Fills an array with one value. A loop, since an initializer would list
    /// every element of `[0; 1000000]` in the C source.
    fn repeat_fn(&mut self, t: &Type, elem: &Type, n: usize) -> Result<String, String> {
        let name = format!("saanru_repeat_{}", mangle(&t.to_string()));
        if self.emitted_clone.insert(name.clone()) {
            let ct = self.reg.ctype(t);
            let et = self.reg.ctype(elem);
            let next = self.clone_fn(elem)?.map_or("v".to_string(), |f| format!("{}(v)", f));
            let _ = writeln!(
                self.closures,
                "static inline {ct} {name}({et} v) {{ {ct} a; a.data[0] = v; for (int64_t i = 1; i < {n}; i++) a.data[i] = {next}; return a; }}"
            );
        }
        Ok(name)
    }

    fn clone_fn(&mut self, t: &Type) -> Result<Option<String>, String> {
        if !self.owns(t) {
            return Ok(None);
        }
        let name = format!("saanru_clone_{}", mangle(&t.to_string()));
        if !self.emitted_clone.insert(name.clone()) {
            return Ok(Some(name));
        }
        let ct = self.reg.ctype(t);
        let mut body = String::new();
        match t {
            Type::String => {
                let _ = writeln!(body, "static saanru_string {}(saanru_string v) {{ return saanru_string_clone(v); }}", name);
            }
            Type::CStr => {
                let _ = writeln!(body, "static saanru_cstring {}(saanru_cstring v) {{ saanru_hdr_clone(v.ptr); return v; }}", name);
            }
            Type::Foreign(_) => {
                let _ = writeln!(body, "static {ct} {name}({ct} v) {{ return {ct}_clone(v); }}");
            }
            Type::App(_, _) => {
                let _ = writeln!(body, "static {} {}({} v) {{ saanru_hdr_clone(v.data); return v; }}", ct, name, ct);
            }
            Type::Fn(_, _) => {
                let _ = writeln!(
                    body,
                    "static {} {}({} v) {{ if (v.env) SAANRU_RC_INC((saanru_hdr*)v.env); return v; }}",
                    ct, name, ct
                );
            }
            Type::Dyn(trait_name) => {
                let impls = self.dyn_impls.get(trait_name).cloned().unwrap_or_default();
                let _ = writeln!(body, "static {} {}({} v) {{", ct, name, ct);
                body.push_str("    switch (v.tag) {\n");
                for (i, n) in impls.iter().enumerate() {
                    match self.clone_fn(&type_from_name(n))? {
                        Some(inner) => {
                            let _ = writeln!(body, "    case {}: v.u.f{} = {}(v.u.f{}); break;", i, i, inner, i);
                        }
                        None => {
                            let _ = writeln!(body, "    case {}: break;", i);
                        }
                    }
                }
                body.push_str("    }\n    return v;\n}\n");
            }
            Type::Array(elem, n) => {
                let inner = self.clone_fn(elem)?.unwrap();
                let _ = writeln!(body, "static {} {}({} v) {{", ct, name, ct);
                let _ = writeln!(body, "    for (int64_t i = 0; i < {}; i++) v.data[i] = {}(v.data[i]);", n, inner);
                body.push_str("    return v;\n}\n");
            }
            Type::Tuple(items) => {
                let _ = writeln!(body, "static {} {}({} v) {{", ct, name, ct);
                for (i, it) in items.iter().enumerate() {
                    if let Some(inner) = self.clone_fn(it)? {
                        let _ = writeln!(body, "    v.f{} = {}(v.f{});", i, inner, i);
                    }
                }
                body.push_str("    return v;\n}\n");
            }
            Type::Named(n) if self.checked.opaque.contains_key(n) => {
                let count = match self.checked.opaque[n].clone.clone() {
                    Some(f) => format!("if (v.p) {}(v.p);", self.keeper(&f)),
                    None => "saanru_hdr_clone(v.owners);".to_string(),
                };
                let _ = writeln!(body, "static {ct} {name}({ct} v) {{ {count} return v; }}");
            }
            Type::Named(n) => {
                if let Some(variants) = self.enums.get(n).cloned() {
                    let _ = writeln!(body, "static {} {}({} v) {{", ct, name, ct);
                    body.push_str("    switch (v.tag) {\n");
                    for (vname, payload) in &variants {
                        let _ = writeln!(body, "    case saanru_tag_{}_{}: {{", mangle(n), mangle(vname));
                        for (j, pt) in payload.iter().enumerate() {
                            if self.is_boxed(n, vname, j) {
                                let _ = writeln!(body, "        saanru_hdr_clone(v.u.{}.f{});", mangle(vname), j);
                            } else if let Some(inner) = self.clone_fn(pt)? {
                                let _ = writeln!(
                                    body,
                                    "        v.u.{}.f{} = {}(v.u.{}.f{});",
                                    mangle(vname), j, inner, mangle(vname), j
                                );
                            }
                        }
                        body.push_str("        break;\n    }\n");
                    }
                    body.push_str("    }\n    return v;\n}\n");
                } else {
                    let fields = self.checked.structs.get(n).cloned().unwrap_or_default();
                    let raw = self.extern_structs.contains(n);
                    let _ = writeln!(body, "static {} {}({} v) {{", ct, name, ct);
                    for (fname, ft) in &fields {
                        if let Some(inner) = self.clone_fn(ft)? {
                            let f = if raw { fname.clone() } else { format!("v_{}", fname) };
                            let _ = writeln!(body, "    v.{} = {}(v.{});", f, inner, f);
                        }
                    }
                    body.push_str("    return v;\n}\n");
                }
            }
            _ => {}
        }
        self.closures.push_str(&body);
        Ok(Some(name))
    }

    fn drop_fn(&mut self, t: &Type) -> Result<Option<String>, String> {
        if !self.owns(t) {
            return Ok(None);
        }
        let name = format!("saanru_drop_{}", mangle(&t.to_string()));
        if !self.emitted_drop.insert(name.clone()) {
            return Ok(Some(name));
        }
        let ct = self.reg.ctype(t);
        // A type may contain itself through a `Buffer`.
        let _ = writeln!(self.protos, "static void {}({}* v);", name, ct);
        let mut body = String::new();
        // Most values that a function drops have been given away before. The look that tells
        // costs nothing where the C compiler knows it, and the rest is too long to be inlined.
        let whole = name.clone();
        let look = if matches!(t, Type::Named(_) | Type::Tuple(_)) { self.holds_some(t, "(*v)").filter(|look| look.len() < 500) } else { None };
        let name = if let Some(look) = &look {
            let _ = writeln!(self.protos, "static void {}_rest({}* v);", name, ct);
            let _ = writeln!(body, "static inline void {name}({ct}* v) {{ if ({look}) {name}_rest(v); }}");
            name + "_rest"
        } else {
            name
        };
        match t {
            Type::String => {
                let _ = writeln!(body, "static void {}(saanru_string* v) {{ saanru_drop_string(v); }}", name);
            }
            Type::CStr => {
                let _ = writeln!(body, "static void {}(saanru_cstring* v) {{ saanru_hdr_drop(v->ptr); v->ptr = NULL; }}", name);
            }
            Type::Foreign(_) => {
                let _ = writeln!(body, "static void {name}({ct}* v) {{ {ct}_drop(v); }}");
            }
            Type::App(_, _) => {
                let elem = match t {
                    Type::App(_, args) if args.len() == 1 => Some(args[0].clone()),
                    _ => None,
                };
                let elem_drop = match &elem {
                    Some(el) => self.drop_fn(el)?,
                    None => None,
                };
                let _ = writeln!(body, "static void {}({t}* v) {{", name, t = ct);
                body.push_str("    if (!v->data) return;\n");
                body.push_str("    saanru_hdr* h = ((saanru_hdr*)v->data) - 1;\n");
                body.push_str("    if (SAANRU_RC_DEC(h)) {\n");
                if let Some(ed) = elem_drop {
                    let each = if matches!(elem, Some(Type::String)) { "saanru_string_drop(v->data[i])".to_string() } else { format!("{ed}(&v->data[i])") };
                    let _ = writeln!(body, "        for (int64_t i = 0, n = v->len; i < n; i++) {each};");
                }
                body.push_str("        saanru_free(h);\n    }\n");
                body.push_str("    v->data = NULL;\n    v->len = 0;\n}\n");
            }
            Type::Dyn(trait_name) => {
                let impls = self.dyn_impls.get(trait_name).cloned().unwrap_or_default();
                let _ = writeln!(body, "static void {}({t}* v) {{", name, t = ct);
                body.push_str("    switch (v->tag) {\n");
                for (i, n) in impls.iter().enumerate() {
                    if let Some(inner) = self.drop_fn(&type_from_name(n))? {
                        let _ = writeln!(body, "    case {}: {}(&v->u.f{}); break;", i, inner, i);
                    }
                }
                body.push_str("    }\n}\n");
            }
            Type::Fn(_, _) => {
                let _ = writeln!(body, "static void {}({t}* v) {{", name, t = ct);
                body.push_str("    if (v->env) {\n        saanru_hdr* h = (saanru_hdr*)v->env;\n");
                body.push_str("        if (SAANRU_RC_DEC(h)) v->drop(v->env);\n    }\n");
                body.push_str("    v->env = NULL;\n}\n");
            }
            Type::Array(elem, n) => {
                let inner = self.drop_fn(elem)?;
                let _ = writeln!(body, "static void {}({t}* v) {{", name, t = ct);
                if let Some(inner) = inner {
                    let _ = writeln!(body, "    for (int64_t i = 0; i < {}; i++) {}(&v->data[i]);", n, inner);
                }
                body.push_str("}\n");
            }
            Type::Tuple(items) => {
                let _ = writeln!(body, "static void {}({t}* v) {{", name, t = ct);
                for (i, it) in items.iter().enumerate() {
                    if let Some(inner) = self.drop_fn(it)? {
                        let _ = writeln!(body, "    {}(&v->f{});", inner, i);
                    }
                }
                body.push_str("}\n");
            }
            Type::Named(n) if self.checked.opaque.contains_key(n) => {
                let c = &self.checked.opaque[n];
                let free = self.keeper(&c.drop);
                let _ = writeln!(body, "static void {name}({ct}* v) {{");
                if c.clone.is_some() {
                    let _ = writeln!(body, "    if (v->p) {free}(v->p);\n    v->p = NULL;\n}}");
                } else {
                    let _ = writeln!(
                        body,
                        "    if (!v->owners) return;\n    saanru_hdr* h = (saanru_hdr*)v->owners - 1;\n    if (SAANRU_RC_DEC(h)) {{\n        if (v->p) {free}(v->p);\n        saanru_free(h);\n    }}\n    v->p = v->owners = NULL;\n}}"
                    );
                }
            }
            Type::Named(n) => {
                if let Some(variants) = self.enums.get(n).cloned() {
                    // The last value of its own type is dropped by going round
                    // again, so that a long list needs no deep stack.
                    let again = |v: &str, p: &[Type]| (0..p.len()).rev().find(|j| p[*j] == *t && self.is_boxed(n, v, *j));
                    let rounds: Vec<Option<usize>> = variants.iter().map(|(v, p)| again(v, p)).collect();
                    let loops = rounds.iter().any(|r| r.is_some());
                    let _ = writeln!(body, "static void {}({t}* v) {{", name, t = ct);
                    if loops {
                        let _ = writeln!(body, "    {ct} next;\n    for (;;) {{\n    void* rest = NULL;");
                    }
                    body.push_str("    switch (v->tag) {\n");
                    for ((vname, payload), round) in variants.iter().zip(&rounds) {
                        let _ = writeln!(body, "    case saanru_tag_{}_{}: {{", mangle(n), mangle(vname));
                        for (j, pt) in payload.iter().enumerate() {
                            if *round == Some(j) {
                                let _ = writeln!(body, "        rest = v->u.{0}.f{1}; v->u.{0}.f{1} = NULL;", mangle(vname), j);
                            } else if self.is_boxed(n, vname, j) {
                                let _ = writeln!(body, "        {}(&v->u.{}.f{});", self.box_fn("drop", pt)?, mangle(vname), j);
                            } else if let Some(inner) = self.drop_fn(pt)? {
                                let _ = writeln!(
                                    body,
                                    "        {}(&v->u.{}.f{});",
                                    inner, mangle(vname), j
                                );
                            }
                        }
                        body.push_str("        break;\n    }\n");
                    }
                    body.push_str("    }\n");
                    if loops {
                        let _ = writeln!(
                            body,
                            "    if (!rest) return;\n    saanru_hdr* h = (saanru_hdr*)rest - 1;\n    if (!SAANRU_RC_DEC(h)) return;\n    next = *({ct}*)rest;\n    saanru_free(h);\n    v = &next;\n    }}"
                        );
                    }
                    body.push_str("}\n");
                } else {
                    let fields = self.checked.structs.get(n).cloned().unwrap_or_default();
                    let raw = self.extern_structs.contains(n);
                    let _ = writeln!(body, "static void {}({t}* v) {{", name, t = ct);
                    for (fname, ft) in &fields {
                        if let Some(inner) = self.drop_fn(ft)? {
                            let f = if raw { fname.clone() } else { format!("v_{}", fname) };
                            let _ = writeln!(body, "    {}(&v->{});", inner, f);
                        }
                    }
                    body.push_str("}\n");
                }
            }
            _ => {}
        }
        self.closures.push_str(&body);
        Ok(Some(whole))
    }

    /// C that is false for a value of type `t` at `v` which has nothing to give back, if that is
    /// easy to tell.
    fn holds_some(&self, t: &Type, v: &str) -> Option<String> {
        // Of these parts, whether one does.
        let any = |parts: &mut dyn Iterator<Item = (&Type, String)>| {
            let looks = parts.filter(|(t, _)| self.owns(t)).map(|(t, v)| self.holds_some(t, &v)).collect::<Option<Vec<_>>>()?;
            Some(if looks.is_empty() { "0".to_string() } else { looks.join(" || ") })
        };
        match t {
            Type::String | Type::CStr => Some(format!("{}.ptr", v)),
            Type::App(..) => Some(format!("{}.data", v)),
            Type::Fn(..) => Some(format!("{}.env", v)),
            Type::Tuple(items) => any(&mut items.iter().enumerate().map(|(i, t)| (t, format!("{}.f{}", v, i)))),
            Type::Named(n) => {
                if let Some(c) = self.checked.opaque.get(n) {
                    return Some(format!("{}.{}", v, if c.clone.is_some() { "p" } else { "owners" }));
                }
                let Some(variants) = self.enums.get(n) else {
                    let raw = if self.extern_structs.contains(n) { "" } else { "v_" };
                    return any(&mut self.checked.structs.get(n)?.iter().map(|(f, t)| (t, format!("{}.{}{}", v, raw, f))));
                };
                let mut looks = Vec::new();
                for (variant, payload) in variants {
                    if (0..payload.len()).any(|j| self.is_boxed(n, variant, j)) {
                        looks.push(format!("{}.tag == saanru_tag_{}_{}", v, mangle(n), mangle(variant)));
                        continue;
                    }
                    let inside = any(&mut payload.iter().enumerate().map(|(j, t)| (t, format!("{}.u.{}.f{}", v, mangle(variant), j))))?;
                    if inside != "0" {
                        looks.push(format!("{}.tag == saanru_tag_{}_{} && ({})", v, mangle(n), mangle(variant), inside));
                    }
                }
                Some(if looks.is_empty() { "0".to_string() } else { looks.iter().map(|x| format!("({})", x)).collect::<Vec<_>>().join(" || ") })
            }
            _ => None,
        }
    }

    /// Which values a statement can hand over. A string that two values share is
    /// copied when one of them grows, so `out = str_push(out, s)` must not share.
    fn takes_of(&self, s: &Stmt) -> HashSet<usize> {
        let Some(value) = s.taking() else { return HashSet::new() };
        if self.in_closure || self.in_parallel_body {
            return HashSet::new();
        }
        let address = |e: &Expr| e as *const Expr as usize;
        // What a value or closure in the statement reads, or writes, stays where it is.
        let parts = Parts::of(value);
        let target = if let StmtKind::Assign { target, .. } = &s.kind { target.path() } else { None };
        let place = target.filter(|p| {
            let root = p.split('.').next().unwrap_or(p);
            self.local_ty(root).is_some_and(|t| self.opts.library.is_none() || !matches!(t, Type::Ref(..))) && parts.once(p)
        });
        // A call takes what it is given when all of it is there. But what a part of it takes is
        // gone when the next part leaves the statement, and a place has to keep its value then.
        let leaves = value.values().into_iter().any(|b| b.stmts.iter().any(crate::check::may_leave));
        let last = |e: &Expr| matches!(&value.kind, ExprKind::Call(_, args) if args.iter().any(|a| address(a) == address(e)));
        parts.all.iter()
            .filter(|e| match &e.kind {
                // `Waits::moves` of the interpreter has the same ones.
                ExprKind::Var(n) if self.checked.moves.contains(&address(e)) => {
                    self.local_ty(n).is_some_and(|t| self.owns(&t)) && parts.once(n) && !self.kept.contains(n)
                }
                _ => false,
            } || matches!(e.kind, ExprKind::Var(_) | ExprKind::Field(..))
                && matches!(self.type_of(e), Type::String | Type::App(..))
                && place.is_some() && place == e.path()
                && (!leaves || last(e)))
            .map(|e| address(e))
            .collect()
    }

    /// What `target = value` appends to the text that `target` has, if that is all it does: then
    /// the text can grow where it is.
    fn appended(&self, target: &Expr, value: &'a Expr) -> Option<&'a Expr> {
        match &value.kind {
            ExprKind::Call(name, args) if name == "str_push" && !self.checked.fns.contains_key(name) => match args.as_slice() {
                [text, part] if self.takes.contains(&(text as *const Expr as usize)) && text.path().is_some() && text.path() == target.path() => Some(part),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether the arms bind all that a value of this enum can own.
    fn takes_all(&self, name: &str, variants: &[(String, Vec<Type>)], arms: &[MatchArm]) -> bool {
        let alts: Vec<&Pattern> = arms.iter().flat_map(|a| pattern_alts(&a.pattern)).collect();
        variants.iter().all(|(v, payload)| {
            let bound = alts.iter().find_map(|p| match p {
                Pattern::Variant { variant, parts, .. } if variant == v => Some(parts),
                _ => None,
            });
            payload.iter().enumerate().all(|(j, t)| !self.owns(t) || !self.is_boxed(name, v, j) && bound.and_then(|b| b.get(j)).is_some_and(|b| !matches!(b, Pattern::Wildcard)))
        })
    }

    /// Whether `e` is text that needs no storage of its own for who only looks at it: a part of
    /// a text that stays as it is until the statement ends, or the digits of a number.
    fn is_view(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Call(name, args) if self.hoist_enabled && !self.hoist_stack.is_empty() && !self.checked.fns.contains_key(name) => match name.as_str() {
                "str_slice" | "str_raw_slice" | "str_trim" => args.first().is_some_and(|text| self.rests(text)),
                "int_to_str" => true,
                crate::ast::SHOW => args.len() == 1 && (self.type_of(&args[0]).is_integer() || self.type_of(&args[0]) == Type::Bool),
                _ => false,
            },
            _ => false,
        }
    }

    fn rests(&self, text: &Expr) -> bool {
        let mut place = text;
        while let ExprKind::Field(x, _) = &place.kind {
            place = x;
        }
        match (&text.kind, &place.kind) {
            (ExprKind::Str(_), _) => true,
            // A `str` shows text that nobody changes as long as it is there.
            (_, ExprKind::Var(n)) => match self.type_of(text) {
                Type::Str => true,
                Type::String => self.local_ty(n).is_some() && text.path().is_some_and(|p| !self.may_lose(n, &p)),
                _ => false,
            },
            _ => self.is_view(text),
        }
    }

    /// Whether the statement being generated may write `place`, the variable `name` or a field
    /// of it, or give it away.
    fn may_lose(&self, name: &str, place: &str) -> bool {
        let Some(s) = self.current else { return true };
        let (mut all, mut changed) = (Vec::new(), Vec::new());
        for e in crate::range::stmt_exprs(s) {
            parts_of(e, &mut all, &mut changed);
            self.checked.writes(e, &mut changed);
        }
        if let StmtKind::Assign { target, .. } = &s.kind {
            changed.extend(target.path().or(root_var(target).map(str::to_string)));
        }
        let is_it = |e: &Expr| matches!(&e.kind, ExprKind::Var(n) if n == name);
        // A `&mut` parameter is handed on by its name alone.
        let handed_on = |e: &Expr| match &e.kind {
            ExprKind::Call(_, args) | ExprKind::CallValue(_, args) | ExprKind::MethodCall(_, _, args) => args.iter().any(is_it),
            _ => false,
        };
        let writes = matches!(self.local_ty(name), Some(Type::Ref(_, true)));
        changed.iter().any(|p| crate::ast::overlap(p, place))
            || all.iter().any(|e| is_it(e) && self.checked.moves.contains(&(*e as *const Expr as usize)) || writes && handed_on(e))
    }

    /// True when reading `e` borrows existing storage instead of producing a
    /// fresh owned value.
    /// Variables, struct/tuple fields and array elements are places;
    /// a `Vec` element (`v[i]`) is an owned copy returned by the buffer helper.
    fn is_place_read(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Var(_) => true,
            // Also of a temporary: `lvalue` gives it storage for the statement.
            ExprKind::Field(..) => true,
            ExprKind::Index(base, _) => matches!(self.type_of(base), Type::Array(..)),
            _ => false,
        }
    }

    /// Evaluates an expression as an owned value of `expected` type: clones
    /// when the expression is a place whose storage stays owned elsewhere.
    fn owned_expr(&mut self, e: &'a Expr, expected: &Type) -> Result<String, String> {
        let t = self.type_of(e);
        if self.owns(&t) && !self.owns(expected) {
            // An owned value for something that only borrows (e.g. `str`).
            return self.borrowed_expr(e, Some(expected));
        }
        let mut code = self.expr(e, Some(expected))?;
        let last = matches!(&e.kind, ExprKind::Var(n) if n == TRY_BINDING) || self.takes.contains(&(e as *const Expr as usize));
        if last && self.owns(&t) {
            // Its only read, so it moves.
            self.given.insert(e as *const Expr as usize);
            code = moved(&self.reg.ctype(&t), &code);
        } else if self.owns(&t) && self.is_place_read(e) {
            // Clone the source value (if it owns memory) before coercing,
            // so wrapping a concrete value into `dyn Trait` keeps its own ref.
            if let Some(clone) = self.clone_fn(&t)? {
                code = format!("{}({})", clone, code);
            }
            if self.spilled(e) {
                code = self.hoist_moved(&t, code)?;
            }
        }
        if self.held.contains(&(e as *const Expr as usize)) && self.owns(&t) && (last || !self.spilled(e)) && !self.hoist_stack.is_empty() {
            // `buffer_empty()` alone does not say of what.
            let of = if matches!(&t, Type::App(_, ts) if ts.contains(&Type::Never)) { expected } else { &t };
            code = self.hoist_moved(of, code)?;
        }
        Ok(self.coerce(code, &t, expected))
    }

    /// What the declaration of a C variable that owns a `t` ends with. An error that the
    /// program catches leaves the function where it is, without the drops at its ends. The C
    /// compiler knows what every call would leave, and has that dropped on the way: see
    /// `saanru_task_stop`. So a value that something owns is in such a variable whenever an
    /// error can come up, and a variable that gave its value away has only zeros.
    fn owner(&mut self, t: &Type) -> Result<String, String> {
        if !self.unwinds {
            return Ok(String::new());
        }
        let Some(drop) = self.drop_fn(t)? else { return Ok(String::new()) };
        let Some(look) = self.quick_look(t) else { return Ok(format!(" SAANRU_OWNER({drop})")) };
        let name = drop.replacen("saanru_drop_", "saanru_undo_", 1);
        if self.emitted_drop.insert(name.clone()) {
            // Where a function ends as it should the C compiler knows that nothing is left.
            let ct = self.reg.ctype(t);
            let _ = writeln!(self.protos, "static inline void {name}({ct}* v) {{ if ({look}) {drop}(v); }}");
        }
        Ok(format!(" SAANRU_OWNER({name})"))
    }

    /// `holds_some`, if it is short.
    fn quick_look(&self, t: &Type) -> Option<String> {
        self.holds_some(t, "(*v)").filter(|look| look.len() < 500)
    }

    /// C for the value in the variable `name`, which somebody else owns from here on.
    fn handed(&mut self, t: &Type, name: &str) -> String {
        if self.unwinds && self.owns(t) { moved(&self.reg.ctype(t), name) } else { name.to_string() }
    }

    /// The statements that drop what the variable `name` has.
    fn drop_of(&mut self, t: &Type, name: &str) -> Result<Option<String>, String> {
        let Some(drop) = self.drop_fn(t)? else { return Ok(None) };
        Ok(Some(format!("{drop}(&{name});{}", self.emptied(t, name, false))))
    }

    /// After a drop of the variable `name`, or instead of it at the `end` of the program: says
    /// that nothing is left in it.
    fn emptied(&mut self, t: &Type, name: &str, end: bool) -> String {
        if self.unwinds && (end || self.quick_look(t).is_some()) { format!(" {name} = ({}){{0}};", self.reg.ctype(t)) } else { String::new() }
    }

    /// A parameter as C has it, and what the function begins with: C knows no cleanup for
    /// parameters.
    fn parameter(&mut self, t: &Type, name: &str) -> Result<(String, String), String> {
        let (ct, owner) = (self.reg.ctype(t), self.owner(t)?);
        Ok(if owner.is_empty() { (format!("{ct} {name}"), String::new()) } else { (format!("{ct} given_{name}"), format!("    {ct} {name}{owner} = given_{name};\n")) })
    }

    fn parameters(&mut self, params: &[(String, Type)]) -> Result<(Vec<String>, String), String> {
        let all = params.iter().map(|(n, t)| self.parameter(t, &format!("v_{n}"))).collect::<Result<Vec<_>, _>>()?;
        Ok((all.iter().map(|(param, _)| param.clone()).collect(), all.into_iter().map(|(_, entry)| entry).collect()))
    }

    /// Like `hoist`, for a value the surrounding expression is going to take.
    fn hoist_moved(&mut self, t: &Type, init: String) -> Result<String, String> {
        let name = self.hoist_named(t, init)?;
        if self.drop_fn(t)?.is_some() {
            if let Some(f) = self.hoist_stack.last_mut() {
                f.pending.extend(f.drops.pop());
            }
        }
        Ok(self.handed(t, &name))
    }

    /// Binds an owning expression to a hidden temporary of the current
    /// statement; the temporary is dropped once the statement finishes.
    fn hoist(&mut self, t: &Type, init: String) -> Option<String> {
        if self.hoist_stack.is_empty() {
            return None;
        }
        self.hoist_named(t, init).ok()
    }

    fn hoist_named(&mut self, t: &Type, init: String) -> Result<String, String> {
        if self.hoist_stack.is_empty() {
            return Err("internal: hoist outside a statement".to_string());
        }
        self.tmp_counter += 1;
        let name = format!("__t_{}", self.tmp_counter);
        let (ctype, owner, drop) = (self.reg.ctype(t), self.owner(t)?, self.drop_of(t, &name)?);
        let frame = self.hoist_stack.last_mut().unwrap();
        frame.decls.push(Temporary { ctype, name: name.clone(), owner, init });
        frame.held.push(frame.pending.clone());
        frame.drops.extend(drop);
        Ok(name)
    }

    /// Evaluates an expression that is only read (not transferred).
    /// Fresh temporaries of owning types are hoisted so they can be dropped.
    fn borrowed_expr(&mut self, e: &'a Expr, expected: Option<&Type>) -> Result<String, String> {
        let t = self.type_of(e);
        let want = expected.cloned().unwrap_or_else(|| t.clone());
        let hoists = self.hoist_enabled && !self.hoist_stack.is_empty();
        if hoists && want == Type::Str && self.is_view(e) {
            self.views.insert(e as *const Expr as usize);
            let code = self.expr_now(e, Some(&want))?;
            return self.hoist_named(&Type::Str, code);
        }
        if hoists && self.owns(&t) {
            if !self.is_place_read(e) {
                // Hoist the owned value, then view/coerce it as needed.
                let code = self.expr_now(e, Some(&want))?;
                let name = self.hoist_named(&t, code)?;
                return Ok(self.coerce(name, &t, &want));
            }
            if self.spilled(e) || self.in_vec(e) {
                // Something may change the place while the value is in use.
                let mut code = self.expr(e, Some(&want))?;
                if let Some(clone) = self.clone_fn(&t)? {
                    code = format!("{}({})", clone, code);
                }
                let name = self.hoist_named(&t, code)?;
                return Ok(self.coerce(name, &t, &want));
            }
        }
        let code = self.expr(e, Some(&want))?;
        if hoists && t == Type::Str && !matches!(e.kind, ExprKind::Value(_)) && crate::range::contains_call(e) {
            // Its pointer and length are taken separately.
            return self.hoist_named(&t, code);
        }
        Ok(self.coerce(code, &t, &want))
    }

    /// A buffer that a builtin only reads. One that no place holds, such as a buffer out of
    /// another buffer, is given back after the statement.
    fn read_buffer(&mut self, e: &'a Expr, t: &Type) -> Result<String, String> {
        match &e.kind {
            ExprKind::Borrow(place, _) => self.lvalue(place),
            _ if self.is_place_read(e) => self.expr(e, Some(t)),
            _ => self.borrowed_expr(e, Some(t)),
        }
    }

    /// `code` for the buffer `e`, or a handle of its own when a later argument may put
    /// another buffer in its place.
    fn kept_buffer(&mut self, e: &Expr, elem: &Type, code: String) -> Result<String, String> {
        let place = if let ExprKind::Borrow(x, _) = &e.kind { x } else { e };
        if !self.spilled(e) || root_var(place).is_none() {
            return Ok(code);
        }
        let t = Type::App("Buffer".to_string(), vec![elem.clone()]);
        let handle = self.clone_fn(&t)?.map_or(code.clone(), |f| format!("{}({})", f, code));
        self.hoist_named(&t, handle)
    }

    /// Text that a builtin only reads.
    fn read_text(&mut self, args: &'a [Expr], i: usize) -> Result<String, String> {
        self.read_operand(&args[i], &Type::Str, args.iter().any(|a| self.acts(a)))
    }

    /// `borrowed_expr` for what a builtin or an operator only reads. An element of a `Vec`
    /// is read where it is, unless one of the operands `acts`, which could change the `Vec`
    /// meanwhile.
    fn read_operand(&mut self, e: &'a Expr, want: &Type, acts: bool) -> Result<String, String> {
        let t = self.type_of(e);
        if acts || !self.owns(&t) || !self.in_vec(e) || root_var(e).is_none() {
            return self.borrowed_expr(e, Some(want));
        }
        let place = self.lvalue(e)?;
        Ok(if (&t, want) == (&Type::String, &Type::Str) { format!("saanru_text(&{})", place) } else { self.coerce(place, &t, want) })
    }

    /// `borrowed_expr` for text.
    fn borrowed_str_expr(&mut self, e: &'a Expr) -> Result<String, String> {
        self.borrowed_expr(e, Some(&Type::Str))
    }

    fn push_scope(&mut self) {
        self.locals.push(Vec::new());
        self.finalizers.push(Vec::new());
    }

    fn pop_scope(&mut self) {
        let open = self.locals.len();
        self.hidden.retain(|(_, by, _, _)| *by < open);
        self.locals.pop();
        self.finalizers.pop();
    }

    /// Emits a scope's finalizers (in reverse) followed by its drops.
    fn emit_scope_end(&mut self, out: &mut String, indent: &str) -> Result<(), String> {
        let fin = self.finalizers.last().cloned().unwrap_or_default();
        for f in fin.iter().rev() {
            let _ = writeln!(out, "{}{}", indent, f);
        }
        let scope = self.locals.last().cloned().unwrap_or_default();
        self.emit_drops(out, indent, &scope)
    }

    fn emit_drops(&mut self, out: &mut String, indent: &str, scope: &[(String, Type)]) -> Result<(), String> {
        for (name, ty) in scope.iter().rev() {
            if let Some(d) = self.drop_fn(ty)? {
                let _ = writeln!(out, "{}{}{}", indent, loop_end(name, ty), self.last_drop(ty, &d, &format!("v_{}", name)));
            }
        }
        Ok(())
    }

    /// The statement that gives back what the variable `name` has, a value of type `ty`, with
    /// `drop`. When the program is about to end, that is left out for what only has memory.
    fn last_drop(&mut self, ty: &Type, drop: &str, name: &str) -> String {
        let more = |t: &Type| match t {
            Type::Fn(..) | Type::Dyn(_) | Type::Foreign(_) => true,
            Type::Named(n) => self.checked.opaque.contains_key(n),
            _ => false,
        };
        if self.ending && !crate::check::type_contains(ty, &self.checked.structs, &self.checked.enums, &more) {
            format!("SAANRU_AT_END({drop}(&{name}));{}", self.emptied(ty, name, true))
        } else {
            format!("{drop}(&{name});{}", self.emptied(ty, name, false))
        }
    }

    /// Share a return tail only when the finished body contains it twice. Its operands are in
    /// the enclosing function and body scopes. Every exit has already handled nested owners,
    /// pending expressions and postconditions. A moved result has no drop in its tail.
    fn finish_returns(&mut self, out: &mut String, start: usize) {
        let mut tails = vec![String::new(); self.return_tails.len()];
        for (tail, id) in self.return_tails.drain() { tails[id] = tail; }
        // A later body declaration may hide a parameter that an earlier return still drops.
        let hides_param = self.locals[1].iter().any(|(n, _)| self.locals[0].iter().any(|(p, _)| p == n));
        // A unit separator cannot occur in a generated C literal: c_string escapes it.
        let body = out.split_off(start);
        let mut parts = body.split('\x1f');
        let mut uses = vec![0usize; tails.len()];
        // C for the web may be compiled as C++, where nothing jumps past a variable that gets a value.
        if !hides_param && !self.opts.wasm {
            for id in parts.clone().skip(1).step_by(2) {
                uses[id.parse::<usize>().unwrap()] += 1;
            }
        }
        let shared = uses.iter().any(|&n| n > 1);
        if shared {
            let _ = writeln!(out, "        {} __kreturn;", self.reg.ctype(&self.cur_ret));
        }
        out.push_str(parts.next().unwrap());
        while let Some(id) = parts.next() {
            let i: usize = id.parse().unwrap();
            if uses[i] > 1 {
                let _ = writeln!(out, "            __kreturn = __kresult; goto __kexit_{i};");
            } else {
                out.push_str(&tails[i]);
                out.push_str("            return __kresult;\n");
            }
            out.push_str(parts.next().unwrap());
        }
        if shared {
            out.push_str("        if (0) {\n");
            for (i, tail) in tails.iter().enumerate().filter(|(i, _)| uses[*i] > 1) {
                let _ = writeln!(out, "        __kexit_{i}:\n{tail}            return __kreturn;");
            }
            out.push_str("        }\n");
        }
    }

    /// Drops every live variable in all active scopes (used before `return`),
    /// including hoisted temporaries of enclosing statements.
    fn emit_all_drops(&mut self, out: &mut String, tail: Option<&mut String>) -> Result<(), String> {
        for scope_fin in self.finalizers.clone().iter().rev() {
            for f in scope_fin.iter().rev() {
                let _ = writeln!(out, "            {}", f);
            }
        }
        for frame in self.hoist_stack.clone().iter().rev() {
            for drop in frame.drops.iter().rev().chain(frame.pending.iter().rev()) {
                let _ = writeln!(out, "            {}", drop);
            }
        }
        self.drop_scopes(0, out, tail)
    }

    /// Drops the variables of all scopes from number `from` on.
    fn drop_scopes(&mut self, from: usize, out: &mut String, tail: Option<&mut String>) -> Result<(), String> {
        self.ending = self.in_main && from == 0;
        let done = self.drop_scopes_from(from, out, tail);
        self.ending = false;
        done
    }

    fn drop_scopes_from(&mut self, from: usize, out: &mut String, mut tail: Option<&mut String>) -> Result<(), String> {
        let scopes = self.locals.clone();
        let mut seen: HashSet<String> = HashSet::new();
        for (i, scope) in scopes.iter().enumerate().skip(from).rev() {
            let out = if i < 2 { tail.as_deref_mut().unwrap_or(out) } else { &mut *out };
            for (name, ty) in scope.iter().rev() {
                if !seen.insert(name.clone()) {
                    let old = self.hidden.iter().find(|(at, _, n, _)| *at == i && n == name).map(|h| h.3.clone());
                    if let (Some(old), Some(d)) = (old, self.drop_fn(ty)?) {
                        let _ = writeln!(out, "            {}{}({});", if loop_end(name, ty).is_empty() { String::new() } else { format!("saanru_js_loop_end({old}); ") }, d, old);
                    }
                    continue;
                }
                if self.gone.as_ref() == Some(name) {
                    continue;
                }
                if let Some(d) = self.drop_fn(ty)? {
                    let _ = writeln!(out, "            {}{}", loop_end(name, ty), self.last_drop(ty, &d, &format!("v_{}", name)));
                }
            }
        }
        Ok(())
    }
}

/// C that takes the value out of `place` and leaves zeros, which own nothing.
fn moved(ct: &str, place: &str) -> String {
    format!("({{ {ct} __m = {place}; {place} = ({ct}){{0}}; __m; }})")
}

/// Whether a value may be large: the threads of a loop get its address, so that the caller,
/// which may be a task with a small stack, does not hold a copy for each.
fn is_wide(ty: &Type) -> bool {
    matches!(ty, Type::Array(..) | Type::Named(_) | Type::Tuple(_))
}

/// What the end of a loop over an object of JavaScript does first: a loop that is left early
/// tells the iterator, so that a generator gets to its `finally`.
fn loop_end(name: &str, ty: &Type) -> &'static str {
    if name == "__for_arr" && *ty == Type::Foreign(Lang::Js) { "saanru_js_loop_end(&v___for_arr); " } else { "" }
}
