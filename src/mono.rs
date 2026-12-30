//! Monomorphization: expands every generic function call into a specialized
//! copy, so the checker, interpreter and C backend only ever see ordinary
//! monomorphic code.
//!
//! Type arguments may be written (`id<i64>(x)`) or left out (`id(x)`). Finding
//! the latter needs types, so the checker does it: it records what it inferred
//! for each function, and the program is expanded again with that, until nothing new turns up.
//! A function for which nothing was found stays as it is, at the same addresses, so what the
//! checker knows about it stays true: see `Expanded`. A generic function that is never called
//! is dropped and its body is never checked - the same trade-off C++ templates make.

use crate::ast::*;
use std::collections::{HashMap, HashSet};

mod copies;
pub use copies::{Blame, Copies};

pub struct MonoError {
    pub span: Span,
    pub msg: String,
}

/// Type arguments left out at a use, by enclosing function and position. The
/// function matters: a generic one infers separately for each specialization.
pub type Inferred = HashMap<(String, Span), Vec<Type>>;

/// The shape of a generic function, struct or enum, for inference.
#[derive(Clone)]
pub enum Generic {
    Fn(Vec<(String, Type)>, Type),
    Struct(Vec<(String, Type)>),
    Enum(Vec<(String, Vec<Type>)>),
}

#[derive(Clone, Default)]
pub struct TraitRegistry {
    pub traits: HashMap<String, Vec<TraitMethodSig>>,
    /// (type name, trait name) pairs that have an impl.
    pub type_traits: HashSet<(String, String)>,
    /// `impl<T> Type<T> { ... }`, instantiated for every specialization.
    pub templates: Vec<ImplTemplate>,
    /// Generic declarations: type parameters and shape.
    pub generics: HashMap<String, (Vec<String>, Generic)>,
    /// For the last type parameters of a struct or enum: the types when they are left out.
    pub defaults: HashMap<String, Vec<Type>>,
    /// `Vec<i64>` -> (`Vec`, [`i64`]) for every specialized type.
    pub specialized: HashMap<String, (String, Vec<Type>)>,
    /// Inferred so far; monomorphization uses these.
    pub inferred: Inferred,
    /// For type arguments a later use decided, that use.
    pub decided: HashMap<(String, Span), Span>,
    /// Another check follows, so this one proves nothing.
    pub draft: bool,
    /// Methods of `templates`, and who calls them.
    pub copies: Copies,
}

#[derive(Clone)]
pub struct ImplTemplate {
    pub base: String,
    /// The arguments of the type: each is a type parameter of the `impl`, or a type without one.
    pub args: Vec<Type>,
    pub trait_name: Option<String>,
    pub methods: Vec<FnDecl>,
}

impl ImplTemplate {
    /// What its parameters are for `base<targs>`, if it is for that type.
    pub fn fits(&self, base: &str, targs: &[Type]) -> Option<HashMap<String, Type>> {
        if self.base != base || self.args.len() != targs.len() {
            return None;
        }
        let mut with: HashMap<String, Type> = HashMap::new();
        for (a, t) in self.args.iter().zip(targs) {
            match a {
                Type::Param(p) if !with.contains_key(p) => {
                    with.insert(p.clone(), t.clone());
                }
                Type::Param(p) if copies::named(&with[p]) == copies::named(t) => {}
                a if copies::named(a) == copies::named(t) => {}
                _ => return None,
            }
        }
        Some(with)
    }
}

#[derive(Clone, Debug)]
pub struct TraitMethodSig {
    pub name: String,
    pub arity: usize,
    pub ret: Type,
    /// Parameter types after `self`.
    pub params: Vec<Type>,
    /// `Some(false)` for `&self`, `Some(true)` for `&mut self`, `None` for `self`.
    pub self_mut: Option<bool>,
}

/// What a function needs a copy of, which another one may have asked for already.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Ask {
    Type(String, Vec<Type>),
    Function(String, Vec<Type>),
    /// The full name, the generic one and the types.
    Method(String, String, Vec<Type>),
    /// A type, and a method of it from `impl<T>`.
    Copy(String, String),
}

/// The functions that `monomorphize` gave in the last round. What one becomes depends on the
/// source and on the type arguments inferred in it, so the others are taken as they are. What
/// they ask for is asked for again, in the same order: the result is that of a new start.
pub struct Expanded {
    /// The implementations of traits before generic types add theirs.
    type_traits: HashSet<(String, String)>,
    /// Methods with type parameters of their own, as generic functions.
    methods: Vec<FnDecl>,
    fns: HashMap<String, (Option<FnDecl>, Vec<Ask>)>,
}

struct Mono<'a> {
    traits: &'a TraitRegistry,
    kept: &'a mut HashMap<String, (Option<FnDecl>, Vec<Ask>)>,
    /// What the function being expanded asks for, each once.
    asks: Vec<Ask>,
    asked: HashSet<Ask>,
    /// Trait implementations, including ones created for generic impls.
    type_traits: HashSet<(String, String)>,
    generic: HashMap<String, &'a FnDecl>,
    /// The function being expanded.
    cur_fn: String,
    generated: HashSet<String>,
    worklist: Vec<(String, Vec<Type>)>,
    /// Copies of methods: the full name, the generic one and the types.
    methods: Vec<(String, String, Vec<Type>)>,
    specializations: Vec<FnDecl>,
    errors: Vec<MonoError>,
    // Generic structs.
    generic_structs: HashMap<String, &'a StructDecl>,
    struct_generated: HashSet<String>,
    struct_worklist: Vec<(String, Vec<Type>)>,
    struct_specs: Vec<StructDecl>,
    /// (base, type arguments) of every struct/enum specialization.
    specialized: Vec<(String, Vec<Type>)>,
    specialized_names: HashSet<String>,
    generated_methods: HashSet<String>,
    demand: copies::Demand<'a>,
    generic_enums: HashMap<String, &'a EnumDecl>,
    enum_worklist: Vec<(String, Vec<Type>)>,
    enum_specs: Vec<EnumDecl>,
}

impl Expanded {
    pub fn new(traits: &TraitRegistry) -> Expanded {
        // In `impl<T> Type<T>`, a method with parameters of its own has those of the type too.
        let mut methods = Vec::new();
        for t in traits.templates.iter().filter(|t| t.trait_name.is_none()) {
            for m in t.methods.iter().filter(|m| !m.type_params.is_empty()) {
                let mut m = m.clone();
                m.name = format!("{}::{}", t.base, m.name);
                m.type_params.splice(0..0, t.args.iter().filter_map(find_param).map(|p| (p, Vec::new())));
                methods.push(m);
            }
        }
        Expanded { type_traits: traits.type_traits.clone(), methods, fns: HashMap::new() }
    }

    /// Takes the functions of a round back, but for those that the next one makes anew.
    pub fn keep(&mut self, program: Program, found: &Inferred) {
        // Two of one name are an error, and each has a tree of its own.
        let mut twice = Vec::new();
        for item in program.items {
            let Item::Fn(f) = item else { continue };
            if let Some((place, _)) = self.fns.get_mut(&f.name) {
                if let Some(other) = place.replace(f) {
                    twice.push(other.name);
                }
            }
        }
        for name in twice.iter().chain(found.keys().map(|(name, _)| name)) {
            self.fns.remove(name);
        }
    }

    /// `program` with a copy of each generic function, type and method for the types it is used with.
    pub fn monomorphize(&mut self, program: &Program, traits: &mut TraitRegistry) -> Result<Program, Vec<MonoError>> {
        traits.type_traits = self.type_traits.clone();
        monomorphize(program, traits, &self.methods, &mut self.fns)
    }
}

fn monomorphize(program: &Program, traits: &mut TraitRegistry, methods: &[FnDecl], kept: &mut HashMap<String, (Option<FnDecl>, Vec<Ask>)>) -> Result<Program, Vec<MonoError>> {
    let mut generic: HashMap<String, &FnDecl> = HashMap::new();
    for m in methods {
        generic.entry(m.name.clone()).or_insert(m);
    }
    let mut generic_structs = HashMap::new();
    let mut generic_enums = HashMap::new();
    for item in &program.items {
        match item {
            Item::Fn(f) if !f.type_params.is_empty() => {
                generic.insert(f.name.clone(), f);
            }
            Item::Struct(sd) if !sd.type_params.is_empty() => {
                generic_structs.insert(sd.name.clone(), sd);
            }
            Item::Enum(en) if !en.type_params.is_empty() => {
                generic_enums.insert(en.name.clone(), en);
            }
            _ => {}
        }
    }

    // These are the same in each round.
    if traits.generics.is_empty() {
        for (name, f) in &generic {
            let params = f.type_params.iter().map(|(n, _)| n.clone()).collect();
            let shape = Generic::Fn(f.params.clone(), f.ret.clone());
            traits.generics.insert(name.clone(), (params, shape));
        }
        for (name, s) in &generic_structs {
            traits.generics.insert(name.clone(), (s.type_params.clone(), Generic::Struct(s.fields.clone())));
            traits.defaults.insert(name.clone(), s.defaults.clone());
        }
        for (name, e) in &generic_enums {
            traits.generics.insert(name.clone(), (e.type_params.clone(), Generic::Enum(e.variants.clone())));
            traits.defaults.insert(name.clone(), e.defaults.clone());
        }
    }
    let type_traits_snapshot = traits.type_traits.clone();
    let mut mono = Mono {
        traits,
        kept,
        asks: Vec::new(),
        asked: HashSet::new(),
        type_traits: type_traits_snapshot,
        generic,
        cur_fn: String::new(),
        generated: HashSet::new(),
        worklist: Vec::new(),
        methods: Vec::new(),
        specializations: Vec::new(),
        errors: Vec::new(),
        generic_structs,
        struct_generated: HashSet::new(),
        struct_worklist: Vec::new(),
        struct_specs: Vec::new(),
        specialized: Vec::new(),
        specialized_names: HashSet::new(),
        generated_methods: HashSet::new(),
        demand: copies::Demand::new(program, &traits.copies),
        generic_enums: HashMap::new(),
        enum_worklist: Vec::new(),
        enum_specs: Vec::new(),
    };
    mono.generic_enums = generic_enums;

    let mut out = Program { foreign: program.foreign, guests: program.guests.clone(), file_packages: program.file_packages.clone(), ..Program::default() };
    for item in &program.items {
        match item {
            Item::Fn(f) if f.type_params.is_empty() => {
                let f = mono.expanded(&f.name, |_| f.clone());
                out.items.push(Item::Fn(f));
            }
            Item::Fn(_) => {}
            // Generic structs are replaced by their specializations.
            Item::Struct(sd) if !sd.type_params.is_empty() => {}
            Item::Struct(sd) => {
                // Fields may mention generic types too: `Vec<String>` in a
                // non-generic struct must be specialized like anywhere else.
                let mut sd = sd.clone();
                for (_, t) in &mut sd.fields {
                    mono.mono_type(t);
                }
                out.items.push(Item::Struct(sd));
            }
            Item::Enum(en) if en.type_params.is_empty() => {
                let mut en = en.clone();
                for (_, payload) in &mut en.variants {
                    for t in payload {
                        mono.mono_type(t);
                    }
                }
                out.items.push(Item::Enum(en));
            }
            Item::Enum(_) => {}
            other => out.items.push(other.clone()),
        }
    }

    let templates = &mono.traits.templates;
    loop {
        // Types first, so impl templates can be instantiated for every
        // specialization before the functions that require their traits.
        while let Some((base, targs)) = mono.struct_worklist.pop() {
            mono.specialize_struct(&base, &targs);
        }
        while let Some((base, targs)) = mono.enum_worklist.pop() {
            mono.specialize_enum(&base, &targs);
        }
        // Instantiate `impl<T> Type<T>` methods for every specialization.
        let mut progressed = false;
        mono.demand.grew = false;
        let specs = mono.specialized.clone();
        for (base, targs) in specs {
            for tpl in templates {
                let Some(subst) = tpl.fits(&base, &targs) else { continue };
                let type_name = spec_name(&base, &targs);
                if let Some(tn) = &tpl.trait_name {
                    mono.type_traits.insert((type_name.clone(), tn.clone()));
                }
                for m in tpl.methods.iter().filter(|m| m.type_params.is_empty()) {
                    if tpl.trait_name.is_none() && !mono.demand.wants(&type_name, m) {
                        continue;
                    }
                    let name = format!("{}::{}", type_name, m.name);
                    // That of `impl Vec<i64>` comes before the one of `impl<T> Vec<T>`.
                    if mono.demand.concrete.contains_key(name.as_str()) || !mono.generated_methods.insert(name.clone()) {
                        continue;
                    }
                    if tpl.trait_name.is_none() {
                        mono.demand.made.insert(name.clone());
                    }
                    let inst = mono.expanded(&name, |mono| {
                        let mut inst = m.clone();
                        inst.name = name.clone();
                        subst_fn(&mut inst, &subst);
                        check_fn_types(&inst, &mut mono.errors);
                        inst
                    });
                    mono.specializations.push(inst);
                    progressed = true;
                }
            }
        }
        // Functions last: instantiating them may specialize more types.
        while let Some((base, targs)) = mono.worklist.pop() {
            mono.instantiate(&base, &targs, spec_name(&base, &targs));
        }
        while let Some((name, base, targs)) = mono.methods.pop() {
            mono.instantiate(&base, &targs, name);
        }
        if !progressed
            && !mono.demand.grew
            && mono.worklist.is_empty()
            && mono.methods.is_empty()
            && mono.struct_worklist.is_empty()
            && mono.enum_worklist.is_empty()
        {
            break;
        }
    }

    let final_type_traits = mono.type_traits.clone();
    let made = std::mem::take(&mut mono.demand.made);
    let specialized = mono.specialized.iter().map(|(b, ts)| (spec_name(b, ts), (b.clone(), ts.clone()))).collect();
    if !mono.errors.is_empty() {
        return Err(mono.errors);
    }
    for f in mono.specializations {
        out.items.push(Item::Fn(f));
    }
    for sd in mono.struct_specs {
        out.items.push(Item::Struct(sd));
    }
    for en in mono.enum_specs {
        out.items.push(Item::Enum(en));
    }
    // Generic impls add (specialization, trait) pairs: hand them to the checker.
    traits.type_traits = final_type_traits;
    traits.specialized = specialized;
    traits.copies.made = made;
    Ok(out)
}

/// Turns `impl Type { fn m(...) }` into ordinary functions named
/// `Type::m`, collects traits, and validates trait impls.
pub fn desugar_impls(program: &mut Program) -> Result<TraitRegistry, Vec<MonoError>> {
    let mut registry = TraitRegistry::default();
    let mut errors = Vec::new();

    for item in &program.items {
        if let Item::Trait(tr) = item {
            if registry.traits.contains_key(&tr.name) {
                errors.push(MonoError { span: tr.span, msg: format!("duplicate trait `{}`", tr.name) });
            }
            let sigs = tr
                .methods
                .iter()
                .map(|m| TraitMethodSig {
                    name: m.name.clone(),
                    arity: m.params.len().saturating_sub(1),
                    ret: m.ret.clone(),
                    params: m.params.iter().skip(1).map(|(_, t)| t.clone()).collect(),
                    self_mut: match m.params.first() {
                        Some((_, Type::Ref(_, true))) => Some(true),
                        Some((_, Type::Ref(_, false))) => Some(false),
                        _ => None,
                    },
                })
                .collect();
            registry.traits.insert(tr.name.clone(), sigs);
        }
    }

    // Default bodies of trait methods, keyed by trait and method.
    let mut tr_defaults: HashMap<(String, String), (crate::ast::TraitMethodSig, Vec<String>)> = HashMap::new();
    for item in &program.items {
        if let Item::Trait(tr) = item {
            for m in &tr.methods {
                if m.default.is_some() {
                    tr_defaults.insert(
                        (tr.name.clone(), m.name.clone()),
                        (m.clone(), tr.methods.iter().map(|x| x.name.clone()).collect()),
                    );
                }
            }
        }
    }

    let mut methods = Vec::new();
    let mut kept = Vec::new();
    for item in program.items.drain(..) {
        match item {
            Item::Trait(_) => {}
            Item::Impl { trait_name, ty, methods: mut ms, span, .. } => {
                // A generic inherent impl is a template: monomorphization
                // instantiates it for each specialization of its type.
                if let Type::App(base, args) = &ty {
                    let mut params: Vec<String> = Vec::new();
                    for a in args {
                        match a {
                            Type::Param(n) if !params.contains(n) => params.push(n.clone()),
                            Type::Param(_) => {}
                            a if find_param(a).is_some() => errors.push(MonoError {
                                span,
                                msg: format!("`impl` for `{}` is not supported: a type argument has to be a type parameter alone, or a type without one", ty),
                            }),
                            _ => {}
                        }
                    }
                    if !params.is_empty() {
                        if trait_name.is_none() {
                            // Without `self` it is called by its path, like `Vec::new()`,
                            // so it is a generic function.
                            let is_method = |m: &FnDecl| m.params.first().is_some_and(|(n, _)| n == "self");
                            let (own, free) = ms.into_iter().partition(is_method);
                            ms = own;
                            methods.extend(free.into_iter().map(|mut f: FnDecl| {
                                f.name = format!("{}::{}", base, f.name);
                                f.type_params.splice(0..0, params.iter().map(|p| (p.clone(), Vec::new())));
                                Item::Fn(f)
                            }));
                            for m in ms.iter().filter(|m| !m.type_params.is_empty() && args.iter().any(|a| !matches!(a, Type::Param(_)))) {
                                errors.push(MonoError {
                                    span: m.span,
                                    msg: format!("`{}` is not supported in an `impl` for `{}`: a method with type parameters of its own needs an `impl` in which each type argument is a type parameter; write a function", m.name, ty),
                                });
                            }
                        }
                        registry.templates.push(ImplTemplate {
                            base: base.clone(),
                            args: args.clone(),
                            trait_name: trait_name.clone(),
                            methods: ms,
                        });
                        continue;
                    }
                }
                let type_name = ty.to_string();
                // A generic type is still an application here; it is
                // specialized later.
                if !matches!(ty, Type::Named(_) | Type::App(..) | Type::String) {
                    errors.push(MonoError {
                        span,
                        msg: format!("`impl` is only supported for struct and enum types, found `{}`", type_name),
                    });
                }
                if let Some(tn) = &trait_name {
                    match registry.traits.get(tn) {
                        None if tn == "Drop" => errors.push(MonoError { span, msg: format!("unknown trait `Drop`: no code of the program runs by itself when a value goes; {}", crate::suggest::DROP) }),
                        None => errors.push(MonoError { span, msg: format!("unknown trait `{}`", tn) }),
                        Some(sigs) => {
                            for sig in sigs.clone() {
                                match ms.iter().find(|m| m.name == sig.name) {
                                    None => match default_method_for(&tr_defaults, tn, &sig.name, &ty) {
                                        Some(m) => ms.push(m),
                                        None => errors.push(MonoError {
                                            span,
                                            msg: format!("`impl {} for {}` is missing method `{}`", tn, type_name, sig.name),
                                        }),
                                    },
                                    Some(m) => {
                                        if m.params.len().saturating_sub(1) != sig.arity {
                                            errors.push(MonoError {
                                                span,
                                                msg: format!(
                                                    "`{}` in `impl {} for {}` takes {} argument(s), the trait declares {}",
                                                    sig.name,
                                                    tn,
                                                    type_name,
                                                    m.params.len().saturating_sub(1),
                                                    sig.arity
                                                ),
                                            });
                                        }
                                        // Return types must agree, unless one side
                                        // mentions the impl's Self.
                                        let concrete = |t: &Type| !matches!(t, Type::Param(_));
                                        if concrete(&sig.ret) && concrete(&m.ret) && sig.ret != m.ret {
                                            errors.push(MonoError {
                                                span,
                                                msg: format!(
                                                    "`{}` in `impl {} for {}` returns `{}`, the trait declares `{}`",
                                                    sig.name, tn, type_name, m.ret, sig.ret
                                                ),
                                            });
                                        }
                                    }
                                }
                            }
                            registry.type_traits.insert((type_name.clone(), tn.clone()));
                        }
                    }
                }
                for mut m in ms {
                    m.name = format!("{}::{}", type_name, m.name);
                    methods.push(Item::Fn(m));
                }
            }
            other => kept.push(other),
        }
    }
    program.items = kept;
    program.items.extend(methods);
    // The first with a method is the one that counts, so what the program adds to `Vec` still
    // works when the library gets a method of that name.
    let library = crate::loader::std_files();
    registry.templates.sort_by_key(|t| t.methods.iter().all(|m| library.get(m.span.file as usize).copied().unwrap_or(false)));

    if errors.is_empty() {
        Ok(registry)
    } else {
        Err(errors)
    }
}

/// Generic types provided by the compiler rather than declared in source.
pub fn is_builtin_generic(name: &str) -> bool {
    name == "Buffer" || name == LENT
}

/// `Lent<T>`: how a function gets a `T` that it only reads. Specialization puts that type
/// in its place.
pub const LENT: &str = "Lent";

/// The type that `Lent<T>` stands for.
pub fn lent(t: Type) -> Type {
    match t {
        Type::String => Type::Str,
        t if crate::check::is_copy(&t) => t,
        t => Type::Ref(Box::new(t), false),
    }
}

/// Builds a concrete impl method from a trait's default body, replacing
/// `Self` with the implementing type.
fn default_method_for(
    defaults: &HashMap<(String, String), (crate::ast::TraitMethodSig, Vec<String>)>,
    trait_name: &str,
    method: &str,
    ty: &Type,
) -> Option<FnDecl> {
    let (sig, _) = defaults.get(&(trait_name.to_string(), method.to_string()))?;
    let mut subst: HashMap<String, Type> = HashMap::new();
    subst.insert("Self".to_string(), ty.clone());
    let mut params = sig.params.clone();
    for (_, t) in &mut params {
        subst_type(t, &subst);
    }
    let mut ret = sig.ret.clone();
    subst_type(&mut ret, &subst);
    let mut body = sig.default.clone()?;
    subst_block(&mut body, &subst);
    Some(FnDecl {
        name: sig.name.clone(),
        doc: Vec::new(),
        c_symbol: None,
        foreign: None,
        is_extern: false,
        is_async: false,
        type_params: Vec::new(),
        params,
        ret,
        refined_params: Vec::new(),
        refined_result: false,
        requires: Vec::new(),
        ensures: Vec::new(),
            decreases: Vec::new(),
        body,
        span: sig.span,
    })
}

pub fn spec_name(base: &str, targs: &[Type]) -> String {
    let rendered: Vec<String> = targs.iter().map(|t| t.to_string()).collect();
    format!("{}<{}>", base, rendered.join(", "))
}

impl<'a> Mono<'a> {
    fn instantiate(&mut self, base: &str, targs: &[Type], name: String) {
        let decl = match self.generic.get(base) {
            Some(d) => *d,
            None => return,
        };
        if targs.len() != decl.type_params.len() {
            self.errors.push(MonoError {
                span: decl.span,
                msg: format!(
                    "`{}` expects {} type argument(s), found {}",
                    base,
                    decl.type_params.len(),
                    targs.len()
                ),
            });
            return;
        }
        for ((pname, bounds), targ) in decl.type_params.iter().zip(targs.iter()) {
            for b in bounds {
                if !self.type_traits.contains(&(targ.to_string(), b.clone())) {
                    self.errors.push(MonoError {
                        span: decl.span,
                        msg: format!(
                            "`{}` does not implement trait `{}` (required by type parameter `{}` of `{}`)",
                            targ, b, pname, base
                        ),
                    });
                }
            }
        }
        let inst = self.expanded(&name, |mono| {
            let subst: HashMap<String, Type> = decl
                .type_params
                .iter()
                .map(|(n, _)| n.clone())
                .zip(targs.iter().cloned())
                .collect();

            let mut inst = decl.clone();
            inst.name = name.clone();
            inst.type_params.clear();
            subst_fn(&mut inst, &subst);
            check_fn_types(&inst, &mut mono.errors);
            // rustc makes a function of its own for each copy.
            if let (true, Some(symbol)) = (inst.is_rust(), &inst.c_symbol) {
                let types: Vec<String> = targs.iter().map(|t| crate::codegen_c::mangle(&t.to_string())).collect();
                inst.c_symbol = Some(format!("{symbol}_of_{}", types.join("_")));
            }
            if let Some(f) = &mut inst.foreign {
                f.types = decl.type_params.iter().map(|(n, _)| n.clone()).zip(targs.iter().cloned()).collect();
            }
            inst
        });
        self.specializations.push(inst);
    }

    /// The function `name` of the last round if that has not changed, or `make` with its
    /// generic parts replaced.
    fn expanded(&mut self, name: &str, make: impl FnOnce(&mut Self) -> FnDecl) -> FnDecl {
        if let Some((place, asks)) = self.kept.get_mut(name) {
            if let Some(f) = place.take() {
                let asks = std::mem::take(asks);
                asks.iter().for_each(|a| self.grant(a));
                self.kept.insert(name.to_string(), (None, asks));
                return f;
            }
        }
        let mut f = make(self);
        self.expand_fn(&mut f);
        self.asked.clear();
        let asks = std::mem::take(&mut self.asks);
        self.kept.insert(name.to_string(), (None, asks));
        f
    }

    /// Notes what the function being expanded needs, and sees to it that the program gets it.
    fn ask(&mut self, a: Ask) {
        if self.asked.insert(a.clone()) {
            self.grant(&a);
            self.asks.push(a);
        }
    }

    fn grant(&mut self, a: &Ask) {
        match a {
            Ask::Type(base, ts) => {
                let spec = spec_name(base, ts);
                if self.struct_generated.insert(spec.clone()) {
                    self.demand.applied.insert(spec, (base.clone(), ts.clone()));
                    if self.generic_enums.contains_key(base) {
                        self.enum_worklist.push((base.clone(), ts.clone()));
                    } else {
                        self.struct_worklist.push((base.clone(), ts.clone()));
                    }
                }
                if self.struct_generated.len() > 512 {
                    self.errors.push(MonoError {
                        span: Span::default(),
                        msg: "generic struct specialization does not terminate (recursive type?)".to_string(),
                    });
                    self.struct_worklist.clear();
                }
            }
            Ask::Function(base, ts) => {
                let spec = spec_name(base, ts);
                if self.generated.insert(spec.clone()) {
                    self.demand.applied.insert(spec, (base.clone(), ts.clone()));
                    self.worklist.push((base.clone(), ts.clone()));
                }
            }
            Ask::Copy(of, method) => self.demand.ask(of, method),
            Ask::Method(full, generic, ts) => {
                if self.generated.insert(full.clone()) {
                    self.methods.push((full.clone(), generic.clone(), ts.clone()));
                }
            }
        }
    }

    /// Replaces every `Type::App` with the name of its specialization,
    /// enqueueing the specialization the first time it is seen.
    fn mono_type(&mut self, t: &mut Type) {
        match t {
            Type::App(base, args) if is_builtin_generic(base) => {
                for a in args.iter_mut() {
                    self.mono_type(a);
                }
                if let (LENT, [of]) = (base.as_str(), args.as_slice()) {
                    *t = lent(of.clone());
                }
            }
            Type::App(base, args) => {
                for a in args.iter_mut() {
                    self.mono_type(a);
                }
                let spec = spec_name(base, args);
                let ask = Ask::Type(std::mem::take(base), std::mem::take(args));
                self.ask(ask);
                *t = Type::Named(spec);
            }
            Type::Array(el, _) => self.mono_type(el),
            Type::Ref(inner, _) => self.mono_type(inner),
            Type::Tuple(items) => {
                for t in items {
                    self.mono_type(t);
                }
            }
            Type::Fn(params, ret) => {
                for p in params {
                    self.mono_type(p);
                }
                self.mono_type(ret);
            }
            _ => {}
        }
    }

    fn mono_types_fn(&mut self, f: &mut FnDecl) {
        for (_, t) in &mut f.params {
            self.mono_type(t);
        }
        let mut ret = std::mem::replace(&mut f.ret, Type::Unit);
        self.mono_type(&mut ret);
        f.ret = ret;
        for c in f.requires.iter_mut().chain(f.ensures.iter_mut()) {
            self.mono_types_expr(c);
        }
        self.mono_types_block(&mut f.body);
    }

    fn mono_types_block(&mut self, b: &mut Block) {
        for s in &mut b.stmts {
            match &mut s.kind {
                StmtKind::Let { ty, init, .. } => {
                    if let Some(t) = ty {
                        self.mono_type(t);
                    }
                    self.mono_types_expr(init);
                }
                StmtKind::Assign { target, value } => {
                    self.mono_types_expr(target);
                    self.mono_types_expr(value);
                }
                StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) => self.mono_types_expr(e),
                StmtKind::Return(v) => {
                    if let Some(e) = v {
                        self.mono_types_expr(e);
                    }
                }
                StmtKind::If { cond, then_block, else_block } => {
                    self.mono_types_expr(cond);
                    self.mono_types_block(then_block);
                    if let Some(eb) = else_block {
                        self.mono_types_block(eb);
                    }
                }
                StmtKind::While { cond, invariants, body, .. } => {
                    self.mono_types_expr(cond);
                    for inv in invariants {
                        self.mono_types_expr(inv);
                    }
                    self.mono_types_block(body);
                }
                StmtKind::Block(inner) => self.mono_types_block(inner),
                StmtKind::Match { scrutinee, arms } => {
                    self.mono_types_expr(scrutinee);
                    for arm in arms {
                        self.mono_types_block(&mut arm.body);
                    }
                }
                StmtKind::Break | StmtKind::Continue => {}
            }
        }
    }

    fn mono_types_expr(&mut self, e: &mut Expr) {
        match &mut e.kind {
            ExprKind::Cast(x, ty) => {
                self.mono_types_expr(x);
                self.mono_type(ty);
            }
            ExprKind::GenericCall(_, targs, args) => {
                for t in targs {
                    self.mono_type(t);
                }
                for a in args {
                    self.mono_types_expr(a);
                }
            }
            ExprKind::Call(_, args) | ExprKind::ArrayLit(args) => {
                for a in args {
                    self.mono_types_expr(a);
                }
            }
            ExprKind::StructLit(_, targs, fields) => {
                for t in targs {
                    self.mono_type(t);
                }
                for (_, v) in fields {
                    self.mono_types_expr(v);
                }
            }
            ExprKind::Unary(_, x) | ExprKind::Check(x, _) | ExprKind::ArrayRepeat(x, _) | ExprKind::Borrow(x, _) | ExprKind::Try(x) => {
                self.mono_types_expr(x)
            }
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
                self.mono_types_expr(a);
                self.mono_types_expr(b);
            }
            ExprKind::Field(a, _) => self.mono_types_expr(a),
            ExprKind::MethodCall(base, _, args) | ExprKind::GenericMethod(base, _, _, args) => {
                self.mono_types_expr(base);
                for a in args {
                    self.mono_types_expr(a);
                }
            }
            ExprKind::CallValue(callee, args) => {
                self.mono_types_expr(callee);
                for a in args {
                    self.mono_types_expr(a);
                }
            }
            ExprKind::TupleLit(items) => {
                for t in items {
                    self.mono_types_expr(t);
                }
            }
            ExprKind::Closure(cl) => {
                for (_, t) in &mut cl.params {
                    self.mono_type(t);
                }
                let mut ret = std::mem::replace(&mut cl.ret, Type::Unit);
                self.mono_type(&mut ret);
                cl.ret = ret;
                self.mono_types_block(&mut cl.body);
            }
            ExprKind::Value(b) => self.mono_types_block(b),
            _ => {}
        }
    }

    fn specialize_struct(&mut self, base: &str, targs: &[Type]) {
        let decl = match self.generic_structs.get(base) {
            Some(d) => *d,
            None => return,
        };
        if decl.type_params.len() != targs.len() {
            self.errors.push(MonoError {
                span: decl.span,
                msg: format!(
                    "`{}` expects {} type argument(s), found {}",
                    base,
                    decl.type_params.len(),
                    targs.len()
                ),
            });
            return;
        }
        let subst: HashMap<String, Type> =
            decl.type_params.iter().cloned().zip(targs.iter().cloned()).collect();
        let mut inst = decl.clone();
        inst.name = spec_name(base, targs);
        inst.type_params.clear();
        for (_, t) in &mut inst.fields {
            subst_type(t, &subst);
        }
        for (_, t) in &mut inst.fields {
            self.mono_type(t);
        }
        if self.specialized_names.insert(inst.name.clone()) {
            self.specialized.push((base.to_string(), targs.to_vec()));
        }
        self.struct_specs.push(inst);
    }

    fn specialize_enum(&mut self, base: &str, targs: &[Type]) {
        let decl = match self.generic_enums.get(base) {
            Some(d) => *d,
            None => return,
        };
        if decl.type_params.len() != targs.len() {
            self.errors.push(MonoError {
                span: decl.span,
                msg: format!("`{}` expects {} type argument(s), found {}", base, decl.type_params.len(), targs.len()),
            });
            return;
        }
        let subst: HashMap<String, Type> =
            decl.type_params.iter().cloned().zip(targs.iter().cloned()).collect();
        let mut inst = decl.clone();
        inst.name = spec_name(base, targs);
        inst.type_params.clear();
        for (_, payload) in &mut inst.variants {
            for t in payload {
                subst_type(t, &subst);
            }
        }
        for (_, payload) in &mut inst.variants {
            for t in payload {
                self.mono_type(t);
            }
        }
        if self.specialized_names.insert(inst.name.clone()) {
            self.specialized.push((base.to_string(), targs.to_vec()));
        }
        self.enum_specs.push(inst);
    }

    fn expand_fn(&mut self, f: &mut FnDecl) {
        self.cur_fn = f.name.clone();
        self.mono_types_fn(f);
        self.demand.types.clear();
        self.demand.types.extend(f.params.iter().cloned());
        for c in f.requires.iter_mut().chain(f.ensures.iter_mut()) {
            self.expand_expr(c);
        }
        self.expand_block(&mut f.body);
    }

    fn expand_block(&mut self, b: &mut Block) {
        for s in &mut b.stmts {
            match &mut s.kind {
                StmtKind::Let { name, ty, init, .. } => {
                    self.expand_expr(init);
                    if let Some(t) = ty.clone().or_else(|| self.type_of(init)) {
                        self.demand.types.insert(name.clone(), t);
                    }
                }
                StmtKind::Assign { target, value } => {
                    self.expand_expr(target);
                    self.expand_expr(value);
                }
                StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) => self.expand_expr(e),
                StmtKind::Return(v) => {
                    if let Some(e) = v {
                        self.expand_expr(e);
                    }
                }
                StmtKind::If { cond, then_block, else_block } => {
                    self.expand_expr(cond);
                    self.expand_block(then_block);
                    if let Some(eb) = else_block {
                        self.expand_block(eb);
                    }
                }
                StmtKind::While { cond, invariants, body, .. } => {
                    self.expand_expr(cond);
                    for inv in invariants {
                        self.expand_expr(inv);
                    }
                    self.expand_block(body);
                }
                StmtKind::Block(inner) => self.expand_block(inner),
                StmtKind::Match { scrutinee, arms } => {
                    self.expand_expr(scrutinee);
                    for arm in arms {
                        self.expand_block(&mut arm.body);
                    }
                }
                StmtKind::Break | StmtKind::Continue => {}
            }
        }
    }

    /// Writes in the type arguments the checker inferred for this expression.
    fn apply_inferred(&mut self, e: &mut Expr) {
        let name = match &e.kind {
            ExprKind::Call(n, _) | ExprKind::Var(n) => n,
            ExprKind::StructLit(n, targs, _) if targs.is_empty() => n,
            _ => return,
        };
        let base = name.rsplit_once("::").map_or(name.as_str(), |(b, _)| b);
        if !self.traits.generics.contains_key(name) && !self.traits.generics.contains_key(base) {
            return;
        }
        let Some(mut targs) = self.traits.inferred.get(&(self.cur_fn.clone(), e.span)).cloned() else { return };
        targs.iter_mut().for_each(|t| self.mono_type(t));
        match &mut e.kind {
            ExprKind::Call(n, args) => {
                e.kind = ExprKind::GenericCall(std::mem::take(n), targs, std::mem::take(args));
            }
            ExprKind::Var(n) => e.kind = ExprKind::GenericCall(std::mem::take(n), targs, Vec::new()),
            ExprKind::StructLit(_, ts, _) => *ts = targs,
            _ => {}
        }
    }

    /// Writes out `e?` once the checker knows which enum it is about.
    fn apply_try(&mut self, e: &mut Expr) {
        let ExprKind::Try(x) = &mut e.kind else { return };
        // The type the enclosing function returns, and the `Result` that an object of
        // another language has to be here, or `str` if that is an error to be copied.
        let returns = self.traits.inferred.get(&(self.cur_fn.clone(), e.span));
        let Some([Type::App(base, targs), result @ ..]) = returns.map(Vec::as_slice) else { return };
        let result = result.first().cloned();
        let span = e.span;
        let maybe = base.ends_with("Maybe");
        let (good, bad) = if maybe { ("Yes", "No") } else { ("Ok", "Err") };
        let payload = || Expr { kind: ExprKind::Var(TRY_BINDING.to_string()), span };
        let mut targs = targs.clone();
        targs.iter_mut().for_each(|t| self.mono_type(t));
        let (copy, result) = if result == Some(Type::Str) { (true, None) } else { (false, result) };
        let error = if copy { Expr { kind: ExprKind::Call("str_from".to_string(), vec![payload()]), span } } else { payload() };
        let args = if maybe { Vec::new() } else { vec![error] };
        let failed = Expr { kind: ExprKind::GenericCall(format!("{}::{}", base, bad), targs, args), span };
        let arm = |variant: &str, binds: bool, kind: StmtKind| MatchArm {
            pattern: Pattern::Variant {
                enum_name: base.clone(),
                variant: variant.to_string(),
                parts: if binds { vec![Pattern::Name(TRY_BINDING.to_string(), None)] } else { Vec::new() },
            },
            body: Block { stmts: vec![Stmt { kind, span }], span },
            span,
        };
        let arms = vec![arm(good, true, StmtKind::Give(payload())), arm(bad, !maybe, StmtKind::Return(Some(failed)))];
        let mut scrutinee = std::mem::replace(&mut **x, payload());
        if let Some(mut result) = result {
            self.mono_type(&mut result);
            let span = scrutinee.span;
            scrutinee = Expr { kind: ExprKind::Cast(Box::new(scrutinee), result), span };
        }
        let stmts = vec![Stmt { kind: StmtKind::Match { scrutinee, arms }, span }];
        e.kind = ExprKind::Value(Box::new(Block { stmts, span }));
    }

    /// Writes out `x.unwrap()` of a `Maybe` or a `Result`: without a value it stops here, and
    /// not in the library, and says what the error is.
    fn apply_unwrap(&mut self, e: &mut Expr) {
        let ExprKind::MethodCall(x, name, args) = &mut e.kind else { return };
        if name != "unwrap" || !args.is_empty() {
            return;
        }
        let Some([Type::App(base, targs)]) = self.traits.inferred.get(&(self.cur_fn.clone(), e.span)).map(Vec::as_slice) else { return };
        let (span, base, bad) = (e.span, base.clone(), targs.get(1).cloned());
        let expr = |kind| Expr { kind, span };
        let stmt = |kind| Stmt { kind, span };
        let text = |s: &str| expr(ExprKind::Str(s.to_string()));
        let payload = || expr(ExprKind::Var(TRY_BINDING.to_string()));
        let call = |name: &str, args: Vec<Expr>| expr(ExprKind::Call(name.to_string(), args));
        let why = match &bad {
            Some(Type::String | Type::Str) => Some(call("str_from", vec![payload()])),
            Some(t) if t.is_integer() => Some(call("int_to_str", vec![payload()])),
            _ => None,
        };
        let message = match why {
            Some(why) => call("format", vec![text("`unwrap` found an error: {}"), expr(ExprKind::ArrayLit(vec![why]))]),
            None if bad.is_none() => text("`unwrap` found no value"),
            None => text("`unwrap` found an error"),
        };
        let shows = matches!(message.kind, ExprKind::Call(..));
        let (good, other) = if bad.is_none() { ("Yes", "No") } else { ("Ok", "Err") };
        let arm = |variant: &str, bindings: &[&str], stmts: Vec<Stmt>| MatchArm {
            pattern: Pattern::Variant { enum_name: base.clone(), variant: variant.to_string(), parts: bindings.iter().map(|b| if *b == "_" { Pattern::Wildcard } else { Pattern::Name(b.to_string(), None) }).collect() },
            body: Block { stmts, span },
            span,
        };
        let stop = vec![
            stmt(StmtKind::Expr(call("assert", vec![expr(ExprKind::Bool(false)), message]))),
            stmt(StmtKind::While { cond: expr(ExprKind::Bool(true)), invariants: Vec::new(), decreases: Vec::new(), body: Block { stmts: Vec::new(), span } }),
        ];
        let rest: &[&str] = if bad.is_none() { &[] } else if shows { &[TRY_BINDING] } else { &["_"] };
        let arms = vec![arm(good, &[TRY_BINDING], vec![stmt(StmtKind::Give(payload()))]), arm(other, rest, stop)];
        let scrutinee = std::mem::replace(&mut **x, payload());
        e.kind = ExprKind::Value(Box::new(Block { stmts: vec![stmt(StmtKind::Match { scrutinee, arms })], span }));
    }

    /// Writes a function used as a value as a closure that calls it.
    fn apply_fn_value(&mut self, e: &mut Expr) {
        // The arguments in the closure written here share its position.
        let ExprKind::Var(name) = &e.kind else { return };
        if name.starts_with("__arg") {
            return;
        }
        let Some([Type::Never, Type::Fn(params, ret), targs @ ..]) =
            self.traits.inferred.get(&(self.cur_fn.clone(), e.span)).map(Vec::as_slice)
        else {
            return;
        };
        let (span, mut ret, mut targs) = (e.span, (**ret).clone(), targs.to_vec());
        let mut params: Vec<(String, Type)> = params.iter().enumerate().map(|(i, t)| (format!("__arg{}", i), t.clone())).collect();
        params.iter_mut().map(|(_, t)| t).chain(&mut targs).chain([&mut ret]).for_each(|t| self.mono_type(t));
        let args = params.iter().map(|(n, _)| Expr { kind: ExprKind::Var(n.clone()), span }).collect();
        let call = match targs.is_empty() {
            true => ExprKind::Call(name.clone(), args),
            false => ExprKind::GenericCall(name.clone(), targs, args),
        };
        let call = Expr { kind: call, span };
        let kind = if ret == Type::Unit { StmtKind::Expr(call) } else { StmtKind::Return(Some(call)) };
        let body = Block { stmts: vec![Stmt { kind, span }], span };
        e.kind = ExprKind::Closure(ClosureExpr { params, ret, body, span, lends: false });
    }

    /// Makes a call of a method with type parameters one of the copy for what the checker
    /// found: the type that has it, what that is for, and what the method is for.
    fn apply_method(&mut self, e: &mut Expr) {
        let (ExprKind::MethodCall(_, name, _) | ExprKind::GenericMethod(_, name, _, _)) = &mut e.kind else { return };
        let Some([Type::Named(of), Type::Tuple(own), targs @ ..]) = self.traits.inferred.get(&(self.cur_fn.clone(), e.span)).map(Vec::as_slice) else { return };
        let mut targs: Vec<Type> = own.iter().chain(targs).cloned().collect();
        targs.iter_mut().for_each(|t| self.mono_type(t));
        let copy = spec_name(name, &targs[own.len()..]);
        let base = if own.is_empty() { of } else { of.split('<').next().unwrap_or(of) };
        let (full, generic) = (format!("{}::{}", of, copy), format!("{}::{}", base, name));
        if self.generic.contains_key(&generic) {
            self.ask(Ask::Method(full, generic, targs));
        }
        let (ExprKind::MethodCall(base, _, args) | ExprKind::GenericMethod(base, _, _, args)) = std::mem::replace(&mut e.kind, ExprKind::Bool(false)) else { return };
        e.kind = ExprKind::MethodCall(base, copy, args);
    }

    fn expand_expr(&mut self, e: &mut Expr) {
        self.apply_try(e);
        self.apply_unwrap(e);
        self.apply_fn_value(e);
        self.apply_inferred(e);
        self.apply_method(e);
        if let ExprKind::GenericCall(name, targs, _) = &e.kind {
            let base = name.clone();
            let ts = targs.clone();
            if let ExprKind::GenericCall(_, _, args) =
                std::mem::replace(&mut e.kind, ExprKind::Call(String::new(), Vec::new()))
            {
                let mut ok = true;
                // A variant of a generic enum: Maybe::Yes<i64>(x)
                if let Some((enum_base, variant)) = base.rsplit_once("::") {
                    if self.generic_enums.contains_key(enum_base) && !self.generic.contains_key(&base) {
                        let spec = format!("{}::{}", spec_name(enum_base, &ts), variant);
                        self.ask(Ask::Type(enum_base.to_string(), ts));
                        e.kind = ExprKind::Call(spec, args);
                        return self.expand_expr(e);
                    }
                }
                if !self.generic.contains_key(&base) {
                    self.errors.push(MonoError {
                        span: e.span,
                        msg: format!("`{}` is not a generic function", base),
                    });
                    ok = false;
                }
                for t in &ts {
                    if let Some(p) = find_param(t) {
                        self.errors.push(MonoError {
                            span: e.span,
                            msg: format!("cannot infer type parameter `{}`; write it explicitly", p),
                        });
                        ok = false;
                    }
                }
                let spec = spec_name(&base, &ts);
                if ok {
                    self.ask(Ask::Function(base, ts));
                }
                e.kind = ExprKind::Call(spec, args);
            }
        }

        match &mut e.kind {
            ExprKind::Call(_, args) | ExprKind::ArrayLit(args) => {
                for a in args {
                    self.expand_expr(a);
                }
            }
            ExprKind::StructLit(name, targs, fields) => {
                if !targs.is_empty() {
                    let spec = spec_name(name, targs);
                    let ask = Ask::Type(std::mem::replace(name, spec), std::mem::take(targs));
                    self.ask(ask);
                }
                for (_, v) in fields {
                    self.expand_expr(v);
                }
            }
            ExprKind::Unary(_, x) | ExprKind::Cast(x, _) | ExprKind::Check(x, _) | ExprKind::ArrayRepeat(x, _) | ExprKind::Try(x) => self.expand_expr(x),
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
                self.expand_expr(a);
                self.expand_expr(b);
            }
            ExprKind::Field(a, _) => self.expand_expr(a),
            ExprKind::Borrow(a, _) => self.expand_expr(a),
            ExprKind::MethodCall(base, name, args) | ExprKind::GenericMethod(base, name, _, args) => {
                self.expand_expr(base);
                if let Some(Type::Named(of)) = self.type_of(base) {
                    let ask = Ask::Copy(of, name.clone());
                    self.ask(ask);
                }
                for a in args {
                    self.expand_expr(a);
                }
            }
            ExprKind::CallValue(callee, args) => {
                self.expand_expr(callee);
                for a in args {
                    self.expand_expr(a);
                }
            }
            ExprKind::TupleLit(items) => {
                for t in items {
                    self.expand_expr(t);
                }
            }
            ExprKind::Closure(cl) => {
                // The task that runs it gives the same, and has the same place.
                if cl.ret == FOUND_LATER {
                    if let Some([t]) = self.traits.inferred.get(&(self.cur_fn.clone(), cl.span)).map(Vec::as_slice) {
                        cl.ret = t.clone();
                        self.mono_type(&mut cl.ret);
                    }
                }
                self.demand.types.extend(cl.params.iter().cloned());
                self.expand_block(&mut cl.body)
            }
            ExprKind::Value(b) => self.expand_block(b),
            ExprKind::GenericCall(..) => unreachable!(),
            ExprKind::Int(_) | ExprKind::Big(_) | ExprKind::Float(_) | ExprKind::Str(_) | ExprKind::Bool(_) | ExprKind::Var(_) | ExprKind::Ui(_) => {}
        }
    }
}

fn find_param(t: &Type) -> Option<String> {
    match t {
        Type::Param(n) => Some(n.clone()),
        Type::Array(el, _) => find_param(el),
        Type::App(_, args) => args.iter().find_map(find_param),
        Type::Ref(inner, _) => find_param(inner),
        Type::Fn(args, ret) => args.iter().find_map(find_param).or_else(|| find_param(ret)),
        Type::Tuple(items) => items.iter().find_map(find_param),
        _ => None,
    }
}

fn subst_type(t: &mut Type, subst: &HashMap<String, Type>) {
    match t {
        Type::Param(n) => {
            if let Some(r) = subst.get(n) {
                *t = r.clone();
            }
        }
        Type::Array(el, _) => subst_type(el, subst),
        Type::App(_, args) => {
            for a in args {
                subst_type(a, subst);
            }
        }
        Type::Ref(inner, mutable) => {
            let open = matches!(**inner, Type::Param(_));
            subst_type(inner, subst);
            // A `str` is a view already, so what takes any `&T` takes it as it is.
            if open && !*mutable && **inner == Type::Str {
                *t = Type::Str;
            }
        }
        Type::Fn(args, ret) => {
            for a in args {
                subst_type(a, subst);
            }
            subst_type(ret, subst);
        }
        Type::Tuple(items) => {
            for t in items {
                subst_type(t, subst);
            }
        }
        _ => {}
    }
}

fn subst_fn(f: &mut FnDecl, subst: &HashMap<String, Type>) {
    for (_, t) in &mut f.params {
        subst_type(t, subst);
    }
    subst_type(&mut f.ret, subst);
    for c in f.requires.iter_mut().chain(f.ensures.iter_mut()) {
        subst_expr(c, subst);
    }
    subst_block(&mut f.body, subst);
}

fn subst_block(b: &mut Block, subst: &HashMap<String, Type>) {
    for s in &mut b.stmts {
        match &mut s.kind {
            StmtKind::Let { ty, init, .. } => {
                if let Some(t) = ty {
                    subst_type(t, subst);
                }
                subst_expr(init, subst);
            }
            StmtKind::Assign { target, value } => {
                subst_expr(target, subst);
                subst_expr(value, subst);
            }
            StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) => subst_expr(e, subst),
            StmtKind::Return(v) => {
                if let Some(e) = v {
                    subst_expr(e, subst);
                }
            }
            StmtKind::If { cond, then_block, else_block } => {
                subst_expr(cond, subst);
                subst_block(then_block, subst);
                if let Some(eb) = else_block {
                    subst_block(eb, subst);
                }
            }
            StmtKind::While { cond, invariants, body, .. } => {
                subst_expr(cond, subst);
                for inv in invariants {
                    subst_expr(inv, subst);
                }
                subst_block(body, subst);
            }
            StmtKind::Block(inner) => subst_block(inner, subst),
            StmtKind::Match { scrutinee, arms } => {
                subst_expr(scrutinee, subst);
                for arm in arms {
                    subst_block(&mut arm.body, subst);
                }
            }
            StmtKind::Break | StmtKind::Continue => {}
        }
    }
}

fn subst_expr(e: &mut Expr, subst: &HashMap<String, Type>) {
    match &mut e.kind {
        ExprKind::Cast(x, ty) => {
            subst_expr(x, subst);
            subst_type(ty, subst);
        }
        ExprKind::GenericCall(_, targs, args) => {
            for t in targs {
                subst_type(t, subst);
            }
            for a in args {
                subst_expr(a, subst);
            }
        }
        ExprKind::Call(_, args) | ExprKind::ArrayLit(args) => {
            for a in args {
                subst_expr(a, subst);
            }
        }
        ExprKind::StructLit(_, targs, fields) => {
            for t in targs {
                subst_type(t, subst);
            }
            for (_, v) in fields {
                subst_expr(v, subst);
            }
        }
        ExprKind::Unary(_, x) | ExprKind::Check(x, _) | ExprKind::ArrayRepeat(x, _) | ExprKind::Try(x) => subst_expr(x, subst),
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
            subst_expr(a, subst);
            subst_expr(b, subst);
        }
        ExprKind::Field(a, _) => subst_expr(a, subst),
        ExprKind::Borrow(x, _) => subst_expr(x, subst),
        ExprKind::GenericMethod(base, _, targs, args) => {
            subst_expr(base, subst);
            for t in targs {
                subst_type(t, subst);
            }
            for a in args {
                subst_expr(a, subst);
            }
        }
        ExprKind::MethodCall(base, _, args) => {
            subst_expr(base, subst);
            for a in args {
                subst_expr(a, subst);
            }
        }
        ExprKind::CallValue(callee, args) => {
            subst_expr(callee, subst);
            for a in args {
                subst_expr(a, subst);
            }
        }
        ExprKind::TupleLit(items) => {
            for t in items {
                subst_expr(t, subst);
            }
        }
        ExprKind::Closure(cl) => {
            for (_, t) in &mut cl.params {
                subst_type(t, subst);
            }
            subst_type(&mut cl.ret, subst);
            subst_block(&mut cl.body, subst);
        }
        ExprKind::Value(b) => subst_block(b, subst),
        ExprKind::Int(_) | ExprKind::Big(_) | ExprKind::Float(_) | ExprKind::Str(_) | ExprKind::Bool(_) | ExprKind::Var(_) | ExprKind::Ui(_) => {}
    }
}

fn check_fn_types(f: &FnDecl, errors: &mut Vec<MonoError>) {
    let mut check = |t: &Type| {
        if let Some(p) = find_param(t) {
            errors.push(MonoError {
                span: f.span,
                msg: format!("cannot infer type parameter `{}` in `{}`; write it explicitly", p, f.name),
            });
        }
    };
    for (_, t) in &f.params {
        check(t);
    }
    check(&f.ret);
    check_block_types(&f.body, &mut check);
}

fn check_block_types(b: &Block, check: &mut impl FnMut(&Type)) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Let { ty, .. } => {
                if let Some(t) = ty {
                    check(t);
                }
            }
            StmtKind::If { then_block, else_block, .. } => {
                check_block_types(then_block, check);
                if let Some(eb) = else_block {
                    check_block_types(eb, check);
                }
            }
            StmtKind::While { body, .. } => check_block_types(body, check),
            StmtKind::Block(inner) => check_block_types(inner, check),
            _ => {}
        }
    }
}
