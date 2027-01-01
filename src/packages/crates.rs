//! Modules of Saanru for the crates of a project. `.saanru/rust/regex/mod.snru` has the types of
//! `regex` and an `extern rust fn` for each function whose parameters and result Saanru has a
//! type for. They are written from what rustdoc says about a crate, as JSON.
//!
//! Nothing here has to be right for the program to be sound: rustc checks each function that a
//! program calls against the crate, with the lifetimes. A wrong guess is a function that does
//! not build.

use crate::lsp::Json;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt::Write as _;

/// What rustdoc says about the crates of a project, and about others whose types they show.
pub struct Docs<'a> {
    /// The crates that the project names, which is how they are called in code.
    names: Vec<&'a str>,
    items: HashMap<usize, &'a Json>,
    /// Where the types are declared, also those of crates that nobody has described.
    paths: HashMap<usize, Vec<&'a str>>,
    /// What each public item is called from outside, by the shortest path to it.
    public: HashMap<usize, Vec<String>>,
    /// Those, in the order in which the documentation has them.
    order: Vec<usize>,
    /// Names for types with arguments, such as `RgbaImage`: the type, and the item.
    aliases: Vec<(Ty, usize)>,
    wanted: BTreeSet<Wanted>,
    /// How many questions about bounds lead to this one.
    deep: std::cell::Cell<usize>,
}

/// A crate that has to be described too: which one uses it, and its name.
pub type Wanted = (usize, String);

/// A type that a module has, for other modules.
#[derive(Clone, Debug)]
struct Known {
    /// Its name in Saanru: `rust::regex::Regex`.
    saanru: String,
    /// Whether Saanru has what is in it, so that it is copied and not shared.
    plain: bool,
    clones: bool,
}

/// A type of Rust.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Ty {
    Prim(String),
    /// A type parameter.
    Param(String),
    /// A type of the standard library: `string::String`, `option::Option`.
    Std(String, Vec<Ty>),
    /// A type of a crate, and its lifetimes.
    Own(usize, Vec<Ty>, Vec<String>),
    Ref(String, bool, Box<Ty>),
    Slice(Box<Ty>),
    /// With its length.
    Array(Box<Ty>, String),
    Tuple(Vec<Ty>),
    /// Any type with these traits, and the name of the type parameter that it is.
    Bounds(Vec<Bound>, String),
    /// What Saanru has nothing for.
    Other(String),
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct Bound {
    /// As in `Ty::Std`; empty for a trait of a crate, which `id` is then.
    name: String,
    id: usize,
    args: Vec<Ty>,
    /// What an associated type is, such as `Item`.
    items: Vec<(String, Ty)>,
    /// `Fn(A) -> B`
    call: Option<(Vec<Ty>, Box<Ty>)>,
}

/// What the names of type parameters and lifetimes stand for.
#[derive(Clone, Default)]
struct Env {
    types: HashMap<String, Ty>,
    lives: HashMap<String, String>,
}

/// How a value crosses: its type in Saanru, and how Rust makes the one from the other, where
/// `$` is the value.
struct Way {
    saanru: String,
    code: String,
    /// `Give` in `glue.rs` does the same for the value itself.
    native: bool,
}

type Fits<T> = Result<T, String>;

fn way(saanru: impl Into<String>, code: impl Into<String>, native: bool) -> Fits<Way> {
    Ok(Way { saanru: saanru.into(), code: code.into(), native })
}

impl Way {
    fn on(&self, value: &str) -> String {
        self.code.replace('$', value)
    }
}

const TEXT: &str = "String";
/// What an error is in `glue.rs`.
const ERROR: &str = "saanru::Error";
const VEC: &str = "std::vec::Vec";
const MAYBE: &str = "std::result::Maybe";
const RESULT: &str = "std::result::Result";
const FUTURE: &str = "future::Future";
/// The type `Bytes` of the crate `bytes`, which crosses as if it were one of `std`.
const BYTES: &str = "bytes::Bytes";

fn list<'a>(j: &'a Json, key: &str) -> &'a [Json] {
    match j.get(key) {
        Some(Json::Arr(items)) => items,
        _ => &[],
    }
}
fn text<'a>(j: &'a Json, key: &str) -> &'a str {
    j.get(key).and_then(Json::as_str).unwrap_or_default()
}
fn id_in(j: &Json, key: &str) -> usize {
    j.get(key).and_then(Json::as_usize).unwrap_or(usize::MAX)
}
fn is(j: &Json, key: &str) -> bool {
    j.get(key) == Some(&Json::Bool(true))
}
/// The kind of an item, a type or the like, and what is in it.
fn kind(j: &Json) -> (&str, &Json) {
    match j {
        Json::Obj(fields) if !fields.is_empty() => (&fields[0].0, &fields[0].1),
        Json::Str(s) => (s, &Json::Null),
        _ => ("", &Json::Null),
    }
}
fn inner(item: &Json) -> (&str, &Json) {
    item.get("inner").map_or(("", &Json::Null), kind)
}
fn is_public(item: &Json) -> bool {
    matches!(text(item, "visibility"), "public" | "default")
}
fn is_marked(item: &Json, attribute: &str) -> bool {
    list(item, "attrs").iter().any(|a| a.as_str() == Some(attribute))
}

/// How many bits of a number say which item of a crate it is. The others say which crate.
const NUMBERS: u32 = 32;

fn entries<'a>(json: &'a Json, key: &str) -> impl Iterator<Item = (usize, &'a Json)> {
    let fields = match json.get(key) {
        Some(Json::Obj(fields)) => fields.as_slice(),
        _ => &[],
    };
    fields.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v)))
}

/// Numbers the items of all crates apart, but what one has from another as it is there. The
/// first `done` are numbered already, and only refer to the others now.
pub fn join(texts: &mut [(String, Json)], done: usize) {
    let number = |k: usize, id: usize| if k < done { id } else { k << NUMBERS | id };
    let key = |p: &Json| format!("{} {}", text(p, "kind"), list(p, "path").iter().filter_map(Json::as_str).collect::<Vec<_>>().join("::"));
    let mut own: HashMap<String, usize> = HashMap::new();
    for (k, (_, json)) in texts.iter().enumerate() {
        for (id, p) in entries(json, "paths").filter(|(_, p)| id_in(p, "crate_id") == 0) {
            own.entry(key(p)).or_insert(number(k, id));
        }
    }
    for (k, (_, json)) in texts.iter_mut().enumerate() {
        let there: HashMap<usize, usize> = entries(json, "paths").filter(|(_, p)| id_in(p, "crate_id") != 0).filter_map(|(id, p)| Some((id, *own.get(&key(p))?))).collect();
        renumber(json, &|id| there.get(&id).copied().unwrap_or(number(k, id)));
    }
}

fn renumber(j: &mut Json, f: &dyn Fn(usize) -> usize) {
    let one = |j: &mut Json| match j {
        Json::Num(n) => *n = f(*n as usize) as f64,
        j => renumber(j, f),
    };
    match j {
        Json::Arr(items) => items.iter_mut().for_each(|j| renumber(j, f)),
        Json::Obj(fields) => {
            for (key, value) in fields {
                match (key.as_str(), value) {
                    ("index" | "paths", Json::Obj(all)) => {
                        for (id, value) in all {
                            *id = id.parse().map_or(std::mem::take(id), |n| f(n).to_string());
                            renumber(value, f);
                        }
                    }
                    ("root" | "id", value) => one(value),
                    ("items" | "fields" | "impls" | "variants" | "implementations" | "tuple", Json::Arr(ids)) => ids.iter_mut().for_each(one),
                    (_, value) => renumber(value, f),
                }
            }
        }
        _ => {}
    }
}

/// A name that Saanru can have, since some are words of its own.
fn named(name: &str) -> String {
    let name = name.trim_start_matches("r#");
    let free = matches!(crate::lexer::lex(name).as_deref(), Ok([first, ..]) if matches!(&first.tok, crate::lexer::Tok::Ident(n) if n == name));
    if free { name.to_string() } else { format!("{name}_") }
}

impl<'a> Docs<'a> {
    /// The project names the first `direct` ones of `texts`, which are joined.
    pub fn read(texts: &'a [(String, Json)], direct: usize) -> Docs<'a> {
        let names = texts[..direct].iter().map(|(n, _)| n.as_str()).collect();
        let mut docs = Docs { names, items: HashMap::new(), paths: HashMap::new(), public: HashMap::new(), order: Vec::new(), aliases: Vec::new(), wanted: BTreeSet::new(), deep: Default::default() };
        // A crate also has what it uses of others, but knows less of that.
        for own in [true, false] {
            for (_, json) in texts {
                let of = |j: &Json| (id_in(j, "crate_id") == 0) == own;
                entries(json, "index").filter(|(_, j)| of(j)).for_each(|(id, j)| { docs.items.entry(id).or_insert(j); });
                entries(json, "paths").filter(|(_, j)| of(j)).for_each(|(id, j)| {
                    docs.paths.entry(id).or_insert_with(|| list(j, "path").iter().filter_map(Json::as_str).collect());
                });
            }
        }
        for own in [true, false] {
            for (k, (name, json)) in texts[..direct].iter().enumerate() {
                docs.walk(k, name, id_in(json, "root"), own);
            }
        }
        for id in &docs.order {
            let Some(item) = docs.items.get(id).filter(|i| inner(i).0 == "type_alias" && docs.generics(i).is_empty()) else { continue };
            if let Some(t @ Ty::Own(_, args, _)) = inner(item).1.get("type").map(|t| docs.ty(t, &Env::default())).as_ref() {
                if !args.is_empty() {
                    docs.aliases.push((t.clone(), *id));
                }
            }
        }
        docs
    }

    /// Finds the public items of the crate `name`, the nearest first: its `own`, or those that
    /// it has from others.
    fn walk(&mut self, k: usize, name: &str, root: usize, own: bool) {
        let mut near = VecDeque::from([(root, vec![name.to_string()])]);
        // What a prelude has is somewhere else as well.
        let mut far = VecDeque::new();
        let mut seen = HashSet::new();
        while let Some((module, path)) = near.pop_front().or_else(|| far.pop_front()) {
            if !seen.insert(module) {
                continue;
            }
            let mut open: Vec<usize> = self.items.get(&module).map_or(Vec::new(), |m| list(inner(m).1, "items").iter().rev().filter_map(Json::as_usize).collect());
            while let Some(id) = open.pop() {
                let Some(item) = self.items.get(&id).copied().filter(|i| is_public(i)) else { continue };
                let (what, body) = inner(item);
                let (id, name) = if what == "use" { (id_in(body, "id"), text(body, "name")) } else { (id, text(item, "name")) };
                let target = self.items.get(&id).map_or("", |t| inner(t).0);
                if what == "use" && is(body, "is_glob") {
                    if target == "module" && seen.insert(id) {
                        open.extend(list(inner(self.items[&id]).1, "items").iter().rev().filter_map(Json::as_usize));
                    } else if target.is_empty() {
                        self.want(k, id);
                    }
                    continue;
                }
                let full: Vec<String> = path.iter().cloned().chain([name.to_string()]).collect();
                match target {
                    // A module of another crate counts if one of its types is needed.
                    "" if what == "use" && self.paths.get(&id).is_some_and(|p| p.len() > 1) => self.want(k, id),
                    "module" if name == "prelude" => far.push_back((id, full)),
                    "module" => near.push_back((id, full)),
                    _ if self.public.contains_key(&id) || (id >> NUMBERS == k) != own => {}
                    _ => {
                        self.public.insert(id, full);
                        self.order.push(id);
                    }
                }
            }
        }
    }

    /// The crate `k` shows the item `id`, which another one has.
    fn want(&mut self, k: usize, id: usize) {
        if let Some(name) = self.paths.get(&id).and_then(|p| p.first()).filter(|n| !matches!(**n, "std" | "core" | "alloc")) {
            self.wanted.insert((k, name.to_string()));
        }
    }

    /// The name in the standard library that `Ty::Std` has for a type or trait.
    fn std(&self, id: usize) -> Option<String> {
        match self.paths.get(&id)?.as_slice() {
            ["std" | "core" | "alloc", module, .., name] => Some(format!("{module}::{name}")),
            _ => None,
        }
    }

    fn generics(&self, item: &'a Json) -> &'a [Json] {
        inner(item).1.get("generics").map_or(&[], |g| list(g, "params"))
    }

    fn ty(&self, j: &Json, env: &Env) -> Ty {
        let (what, body) = kind(j);
        let boxed = |j: Option<&Json>| Box::new(j.map_or(Ty::Tuple(Vec::new()), |j| self.ty(j, env)));
        match what {
            "" | "infer" => Ty::Other("_".to_string()),
            "primitive" => Ty::Prim(body.as_str().unwrap_or_default().to_string()),
            "generic" => {
                let name = body.as_str().unwrap_or_default();
                env.types.get(name).cloned().unwrap_or_else(|| Ty::Param(name.to_string()))
            }
            "borrowed_ref" => Ty::Ref(self.life(body.get("lifetime"), env), is(body, "is_mutable"), boxed(body.get("type"))),
            "slice" => Ty::Slice(boxed(Some(body))),
            "array" => Ty::Array(boxed(body.get("type")), text(body, "len").to_string()),
            "tuple" => match body {
                Json::Arr(ts) => Ty::Tuple(ts.iter().map(|t| self.ty(t, env)).collect()),
                _ => Ty::Tuple(Vec::new()),
            },
            "resolved_path" => self.path(body, env),
            "qualified_path" => self.associated(body, env),
            "impl_trait" => match body {
                Json::Arr(bounds) => Ty::Bounds(self.bounds(bounds, env), String::new()),
                _ => Ty::Other("impl".to_string()),
            },
            "dyn_trait" => {
                let first = list(body, "traits").first().and_then(|t| t.get("trait"));
                match first.and_then(|t| self.std(id_in(t, "id"))) {
                    // Behind a reference, what is taken for any reader or writer will do.
                    Some(name) if matches!(name.as_str(), "io::Read" | "io::Write") => {
                        Ty::Bounds(vec![Bound { name, id: usize::MAX, args: Vec::new(), items: Vec::new(), call: None }], String::new())
                    }
                    Some(name) if name == FUTURE => Ty::Bounds(first.map(|t| self.bound(t, env)).into_iter().collect(), String::new()),
                    _ => Ty::Other(format!("dyn {}", first.map_or("_", |t| text(t, "path")))),
                }
            }
            "raw_pointer" => Ty::Other("a raw pointer".to_string()),
            "function_pointer" => Ty::Other("a pointer to a function".to_string()),
            other => Ty::Other(other.to_string()),
        }
    }

    fn life(&self, j: Option<&Json>, env: &Env) -> String {
        let name = j.and_then(Json::as_str).unwrap_or("'_");
        env.lives.get(name).cloned().unwrap_or_else(|| name.to_string())
    }

    fn arguments(&self, j: &Json, env: &Env) -> (Vec<Ty>, Vec<String>) {
        let (mut types, mut lives) = (Vec::new(), Vec::new());
        let args = j.get("args").and_then(|a| a.get("angle_bracketed"));
        for a in args.map_or(&[][..], |a| list(a, "args")) {
            match kind(a) {
                ("type", t) => types.push(self.ty(t, env)),
                ("lifetime", l) => lives.push(self.life(Some(l), env)),
                (other, _) => types.push(Ty::Other(other.to_string())),
            }
        }
        (types, lives)
    }

    fn path(&self, j: &Json, env: &Env) -> Ty {
        let id = id_in(j, "id");
        let (mut args, mut lives) = self.arguments(j, env);
        let generic = |item: &'a Json, kind_of: &'static str| self.generics(item).iter().filter(move |p| p.get("kind").is_some_and(|k| kind(k).0 == kind_of));
        if let Some(item) = self.items.get(&id) {
            if inner(item).0 == "type_alias" {
                let mut own = Env::default();
                let names = generic(item, "type").map(|p| text(p, "name").to_string());
                own.types.extend(names.zip(args));
                own.lives.extend(generic(item, "lifetime").map(|p| text(p, "name").to_string()).zip(lives));
                return inner(item).1.get("type").map_or(Ty::Other(String::new()), |t| self.ty(t, &own));
            }
            if lives.is_empty() {
                lives = generic(item, "lifetime").map(|_| "'_".to_string()).collect();
            }
            // Those with a default can be left out.
            for p in generic(item, "type").skip(args.len()) {
                let given = p.get("kind").and_then(|k| kind(k).1.get("default")).filter(|d| **d != Json::Null);
                args.push(given.map_or(Ty::Other(text(p, "name").to_string()), |t| self.ty(t, env)));
            }
        }
        let Some(name) = self.std(id) else {
            return match self.paths.get(&id).map(Vec::as_slice) {
                // Arrays whose length is a type, which the crates for cryptography have.
                Some(["generic_array", .., "GenericArray"] | ["hybrid_array", .., "Array"]) if !args.is_empty() => Ty::Array(Box::new(args.swap_remove(0)), String::new()),
                Some(["digest" | "crypto_common", .., "Output"]) => Ty::Array(Box::new(Ty::Prim("u8".to_string())), String::new()),
                // What half of the crates for networks have for a `Vec<u8>`.
                Some(["bytes", .., "Bytes"]) => std_type(BYTES),
                _ => Ty::Own(id, args, lives),
            };
        };
        if let Some(n) = name.rsplit("::").next().and_then(number_of_c) {
            return Ty::Prim(n.to_string());
        }
        match name.as_str() {
            "io::Result" => Ty::Std("result::Result".to_string(), args.into_iter().take(1).chain([Ty::Std("io::Error".to_string(), Vec::new())]).collect()),
            "fmt::Result" => Ty::Std("result::Result".to_string(), vec![Ty::Tuple(Vec::new()), Ty::Std("fmt::Error".to_string(), Vec::new())]),
            _ => Ty::Std(name, args),
        }
    }

    /// `<T as Trait>::Name`, if an implementation says what it is.
    fn associated(&self, j: &Json, env: &Env) -> Ty {
        let name = text(j, "name");
        let of = j.get("self_type").map_or(Ty::Other(String::new()), |t| self.ty(t, env));
        if let Ty::Bounds(bounds, _) = &of {
            if let Some((_, t)) = bounds.iter().flat_map(|b| &b.items).find(|(n, _)| n == name) {
                return t.clone();
            }
        }
        let wanted = j.get("trait").map_or(usize::MAX, |t| id_in(t, "id"));
        let found = self.impls(&of).into_iter().find(|(body, env)| body.get("trait").is_some_and(|t| id_in(t, "id") == wanted) && self.suits(body, env));
        found.and_then(|(body, env)| self.item_of(body, name, &env)).unwrap_or_else(|| Ty::Other(format!("{name} of {}", self.shown(&of))))
    }

    /// The associated type `name` of an implementation.
    fn item_of(&self, body: &Json, name: &str, env: &Env) -> Option<Ty> {
        let item = list(body, "items").iter().filter_map(|i| self.items.get(&i.as_usize()?)).find(|i| text(i, "name") == name)?;
        match inner(item) {
            ("assoc_type", body) => Some(self.ty(body.get("type")?, env)),
            _ => None,
        }
    }

    fn bounds(&self, bounds: &[Json], env: &Env) -> Vec<Bound> {
        let one = |b: &Json| {
            if b.get("outlives").and_then(Json::as_str) == Some(crate::lexer::STATIC) {
                return Some(Bound { name: crate::lexer::STATIC.to_string(), id: usize::MAX, args: Vec::new(), items: Vec::new(), call: None });
            }
            Some(self.bound(b.get("trait_bound")?.get("trait")?, env))
        };
        // These say nothing about what the value is.
        let says = |b: &Bound| !matches!(b.name.as_str(), "marker::Sized" | "marker::Copy" | "clone::Clone" | "fmt::Debug" | "marker::Sync" | "marker::Unpin" | "panic::UnwindSafe" | "panic::RefUnwindSafe");
        bounds.iter().filter_map(one).filter(says).collect()
    }

    /// The trait at the path `t`.
    fn bound(&self, t: &Json, env: &Env) -> Bound {
        let id = id_in(t, "id");
        let args = t.get("args");
        let call = args.and_then(|a| a.get("parenthesized")).map(|a| {
            let output = a.get("output").filter(|o| **o != Json::Null).map_or(Ty::Tuple(Vec::new()), |o| self.ty(o, env));
            (list(a, "inputs").iter().map(|t| self.ty(t, env)).collect(), Box::new(output))
        });
        let constraints = args.and_then(|a| a.get("angle_bracketed")).map_or(&[][..], |a| list(a, "constraints"));
        let items = constraints.iter().filter_map(|c| {
            let t = match kind(c.get("binding")?) {
                ("equality", t) => self.ty(t.get("type")?, env),
                (_, Json::Arr(bounds)) => Ty::Bounds(self.bounds(bounds, env), String::new()),
                _ => return None,
            };
            Some((text(c, "name").to_string(), t))
        });
        Bound { name: self.std(id).unwrap_or_default(), id, args: self.arguments(t, env).0, items: items.collect(), call }
    }

    /// What a value of type `t` gives in the end, if that is all that it is good for.
    fn awaited(&self, t: &Ty) -> Option<Ty> {
        match t {
            Ty::Bounds(bounds, _) => bounds.iter().find(|b| b.name == FUTURE)?.items.iter().find(|(n, _)| n == "Output").map(|(_, t)| t.clone()),
            Ty::Std(n, ts) if matches!(n.as_str(), "pin::Pin" | "boxed::Box") => self.awaited(ts.first()?),
            Ty::Own(id, args, _) => match self.paths.get(id)?.as_slice() {
                [_, .., "BoxFuture" | "LocalBoxFuture"] => args.last().cloned(),
                _ => None,
            },
            _ => None,
        }
    }

    /// What implements something for the type `t`, with what the names in there stand for.
    fn impls(&self, t: &Ty) -> Vec<(&'a Json, Env)> {
        let Ty::Own(id, ..) = t else { return Vec::new() };
        let Some(item) = self.items.get(id) else { return Vec::new() };
        let bodies = list(inner(item).1, "impls").iter().filter_map(|i| Some(inner(self.items.get(&i.as_usize()?)?).1));
        bodies
            .filter(|b| !is(b, "is_synthetic") && !is(b, "is_negative"))
            .filter_map(|b| {
                let mut env = Env::default();
                let pattern = b.get("blanket_impl").filter(|t| **t != Json::Null).or(b.get("for"))?;
                let shape = self.ty(pattern, &env);
                // `Vec<P::Subpixel>` can only be told once `P` is known.
                let fits = self.unify(&shape, t, &mut env) && (!shape.is_vague() || self.ty(pattern, &env).bare() == t.bare());
                fits.then(|| {
                    self.unify_calls(b, &mut env);
                    env.types.insert("Self".to_string(), t.clone());
                    (b, env)
                })
            })
            .collect()
    }

    /// `F: FnMut(&Row) -> Result<T>` says what `T` is once `F` is known.
    fn unify_calls(&self, body: &Json, env: &mut Env) {
        let Some(generics) = body.get("generics") else { return };
        let params = list(generics, "params").iter().filter_map(|p| Some((text(p, "name"), list(p.get("kind")?.get("type")?, "bounds"))));
        let wheres = list(generics, "where_predicates").iter().filter_map(|w| {
            let w = w.get("bound_predicate")?;
            Some((w.get("type")?.get("generic")?.as_str()?, list(w, "bounds")))
        });
        for (name, bounds) in params.chain(wheres) {
            let Some(Ty::Bounds(known, _)) = env.types.get(name) else { continue };
            let Some((_, output)) = known.iter().find_map(|b| b.call.clone()) else { continue };
            // The names of the implementation, not what they stand for already.
            for (_, pattern) in self.bounds(bounds, &Env::default()).iter().filter_map(|b| b.call.as_ref()) {
                self.unify(pattern, &output, env);
            }
        }
    }

    /// `GzDecoder<R>` for bytes in memory, if all that it wants is something to read or write.
    fn in_memory(&self, id: usize, item: &'a Json) -> Option<Ty> {
        let own = list(inner(item).1, "impls").iter().filter_map(|i| Some(inner(self.items.get(&i.as_usize()?)?).1)).filter(|b| b.get("trait") == Some(&Json::Null));
        // The type parameters of each implementation, in the order of those of the type.
        let own: Vec<(Vec<Ty>, &Json)> = own.filter_map(|b| match self.ty(b.get("for")?, &Env::default()) {
            Ty::Own(_, args, _) => Some((args, b)),
            _ => None,
        }).collect();
        let bytes = Ty::Std("vec::Vec".to_string(), vec![Ty::Prim("u8".to_string())]);
        let (mut args, mut lives, mut found) = (Vec::new(), Vec::new(), false);
        for p in self.generics(item) {
            let (what, body) = p.get("kind").map(kind)?;
            match what {
                "lifetime" => {
                    lives.push("'_".to_string());
                    continue;
                }
                "type" => {}
                _ => return None,
            }
            let mut wants: Vec<Bound> = self.bounds(list(body, "bounds"), &Env::default());
            for (of, b) in &own {
                if let Some(Ty::Param(name)) = of.get(args.len()) {
                    wants.extend(self.wants(b, name));
                }
            }
            let has = |names: &[&str]| wants.iter().any(|b| names.contains(&b.name.as_str()));
            let default = body.get("default").filter(|d| **d != Json::Null);
            args.push(match default {
                _ if has(&["io::Read", "io::BufRead"]) || has(&["io::Write"]) && has(&["io::Seek"]) => Ty::Std("io::Cursor".to_string(), vec![bytes.clone()]),
                _ if has(&["io::Write"]) => bytes.clone(),
                Some(t) => {
                    args.push(self.ty(t, &Env::default()));
                    continue;
                }
                None => return None,
            });
            found = true;
        }
        found.then_some(Ty::Own(id, args, lives))
    }

    /// The traits that something with type parameters wants of its parameter `name`.
    fn wants(&self, body: &Json, name: &str) -> Vec<Bound> {
        let Some(generics) = body.get("generics") else { return Vec::new() };
        let params = list(generics, "params").iter().filter(|p| text(p, "name") == name).filter_map(|p| Some(list(p.get("kind")?.get("type")?, "bounds")));
        let wheres = list(generics, "where_predicates").iter().filter_map(|w| {
            let w = w.get("bound_predicate")?;
            (w.get("type")?.get("generic")?.as_str()? == name).then(|| list(w, "bounds"))
        });
        params.chain(wheres).flat_map(|b| self.bounds(b, &Env::default())).collect()
    }

    /// What the parameters of the struct or enum `t` are.
    fn parameters(&self, t: &Ty) -> Env {
        let mut env = Env::default();
        if let Ty::Own(id, args, lives) = t {
            let all = self.items.get(id).map_or(&[][..], |i| self.generics(i));
            let named = |of: &'static str| all.iter().filter(move |p| p.get("kind").is_some_and(|k| kind(k).0 == of)).map(|p| text(p, "name").to_string());
            env.types.extend(named("type").zip(args.iter().cloned()));
            env.lives.extend(named("lifetime").zip(lives.iter().cloned()));
        }
        env
    }

    /// Whether `t` is what `pattern` says; `env` gets what its parameters are.
    fn unify(&self, pattern: &Ty, t: &Ty, env: &mut Env) -> bool {
        match (pattern, t) {
            (Ty::Other(_), _) => true,
            (Ty::Param(name), _) => env.types.entry(name.clone()).or_insert_with(|| t.clone()) == t,
            (Ty::Own(a, xs, l), Ty::Own(b, ys, m)) => {
                env.lives.extend(l.iter().cloned().zip(m.iter().cloned()));
                a == b && xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| self.unify(x, y, env))
            }
            (Ty::Std(a, xs), Ty::Std(b, ys)) => a == b && xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| self.unify(x, y, env)),
            _ => pattern == t,
        }
    }

    /// Whether `t` has the trait, as in `fmt::Display`; what is in that implementation.
    fn has(&self, t: &Ty, name: &str, arg: Option<&Ty>) -> Option<(&'a Json, Env)> {
        self.impls(t).into_iter().find(|(b, env)| {
            let Some(tr) = b.get("trait").filter(|t| **t != Json::Null) else { return false };
            let given = || self.arguments(tr, env).0;
            self.std(id_in(tr, "id")).as_deref() == Some(name) && arg.is_none_or(|a| given().first().is_some_and(|t| !is_static(t) && without_lives(t) == *a)) && self.suits(b, env)
        })
    }

    /// Whether what the type parameters of an implementation stand for has the traits that it
    /// wants of them.
    fn suits(&self, body: &Json, env: &Env) -> bool {
        let Some(generics) = body.get("generics") else { return true };
        let params = list(generics, "params").iter().filter_map(|p| Some((env.types.get(text(p, "name"))?.clone(), list(p.get("kind")?.get("type")?, "bounds"))));
        let wheres = list(generics, "where_predicates").iter().filter_map(|w| {
            let w = w.get("bound_predicate")?;
            Some((self.ty(w.get("type")?, env), list(w, "bounds")))
        });
        if self.deep.get() > 6 {
            return true;
        }
        self.deep.set(self.deep.get() + 1);
        let fine = params.chain(wheres).all(|(t, bounds)| bounds.iter().filter_map(|b| b.get("trait_bound")?.get("trait")).all(|tr| self.implements(&t, id_in(tr, "id"))));
        self.deep.set(self.deep.get() - 1);
        fine
    }

    /// Whether `t` has the trait `id`, as far as anybody has said.
    fn implements(&self, t: &Ty, id: usize) -> bool {
        let same = |b: &Json| b.get("trait").is_some_and(|t| {
            let other = id_in(t, "id");
            other == id || self.paths.contains_key(&id) && self.paths.get(&id) == self.paths.get(&other)
        });
        // Of a private one, rustdoc does not say who has it.
        let has_it = self.items.get(&id).map(|t| list(inner(t).1, "implementations"));
        if has_it.is_some_and(<[Json]>::is_empty) {
            return true;
        }
        match t {
            Ty::Own(own, ..) if self.items.contains_key(own) => {
                // The compiler finds these out by itself.
                matches!(self.std(id).as_deref(), Some("marker::Sized" | "marker::Send" | "marker::Sync" | "marker::Unpin" | "panic::UnwindSafe" | "panic::RefUnwindSafe"))
                    || self.impls(t).iter().any(|(b, env)| same(b) && self.suits(b, env))
            }
            Ty::Prim(_) | Ty::Std(..) if self.std(id).is_none() => {
                let Some(all) = has_it else { return true };
                all.iter().filter_map(|i| self.items.get(&i.as_usize()?)).any(|i| {
                    let pattern = inner(i).1.get("for").map(|t| self.ty(t, &Env::default()));
                    pattern.is_some_and(|p| self.unify(&p, t, &mut Env::default()))
                })
            }
            // Of the standard library nobody has described anything.
            Ty::Std(n, _) if n == "vec::Vec" => !matches!(self.std(id).as_deref(), Some("io::Read" | "io::BufRead" | "io::Seek")),
            _ => true,
        }
    }

    /// `t` as a person writes it, for what is not possible.
    fn shown(&self, t: &Ty) -> String {
        let all = |ts: &[Ty]| ts.iter().map(|t| self.shown(t)).collect::<Vec<_>>().join(", ");
        let with = |name: &str, ts: &[Ty]| if ts.is_empty() { name.to_string() } else { format!("{name}<{}>", all(ts)) };
        match t {
            Ty::Prim(n) | Ty::Param(n) | Ty::Other(n) => n.clone(),
            Ty::Std(n, ts) => with(n.rsplit("::").next().unwrap_or(n), ts),
            Ty::Own(id, ts, _) => with(self.paths.get(id).and_then(|p| p.last()).unwrap_or(&"_"), ts),
            Ty::Ref(_, m, t) => format!("&{}{}", if *m { "mut " } else { "" }, self.shown(t)),
            Ty::Slice(t) | Ty::Array(t, _) => format!("[{}]", self.shown(t)),
            Ty::Tuple(ts) => format!("({})", all(ts)),
            Ty::Bounds(bounds, _) => {
                let names: Vec<&str> = bounds.iter().map(|b| b.name.rsplit("::").next().filter(|n| !n.is_empty()).or_else(|| self.paths.get(&b.id)?.last().copied()).unwrap_or("_")).collect();
                format!("impl {}", if names.is_empty() { "_".to_string() } else { names.join(" + ") })
            }
        }
    }

    /// `t` as rustc reads it, if it can be written down in another crate.
    fn written(&self, t: &Ty) -> Option<String> {
        let all = |ts: &[Ty]| ts.iter().map(|t| self.written(t)).collect::<Option<Vec<_>>>();
        let with = |name: String, args: Vec<String>| if args.is_empty() { name } else { format!("{name}<{}>", args.join(", ")) };
        Some(match t {
            Ty::Prim(n) => n.clone(),
            // Only its own crate has it.
            Ty::Std(n, _) if n == BYTES => return None,
            Ty::Std(n, ts) => with(format!("std::{n}"), all(ts)?),
            Ty::Own(id, ts, lives) => {
                let path = self.public.get(id)?.join("::");
                with(path, lives.iter().map(|_| crate::lexer::STATIC.to_string()).chain(all(ts)?).collect())
            }
            Ty::Tuple(ts) => format!("({}{})", all(ts)?.join(", "), if ts.len() == 1 { "," } else { "" }),
            Ty::Slice(t) => format!("[{}]", self.written(t)?),
            Ty::Array(t, n) if is_length(n) => format!("[{}; {n}]", self.written(t)?),
            Ty::Ref(_, m, t) => format!("&{} {}{}", crate::lexer::STATIC, if *m { "mut " } else { "" }, self.written(t)?),
            _ => return None,
        })
    }
}

fn without_lives(t: &Ty) -> Ty {
    match t {
        Ty::Ref(_, m, t) => Ty::Ref(String::new(), *m, Box::new(without_lives(t))),
        t => t.clone(),
    }
}
/// Whether `t` is a reference to what is there for good.
fn is_static(t: &Ty) -> bool {
    matches!(t, Ty::Ref(life, ..) if life == crate::lexer::STATIC)
}
/// A name as code of Rust has it.
fn rust_word(name: &str) -> String {
    if crate::raw::is_reserved(crate::ast::Lang::Rust, name) { format!("r#{name}") } else { name.to_string() }
}
fn str_ref() -> Ty {
    Ty::Ref(String::new(), false, Box::new(Ty::Prim("str".to_string())))
}
fn std_type(name: &str) -> Ty {
    Ty::Std(name.to_string(), Vec::new())
}
/// What the types of C are for programs of 64 bits.
fn number_of_c(name: &str) -> Option<&'static str> {
    Some(match name {
        "c_schar" => "i8",
        "c_uchar" => "u8",
        "c_short" => "i16",
        "c_ushort" => "u16",
        "c_int" => "i32",
        "c_uint" => "u32",
        "c_long" if !cfg!(windows) => "i64",
        "c_ulong" if !cfg!(windows) => "u64",
        "c_longlong" => "i64",
        "c_ulonglong" => "u64",
        "c_float" => "f32",
        "c_double" => "f64",
        _ => return None,
    })
}
fn is_number(name: &str) -> bool {
    matches!(name, "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "f32" | "f64" | "bool")
}
fn is_wide(name: &str) -> bool {
    matches!(name, "isize" | "usize" | "i128" | "u128")
}

/// One module, which is a file.
#[derive(Default)]
struct Module {
    /// The types of other modules by their short names.
    uses: BTreeMap<String, String>,
    own: HashSet<String>,
    text: String,
    /// What has no counterpart, and why.
    missing: Vec<(String, String)>,
}

struct Gen<'a> {
    docs: &'a Docs<'a>,
    refused: &'a HashSet<String>,
    modules: BTreeMap<Vec<String>, Module>,
    known: HashMap<(usize, Vec<Ty>), Option<Known>>,
    /// The types that were found and have no text yet.
    queue: VecDeque<(Ty, Known)>,
    /// Where the function is that is being written.
    here: Vec<String>,
    /// Structs and enums that are being looked at, since one can contain itself.
    looking: Vec<usize>,
    /// Type parameters that the function in Saanru has as well: any type of Saanru can be there,
    /// and rustc says whether it is one that the crate takes.
    open: Vec<String>,
    /// Those that have to be, because the result has them.
    kept: Vec<String>,
    /// The type whose method is being written. It stays what it is there, also one that is an
    /// iterator.
    of: Option<Ty>,
    /// Whether a parameter of the function can be a text or a number, and which one it is now.
    either: bool,
    number: bool,
    wanted: BTreeSet<Wanted>,
}

/// The files of the modules for all crates, as the path to each and its text, and the crates
/// that would have to be described for more.
///
/// What is in `refused` does not build, by its name in Saanru.
pub fn modules(docs: &Docs, refused: &HashSet<String>) -> (Vec<(Vec<String>, String)>, BTreeSet<Wanted>) {
    let mut g = Gen {
        docs,
        refused,
        modules: docs.names.iter().map(|n| (vec![n.to_string()], Module::default())).collect(),
        known: HashMap::new(),
        queue: VecDeque::new(),
        here: Vec::new(),
        looking: Vec::new(),
        open: Vec::new(),
        kept: Vec::new(),
        of: None,
        either: false,
        number: false,
        wanted: docs.wanted.clone(),
    };
    for id in &docs.order {
        let Some(item) = docs.items.get(id) else { continue };
        let generic = docs.generics(item).iter().any(|p| p.get("kind").is_some_and(|k| kind(k).0 != "lifetime"));
        if let (true, [module @ .., name]) = (matches!(inner(item).0, "struct" | "enum" | "union") && !generic, docs.public[id].as_slice()) {
            g.modules.entry(module.to_vec()).or_default().own.insert(name.clone());
        }
    }
    for id in &docs.order {
        let Some(item) = docs.items.get(id) else { continue };
        g.here = docs.public[id][..docs.public[id].len() - 1].to_vec();
        match inner(item).0 {
            "struct" | "enum" | "union" if docs.generics(item).iter().all(|p| p.get("kind").is_some_and(|k| kind(k).0 == "lifetime")) => {
                let lives = docs.generics(item).iter().map(|_| "'_".to_string()).collect();
                let _ = g.own(&Ty::Own(*id, Vec::new(), lives));
            }
            "struct" | "enum" => {
                if let Some(t) = docs.in_memory(*id, item) {
                    let _ = g.own(&t);
                }
            }
            "function" => {
                let path: Vec<String> = docs.public[id].iter().map(|n| rust_word(n)).collect();
                g.function(item, &path.join("::"), None, &Env::default());
            }
            "constant" => g.constant(item, &docs.public[id]),
            _ => {}
        }
    }
    while let Some((t, known)) = g.queue.pop_front() {
        g.declare(&t, &known);
    }
    let paths: Vec<Vec<String>> = g.modules.keys().cloned().collect();
    for path in &paths {
        for n in 1..path.len() {
            g.modules.entry(path[..n].to_vec()).or_default();
        }
    }
    let mut files = Vec::new();
    for (path, m) in g.modules {
        let mut text = format!("//! `{}` for Saanru, written by `saanru install rust`. It is written again when the crate\n//! changes, so put functions of your own into another file.\n\nmod std;\n", path.join("::"));
        m.uses.values().for_each(|full| text.push_str(&format!("use {full};\n")));
        text.push('\n');
        text.push_str(&m.text);
        if !m.missing.is_empty() {
            text.push_str("\n// Without a counterpart in Saanru. Write an `extern rust fn` around what you need.\n");
            let mut why: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            m.missing.iter().for_each(|(name, reason)| why.entry(reason).or_default().push(name));
            why.iter().for_each(|(reason, names)| text.push_str(&format!("//   {}: {reason}\n", names.join(", "))));
        }
        files.push((path, text));
    }
    (files, g.wanted)
}

/// `text` as `saanru fmt` has it.
pub fn formatted(text: String) -> String {
    let parsed = crate::lexer::lex(&text).ok().and_then(|t| crate::parser::Parser::new(t).parse_program().ok());
    parsed.map(|p| crate::fmt::format_program(&p, &text)).unwrap_or(text)
}

impl<'a> Gen<'a> {
    /// `saanru` with short names, which the module that is being written gets a `use` for.
    fn short(&mut self, saanru: &str) -> String {
        let here = format!("rust::{}", self.here.join("::"));
        let module = self.modules.entry(self.here.clone()).or_default();
        let mut out = String::new();
        let mut rest = saanru;
        while !rest.is_empty() {
            let end = rest.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | ':'))).unwrap_or(rest.len());
            let (word, after) = rest.split_at(end.max(1).min(rest.len()));
            rest = after;
            let Some((of, name)) = word.rsplit_once("::") else {
                out.push_str(word);
                continue;
            };
            if of == here {
                out.push_str(name);
            } else if !module.own.contains(name) && module.uses.entry(name.to_string()).or_insert_with(|| word.to_string()) == word {
                out.push_str(name);
            } else {
                out.push_str(word);
            }
        }
        out
    }

    fn write(&mut self, text: &str) {
        self.modules.entry(self.here.clone()).or_default().text.push_str(text);
    }

    /// The type of Saanru for one of a crate.
    fn own(&mut self, t: &Ty) -> Fits<Known> {
        let Ty::Own(id, args, _) = t else { return Err(self.docs.shown(t)) };
        let key = (*id, args.clone());
        if let Some(known) = self.known.get(&key) {
            return known.clone().ok_or_else(|| self.docs.shown(t));
        }
        let found = self.make(t);
        self.known.insert(key, found.clone());
        let known = found.ok_or_else(|| self.docs.shown(t))?;
        self.queue.push_back((t.clone(), known.clone()));
        Ok(known)
    }

    fn make(&mut self, t: &Ty) -> Option<Known> {
        let Ty::Own(id, args, lives) = t else { return None };
        let docs = self.docs;
        let Some(item) = docs.items.get(id) else {
            self.wanted.insert((id >> NUMBERS, docs.paths.get(id)?.first()?.to_string()));
            return None;
        };
        if !matches!(inner(item).0, "struct" | "enum" | "union") || !args.iter().all(|t| docs.written(t).is_some() && !matches!(t, Ty::Ref(..))) {
            return None;
        }
        // A method can return its own type around itself, and so on without end.
        if args.iter().any(|t| t.depth() > 1 && !in_memory(t) || !lives_in(t).is_empty()) {
            return None;
        }
        // The crate may have a name for it.
        let alias = docs.aliases.iter().find(|(x, _)| matches!(x, Ty::Own(i, ts, _) if i == id && ts == args)).map(|(_, id)| id);
        let (name, module) = docs.public.get(alias.unwrap_or(id))?.split_last()?;
        // `Reader<File>` is `ReaderFile`, but one of what is in memory is just a `Reader`.
        let memory = !args.is_empty() && args.iter().all(in_memory) && !self.modules.get(module).is_some_and(|m| m.own.contains(name));
        let mut name = if alias.is_some() || memory { name.clone() } else { args.iter().fold(name.clone(), |n, t| n + &joined(&docs.shown(t))) };
        if !args.is_empty() {
            let own = &mut self.modules.entry(module.to_vec()).or_default().own;
            while !own.insert(name.clone()) {
                name.push('_');
            }
        }
        let saanru = format!("rust::{}::{name}", module.join("::"));
        if self.refused.contains(&saanru) {
            return None;
        }
        let plain = lives.is_empty() && self.parts(t, item).is_some();
        Some(Known { saanru, plain, clones: docs.has(t, "clone::Clone", None).is_some() })
    }

    /// The fields of a struct or the variants of an enum, if Saanru has a type for all of them.
    /// Those of a tuple struct are `_0` and so on.
    fn parts(&mut self, t: &Ty, item: &Json) -> Option<Vec<(String, Vec<String>)>> {
        let (docs, env) = (self.docs, self.docs.parameters(t));
        let Ty::Own(id, ..) = t else { return None };
        if self.looking.contains(id) || self.looking.len() > 8 || docs.has(t, "drop::Drop", None).is_some() {
            return None;
        }
        self.looking.push(*id);
        let field = |g: &mut Self, id: &Json| {
            let f = docs.items.get(&id.as_usize()?).filter(|f| is_public(f))?;
            let name = text(f, "name").to_string();
            Some((name, g.field(&docs.ty(inner(f).1, &env))?))
        };
        let (what, body) = inner(item);
        let shape = body.get("kind").map_or(("", &Json::Null), kind);
        let found = match (what, shape) {
            ("struct", ("plain", fields)) if !is(fields, "has_stripped_fields") && !is_marked(item, "non_exhaustive") => {
                let fields = list(fields, "fields").iter().map(|f| field(self, f).filter(|(n, _)| named(n) == *n));
                fields.map(|f| f.map(|(n, t)| (n, vec![t]))).collect()
            }
            ("struct", ("unit", _)) if !is_marked(item, "non_exhaustive") => Some(Vec::new()),
            ("struct", ("tuple", Json::Arr(fields))) if !fields.is_empty() && !is_marked(item, "non_exhaustive") => {
                fields.iter().enumerate().map(|(i, f)| Some((format!("_{i}"), vec![field(self, f)?.1]))).collect()
            }
            ("enum", _) if !is(body, "has_stripped_variants") && !list(body, "variants").is_empty() => {
                let variant = |g: &mut Self, id: &Json| {
                    let v = docs.items.get(&id.as_usize()?)?;
                    let name = text(v, "name").to_string();
                    let payload = match inner(v).1.get("kind").map(kind)? {
                        ("plain", _) => Vec::new(),
                        ("tuple", Json::Arr(fields)) if fields.len() <= 6 => fields.iter().map(|f| Some(field(g, f)?.1)).collect::<Option<_>>()?,
                        _ => return None,
                    };
                    Some((name, payload)).filter(|(n, _)| named(n) == *n && !is_marked(v, "non_exhaustive"))
                };
                list(body, "variants").iter().map(|v| variant(self, v)).collect()
            }
            _ => None,
        };
        self.looking.pop();
        found
    }

    /// The type of Saanru for a field whose value `Take` and `Give` turn into the other.
    fn field(&mut self, t: &Ty) -> Option<String> {
        Some(match t {
            Ty::Prim(n) if is_number(n) => n.clone(),
            Ty::Prim(n) if is_wide(n) => "i64".to_string(),
            Ty::Prim(n) if n == "char" => TEXT.to_string(),
            Ty::Tuple(ts) if (1..=6).contains(&ts.len()) => format!("({})", ts.iter().map(|t| self.field(t)).collect::<Option<Vec<_>>>()?.join(", ")),
            Ty::Array(t, n) if n.parse::<u32>().is_ok_and(|n| n <= 1024) => format!("[{}; {n}]", self.field(t)?),
            Ty::Std(n, ts) => match (n.as_str(), ts.as_slice()) {
                ("string::String" | "path::PathBuf" | "ffi::OsString", _) => TEXT.to_string(),
                ("time::Duration", _) => "f64".to_string(),
                ("boxed::Box" | "rc::Rc" | "sync::Arc", [Ty::Prim(n)]) if n == "str" => TEXT.to_string(),
                ("borrow::Cow", [Ty::Prim(n)]) if n == "str" => TEXT.to_string(),
                ("vec::Vec" | "collections::VecDeque", [t, ..]) => format!("{VEC}<{}>", self.field(t)?),
                ("option::Option", [t]) => format!("{MAYBE}<{}>", self.field(t)?),
                ("collections::HashMap" | "collections::BTreeMap", [k, v, ..]) => format!("std::map::Map<{}, {}>", self.key(k)?, self.field(v)?),
                ("collections::HashSet" | "collections::BTreeSet", [k, ..]) => format!("std::set::Set<{}>", self.key(k)?),
                _ => return None,
            },
            Ty::Own(..) => self.own(t).ok().filter(|k| k.plain)?.saanru,
            _ => return None,
        })
    }

    /// The same for the key of a map, which has to be hashed.
    fn key(&mut self, t: &Ty) -> Option<String> {
        self.field(t).filter(|t| !matches!(t.as_str(), "f32" | "f64") && !t.contains('<'))
    }

    /// Writes a type and its methods.
    fn declare(&mut self, t: &Ty, known: &Known) {
        let Ty::Own(id, ..) = t else { return };
        let docs = self.docs;
        let item = docs.items[id];
        let Some(rust) = docs.written(t) else { return };
        let mut path = known.saanru.split("::").skip(1).map(str::to_string).collect::<Vec<_>>();
        let name = path.pop().unwrap_or_default();
        self.here = path;
        let mut out = documentation(item, "");
        let parts = if known.plain { self.parts(t, item) } else { None };
        match (&parts, inner(item).0) {
            (Some(variants), "enum") => {
                let shown: Vec<String> = variants.iter().map(|(n, ts)| if ts.is_empty() { n.clone() } else { format!("{n}({})", self.short(&ts.join(", "))) }).collect();
                let _ = writeln!(out, "extern rust enum {name} = {rust} {{\n    {},\n}}", shown.join(",\n    "));
            }
            (Some(fields), _) => {
                let shown: String = fields.iter().map(|(n, ts)| format!("    {n}: {},\n", self.short(&ts.join("")))).collect();
                let _ = writeln!(out, "extern rust struct {name} = {rust} {{\n{shown}}}");
            }
            _ => {
                let _ = writeln!(out, "extern rust type {name} = {rust};");
            }
        }
        self.write(&out);

        let mut methods = Methods { of: known.saanru.clone(), refused: self.refused, ..Methods::default() };
        // Of a struct that is not copied, the fields that everybody can see.
        if let (None, "struct", Some(("plain", fields))) = (&parts, inner(item).0, inner(item).1.get("kind").map(kind)) {
            let env = docs.parameters(t);
            for f in list(fields, "fields").iter().filter_map(|f| docs.items.get(&f.as_usize()?)).filter(|f| is_public(f)) {
                self.accessors(f, &env, &mut methods);
            }
        }
        for (body, env) in docs.impls(t).into_iter().filter(|(b, env)| docs.suits(b, env)) {
            let of = body.get("trait").filter(|t| **t != Json::Null);
            match of {
                None => self.inherent(body, &env, t, known, &rust, &mut methods),
                Some(tr) => methods.traits.push((body, env, tr)),
            }
        }
        for (body, env, tr) in std::mem::take(&mut methods.traits) {
            self.of_trait(body, &env, tr, t, known, &rust, &mut methods);
        }
        if !methods.text.is_empty() {
            self.write(&format!("\nimpl {name} {{\n{}}}\n", methods.text.join("")));
        }
        self.write("\n");
        let missing = methods.missing.into_iter().map(|(n, why)| (format!("{name}::{n}"), why));
        self.modules.entry(self.here.clone()).or_default().missing.extend(missing);
    }

    /// Functions that read a field and set it.
    fn accessors(&mut self, f: &Json, env: &Env, methods: &mut Methods) {
        let (field, t) = (text(f, "name"), self.docs.ty(inner(f).1, env));
        let name = named(field);
        let word = if name == field { field.to_string() } else { format!("r#{field}") };
        let shared = Ty::Ref("'_".to_string(), false, Box::new(t.clone()));
        if let Ok(way) = self.given(&shared) {
            let saanru = self.short(&way.saanru);
            methods.add(&name, format!("{}    extern rust fn {name}(&self) -> {saanru} {{ {} }}\n", documentation(f, "    "), way.on(&format!("(&self.{word})"))));
        }
        // What is lent for the call cannot stay there.
        if let Ok(way) = if is_owned(&t) { self.taken(&t) } else { Err(String::new()) } {
            let saanru = self.short(&way.saanru);
            methods.add(&format!("set_{field}"), format!("    extern rust fn set_{field}(&mut self, value: {saanru}) {{ self.{word} = {}; }}\n", way.on("value")));
        }
    }

    fn inherent(&mut self, body: &Json, env: &Env, t: &Ty, known: &Known, rust: &str, methods: &mut Methods) {
        for item in list(body, "items").iter().filter_map(|i| self.docs.items.get(&i.as_usize()?).copied()) {
            let name = text(item, "name");
            if !is_public(item) || item.get("deprecation").is_some_and(|d| *d != Json::Null) {
                continue;
            }
            let path = format!("{}::{}", callable(rust), rust_word(name));
            match inner(item) {
                ("function", _) => self.method(item, name, &path, env, t, known, methods),
                ("assoc_const", body) => {
                    let Some(ty) = body.get("type").map(|j| self.docs.ty(j, env)) else { continue };
                    if let Ok(way) = self.given(&ty) {
                        let saanru = self.short(&way.saanru);
                        methods.add(name, format!("{}    extern rust fn {name}() -> {saanru} {{ {} }}\n", documentation(item, "    "), way.on(&path)));
                    }
                }
                _ => {}
            }
        }
    }

    fn method(&mut self, item: &Json, name: &str, path: &str, env: &Env, t: &Ty, known: &Known, methods: &mut Methods) {
        if methods.names.contains(&named(name)) {
            return;
        }
        for (name, made) in self.signatures(item, name, path, Some((t, known)), env) {
            match made {
                Ok((text, more)) => methods.add(&named(&name), format!("{}{}    {text}\n", documentation(item, "    "), commented(&more, "    "))),
                Err(why) => methods.missing.push((name, why)),
            }
        }
    }

    /// The methods that `t` has from a trait.
    fn of_trait(&mut self, body: &Json, env: &Env, tr: &Json, t: &Ty, known: &Known, rust: &str, methods: &mut Methods) {
        let (id, docs) = (id_in(tr, "id"), self.docs);
        let args = docs.arguments(tr, env).0;
        let mut add = |name: &str, text: String| methods.add(name, format!("    {text}\n"));
        if let Some(name) = docs.std(id) {
            let own = known.saanru.rsplit("::").next().unwrap_or_default();
            match name.as_str() {
                "fmt::Display" => add("to_string", "extern rust fn to_string(&self) -> String = std::string::ToString::to_string;".into()),
                "clone::Clone" if !known.plain => add("clone", format!("extern rust fn clone(&self) -> {own} {{ Clone::clone(self) }}")),
                "default::Default" => add("default", format!("extern rust fn default() -> {own} = <{rust} as Default>::default;")),
                "str::FromStr" if !docs.items.is_empty() => add("from_str", format!("extern rust fn from_str(text: str) -> {} {{ text.parse::<{rust}>().map_err(|e| saanru_said!(e)) }}", self.short(&format!("{RESULT}<{}, String>", known.saanru)))),
                "cmp::PartialEq" if !known.plain && args.first().is_none_or(|a| a == t) => add("eq", format!("extern rust fn eq(&self, other: &{own}) -> bool {{ PartialEq::eq(self, other) }}")),
                "cmp::PartialOrd" if !known.plain && args.first().is_none_or(|a| a == t) && docs.has(t, "cmp::Ord", None).is_some() => add("cmp", format!("extern rust fn cmp(&self, other: &{own}) -> i64 {{ Ord::cmp(self, other) as i64 }}")),
                "convert::From" => {
                    let Some(from) = args.first().filter(|a| *a != t && !matches!(a, Ty::Param(_))) else { return };
                    let Ok(way) = self.taken(from) else { return };
                    let short = joined(&docs.shown(from)).to_lowercase();
                    let saanru = self.short(&way.saanru);
                    methods.add(&format!("from_{short}"), format!("    extern rust fn from_{short}(value: {saanru}) -> {own} {{ <{rust}>::from({}) }}\n", way.on("value")));
                }
                "ops::Add" | "ops::Sub" | "ops::Mul" | "ops::Div" | "ops::Rem" if !known.plain && args.first().is_none_or(|a| a == t) => {
                    let method = name[5..].to_lowercase();
                    if docs.item_of(body, "Output", env).as_ref() == Some(t) {
                        let clone = if known.clones { ("&self", format!("&{own}"), "self.clone()", "other.clone()") } else { ("self", own.to_string(), "self", "other") };
                        methods.add(&method, format!("    extern rust fn {method}({}, other: {}) -> {own} {{ std::ops::{}::{method}({}, {}) }}\n", clone.0, clone.1, &name[5..], clone.2, clone.3));
                    }
                }
                "ops::Neg" if known.clones && !known.plain && docs.item_of(body, "Output", env).as_ref() == Some(t) => {
                    methods.add("neg", format!("    extern rust fn neg(&self) -> {own} {{ -self.clone() }}\n"));
                }
                "iter::Iterator" => {
                    let Some(item) = docs.item_of(body, "Item", env) else { return };
                    let next = Ty::Std("option::Option".to_string(), vec![item.clone()]);
                    let refers = if lives_in(&item).is_empty() { "" } else { "borrows {} " };
                    if let Ok(way) = self.result(&next, "next") {
                        let saanru = self.short(&way.saanru);
                        methods.add("next", format!("    extern rust fn next(&mut self) -> {saanru} {refers}{{ {} }}\n", way.on("Iterator::next(self)")));
                    }
                    let all = Ty::Bounds(vec![Bound { name: name.clone(), id: usize::MAX, args: Vec::new(), items: vec![("Item".to_string(), item)], call: None }], String::new());
                    if let Ok(way) = self.result(&all, "collect") {
                        let saanru = self.short(&way.saanru);
                        methods.add("collect", format!("    extern rust fn collect(self) -> {saanru} {{ {} }}\n", way.on("self")));
                    }
                }
                // `for x in it` has to have what it goes through.
                "iter::IntoIterator" if docs.has(t, "iter::Iterator", None).is_none() => {
                    let Some(item) = docs.item_of(body, "Item", env) else { return };
                    let all = Ty::Bounds(vec![Bound { name: "iter::Iterator".to_string(), id: usize::MAX, args: Vec::new(), items: vec![("Item".to_string(), item)], call: None }], String::new());
                    if let Ok(way) = self.result(&all, "into_iter") {
                        let saanru = self.short(&way.saanru);
                        methods.add("into_iter", format!("    extern rust fn into_iter(self) -> {saanru} {{ {} }}\n", way.on("IntoIterator::into_iter(self)")));
                    }
                }
                "future::Future" | "future::IntoFuture" => {
                    let Some(item) = docs.item_of(body, "Output", env) else { return };
                    if let Ok(way) = self.result(&item, "wait") {
                        let ret = if way.saanru == "()" { String::new() } else { format!("-> {} ", self.short(&way.saanru)) };
                        methods.add("wait", format!("    extern rust fn wait(self) {ret}{{ {} }}\n", way.on("self.await")));
                    }
                }
                "io::Read" => {
                    let text = self.short(&format!("{RESULT}<String, String>"));
                    let bytes = self.short(&format!("{RESULT}<{VEC}<u8>, String>"));
                    methods.add("read_to_string", format!("    extern rust fn read_to_string(&mut self) -> {text} {{ let mut s = String::new(); std::io::Read::read_to_string(self, &mut s)?; Ok(s) }}\n"));
                    methods.add("read_to_end", format!("    extern rust fn read_to_end(&mut self) -> {bytes} {{ let mut v = Vec::new(); std::io::Read::read_to_end(self, &mut v)?; Ok(v) }}\n"));
                }
                "io::Write" => {
                    let done = self.short(&format!("{RESULT}<(), String>"));
                    let bytes = self.short(&format!("{VEC}<u8>"));
                    methods.add("write_all", format!("    extern rust fn write_all(&mut self, data: &{bytes}) -> {done} {{ Ok(std::io::Write::write_all(self, data)?) }}\n"));
                    methods.add("flush", format!("    extern rust fn flush(&mut self) -> {done} {{ Ok(std::io::Write::flush(self)?) }}\n"));
                }
                _ => {}
            }
            return;
        }
        // A trait that nobody outside can name has no methods outside.
        let Some(path) = docs.public.get(&id) else { return };
        let Some(given) = args.iter().map(|t| docs.written(t)).collect::<Option<Vec<_>>>() else { return };
        let given = if given.is_empty() { String::new() } else { format!("<{}>", given.join(", ")) };
        let through = format!("<{rust} as {}{given}>", path.join("::"));
        let mut env = env.clone();
        let own = list(body, "items").iter().filter_map(|i| docs.items.get(&i.as_usize()?).copied());
        let provided: Vec<&str> = list(body, "provided_trait_methods").iter().filter_map(Json::as_str).collect();
        let all = docs.items.get(&id).map_or(&[][..], |t| list(inner(t).1, "items"));
        let names = docs.items.get(&id).map_or(&[][..], |t| docs.generics(t)).iter().map(|p| text(p, "name").to_string());
        env.types.extend(names.zip(args));
        let rest = all.iter().filter_map(|i| docs.items.get(&i.as_usize()?).copied()).filter(|i| provided.contains(&text(i, "name")));
        for item in own.chain(rest) {
            let name = text(item, "name");
            if inner(item).0 == "function" && item.get("deprecation").is_none_or(|d| *d == Json::Null) {
                self.method(item, name, &format!("{through}::{}", rust_word(name)), &env, t, known, methods);
            }
        }
    }

    fn function(&mut self, item: &Json, path: &str, owner: Option<(&Ty, &Known)>, env: &Env) {
        let name = text(item, "name");
        let name = path.rsplit("::").next().unwrap_or(name).trim_start_matches("r#");
        if item.get("deprecation").is_some_and(|d| *d != Json::Null) {
            return;
        }
        for (name, made) in self.signatures(item, name, path, owner, env) {
            match made {
                Ok(_) if self.refused.contains(&format!("rust::{}::{name}", self.here.join("::"))) => {
                    self.modules.entry(self.here.clone()).or_default().missing.push((name, REFUSED.to_string()));
                }
                Ok((text, more)) => self.write(&format!("{}{}{text}\n\n", documentation(item, ""), commented(&more, ""))),
                Err(why) => self.modules.entry(self.here.clone()).or_default().missing.push((name, why)),
            }
        }
    }

    fn constant(&mut self, item: &Json, path: &[String]) {
        let name = path.last().cloned().unwrap_or_default();
        let body = inner(item).1;
        let (Some(t), Some(value)) = (body.get("type").map(|t| self.docs.ty(t, &Env::default())), body.get("const")) else { return };
        let literal = match (&t, text(value, "value")) {
            (Ty::Prim(n), v) if is_number(n) || is_wide(n) => Some(v.trim_end_matches(n.as_str()).trim_end_matches('_').replace('_', "")).filter(|v| v.parse::<f64>().is_ok_and(f64::is_finite) || matches!(v.as_str(), "true" | "false")),
            _ => None,
        };
        let docs = documentation(item, "");
        match (&t, literal) {
            (Ty::Prim(n), Some(v)) => {
                let saanru = if is_wide(n) { "i64" } else { n };
                let v = if saanru.starts_with('f') && !v.contains(['.', 'e']) { format!("{v}.0") } else { v };
                if saanru == "bool" || saanru.starts_with('f') || v.parse::<i128>().is_ok_and(|v| i64::try_from(v).is_ok()) {
                    self.write(&format!("{docs}const {name}: {saanru} = {v};\n\n"));
                }
            }
            _ => {
                if let Ok(way) = self.given(&t) {
                    let saanru = self.short(&way.saanru);
                    self.write(&format!("{docs}extern rust fn {name}() -> {saanru} {{ {} }}\n\n", way.on(&path.join("::"))));
                }
            }
        }
    }

    /// The function under its name, and as `name_at` if it finds something by a text or by a
    /// number.
    fn signatures(&mut self, item: &Json, name: &str, path: &str, owner: Option<(&Ty, &Known)>, env: &Env) -> Vec<(String, Fits<(String, String)>)> {
        (self.either, self.number) = (false, false);
        self.of = owner.map(|(t, _)| t.bare());
        let mut all = vec![(name.to_string(), self.signature(item, name, path, owner, env))];
        if self.either && all[0].1.is_ok() {
            self.number = true;
            let name = format!("{name}_at");
            all.extend(Some((name.clone(), self.signature(item, &name, path, owner, env))).filter(|(_, made)| made.is_ok()));
        }
        all
    }

    /// `extern rust fn name(...) -> T = path;`, or with code that converts what crosses, and
    /// what there is to say about its type parameters.
    fn signature(&mut self, item: &Json, name: &str, path: &str, owner: Option<(&Ty, &Known)>, env: &Env) -> Fits<(String, String)> {
        let docs = self.docs;
        let f = inner(item).1;
        let header = f.get("header").ok_or("no header")?;
        if is(header, "is_unsafe") {
            return Err("it is `unsafe`".to_string());
        }
        if !docs.suits(f, env) {
            return Err("this type lacks a trait for it".to_string());
        }
        // What each type parameter can be, and what one is when the result has it.
        let (mut any, mut chosen) = (env.clone(), env.clone());
        let wheres = f.get("generics").map_or(&[][..], |g| list(g, "where_predicates"));
        let predicate = |w: &Json| {
            let p = w.get("bound_predicate")?;
            Some((p.get("type")?.clone(), list(p, "bounds").to_vec()))
        };
        let raw = |env: &Env| f.get("sig").and_then(|s| s.get("output")).filter(|o| **o != Json::Null).map_or(Ty::Tuple(Vec::new()), |o| docs.ty(o, env));
        // The function in Saanru waits.
        let waits = is(header, "is_async") || docs.awaited(&raw(env)).is_some();
        let raw = |env: &Env| { let t = raw(env); docs.awaited(&t).unwrap_or(t) };
        let returned = raw(env);
        (self.open, self.kept) = (Vec::new(), Vec::new());
        // Where bytes are written that the function in Saanru returns.
        let mut writes = false;
        let all_bounds = docs.generics(item).iter().filter_map(|p| p.get("kind")?.get("type").map(|t| list(t, "bounds"))).chain(wheres.iter().filter_map(|w| w.get("bound_predicate").map(|p| list(p, "bounds"))));
        let inputs = f.get("sig").map_or(&[][..], |s| list(s, "inputs")).iter().filter_map(|i| if let Json::Arr(pair) = i { pair.get(1).map(|j| docs.ty(j, env)) } else { None });
        let whole: Vec<Ty> = all_bounds.map(|b| Ty::Bounds(docs.bounds(b, env), String::new())).chain(inputs).chain([returned.clone()]).collect();
        // Twice, since the bounds of one can name a later one.
        for p in docs.generics(item).iter().chain(docs.generics(item)) {
            let (what, body) = p.get("kind").map_or(("", &Json::Null), kind);
            let name = text(p, "name");
            match what {
                "lifetime" => continue,
                "type" => {}
                _ => return Err(format!("the constant `{name}` is a parameter of its type")),
            }
            let of = |t: &Json| kind(t) == ("generic", &Json::str(name));
            let more = wheres.iter().filter_map(predicate);
            let mut bounds = docs.bounds(list(body, "bounds"), &any);
            for (t, b) in more {
                if of(&t) {
                    bounds.extend(docs.bounds(&b, &any));
                } else if let ("qualified_path", q) = kind(&t) {
                    // `where I::Item: AsRef<str>`
                    if q.get("self_type").is_some_and(of) {
                        let item = (text(q, "name").to_string(), Ty::Bounds(docs.bounds(&b, &any), String::new()));
                        bounds.iter_mut().filter(|b| b.name.starts_with("iter::")).for_each(|b| b.items.push(item.clone()));
                    }
                } else if docs.bounds(&b, &any).iter().any(|b| matches!(b.name.as_str(), "convert::From" | "convert::TryFrom") && b.args.first() == Some(&Ty::Param(name.to_string()))) {
                    // `where Uri: TryFrom<T>`: most are made from text.
                    bounds.push(Bound { name: "convert::Into".to_string(), id: usize::MAX, args: vec![std_type("string::String")], items: Vec::new(), call: None });
                }
            }
            let bytes = Ty::Std("vec::Vec".to_string(), vec![Ty::Prim("u8".to_string())]);
            let stands: Option<Ty> = bounds.iter().find_map(|b| match b.name.as_str() {
                "io::Read" | "io::BufRead" => Some(Ty::Std("io::Cursor".to_string(), vec![bytes.clone()])),
                "io::Write" if bounds.iter().any(|b| b.name == "io::Seek") => Some(Ty::Std("io::Cursor".to_string(), vec![bytes.clone()])),
                "io::Write" => Some(bytes.clone()),
                _ => None,
            });
            // What only ever goes wrong is the text that it is in Saanru.
            if whole.iter().any(|t| t.mentions(name)) && !whole.iter().any(|t| t.without_errors().mentions(name)) {
                if !bounds.iter().all(|b| matches!(b.name.as_str(), "convert::From" | crate::lexer::STATIC)) {
                    return Err(format!("nothing says what the error `{name}` is"));
                }
                any.types.insert(name.to_string(), Ty::Other(ERROR.to_string()));
                chosen.types.insert(name.to_string(), Ty::Other(ERROR.to_string()));
                continue;
            }
            // Nobody else can have a trait that no type has yet.
            let empty = |b: &Bound| b.name.is_empty() && docs.items.get(&b.id).is_some_and(|t| list(inner(t).1, "implementations").is_empty());
            if let Some(t) = stands {
                chosen.types.insert(name.to_string(), t);
            } else if bounds.iter().any(|b| b.call.is_some()) {
                // An iterator can have the function that it calls in its type.
                chosen.types.insert(name.to_string(), Ty::Bounds(bounds.clone(), name.to_string()));
            } else if returned.mentions(name) && !bounds.iter().any(empty) && self.can_open(&bounds) {
                self.kept.push(name.to_string());
            }
            any.types.insert(name.to_string(), Ty::Bounds(bounds, name.to_string()));
        }
        let sig = f.get("sig").ok_or("no signature")?;
        let (mut params, mut values, mut lent) = (Vec::new(), Vec::new(), Vec::new());
        // What is made for the call only, and the lifetime of the reference to it.
        let mut brief = Vec::new();
        let mut direct = true;
        let mut same = false;
        let output = raw(&chosen);
        // The parameters that say what a type parameter is.
        let mut told = Vec::new();
        for (i, input) in list(sig, "inputs").iter().enumerate() {
            let Json::Arr(pair) = input else { continue };
            let [n, j] = pair.as_slice() else { continue };
            let t = docs.ty(j, &any);
            let given = n.as_str().unwrap_or_default();
            if let (0, "self", Some((of, _))) = (i, given, owner) {
                let (shown, life) = match &t {
                    Ty::Ref(life, m, t) if **t == *of => (if *m { "&mut self" } else { "&self" }, Some(life.clone())),
                    t if t == of => ("self", None),
                    t => return Err(format!("`self` is a `{}`", docs.shown(t))),
                };
                same = life.is_some() && matches!(&output, Ty::Ref(_, _, t) if **t == *of) && !matches!(of, Ty::Own(..) if owner.is_some_and(|(_, k)| k.plain));
                params.push(shown.to_string());
                values.push("self".to_string());
                lent.extend(life.map(|l| ("self".to_string(), l)));
                continue;
            }
            let plain = !given.is_empty() && given != "_" && given.chars().all(|c| c.is_alphanumeric() || c == '_');
            let own = if plain { named(given) } else { format!("a{i}") };
            told.push(docs.ty(j, env));
            // What a function writes somewhere is what it gives.
            let (into, whole) = if let Ty::Ref(_, true, x) = &t { (&**x, false) } else { (&t, true) };
            let buffer = matches!(into, Ty::Std(n, ts) if !whole && n == "vec::Vec" && ts.first() == Some(&Ty::Prim("u8".to_string())));
            let writer = matches!(into, Ty::Bounds(bounds, of) if bounds.iter().any(|b| b.name == "io::Write") && !(whole && !of.is_empty() && returned.mentions(of)));
            if (buffer || writer) && !writes && !self.refers(&output) {
                writes = true;
                direct = false;
                values.push(if buffer { "saanru_out.get_mut()" } else { "&mut saanru_out" }.to_string());
                continue;
            }
            let way = self.taken(&t).map_err(|t| format!("`{t}` as `{own}`"))?;
            if way.saanru == "str" || way.saanru.starts_with('&') {
                let life = if let Ty::Ref(life, ..) = &t { life.clone() } else { String::new() };
                lent.push((own.clone(), life));
            }
            match &t {
                Ty::Ref(life, ..) if way.code.starts_with('&') => brief.push((own.clone(), life.clone())),
                Ty::Ref(..) => {}
                t if way.code != "$" => brief.extend(references(t).into_iter().map(|l| (own.clone(), l))),
                _ => {}
            }
            direct &= way.code == "$";
            params.push(format!("{own}: {}", self.short(&way.saanru)));
            values.push(way.on(&own));
        }
        let back = match owner {
            Some((_, known)) if same => way(known.saanru.clone(), "$", true)?,
            _ => self.result(&output, name).map_err(|t| format!("it returns `{t}`"))?,
        };
        // What the result refers to, unless that is everything it can.
        let mut clause = String::new();
        let mut lives = lives_in(&output);
        if !same && !lives.is_empty() && self.refers(&output) {
            if lives.iter().any(|l| l == "'_") {
                // The one that is left out is that of `self`, or of the only one that is lent.
                let of_self = lent.first().filter(|(n, _)| n == "self").map(|(_, l)| l.clone());
                lives.extend(of_self.or_else(|| lent.iter().map(|(_, l)| l.clone()).find(|l| !l.is_empty())));
            }
            if let Some((name, _)) = brief.iter().find(|(_, l)| lives.contains(l)) {
                return Err(format!("its result looks at `{name}`, which has to be converted first"));
            }
            let named: Vec<&str> = lent.iter().filter(|(_, l)| lives.contains(l)).map(|(n, _)| n.as_str()).collect();
            if named.len() < lent.len() {
                clause = format!(" borrows {{ {} }}", named.join(", ")).replace("{  }", "{}");
            }
        }
        for (name, t) in docs.generics(item).iter().filter_map(|p| Some((text(p, "name"), any.types.get(text(p, "name"))?))) {
            let Ty::Bounds(bounds, own) = t else { continue };
            if own == name && !returned.mentions(name) && !told.iter().any(|t| t.mentions(name)) && !name.starts_with("impl ") {
                if !self.can_open(bounds) {
                    return Err(format!("nothing says what `{name}` is"));
                }
                self.opened(name);
            }
        }
        let (saanru, code) = if writes { written(&back) } else { (back.saanru.clone(), back.code.clone()) };
        let ret = if saanru == "()" { String::new() } else { format!(" -> {}", self.short(&saanru)) };
        // Those of the function in Saanru, in the order that Rust has them.
        let all: Vec<&Json> = docs.generics(item).iter().filter(|p| p.get("kind").is_some_and(|k| kind(k).0 == "type" && !is(kind(k).1, "is_synthetic"))).collect();
        let is_open = |p: &&&Json| self.open.iter().any(|n| n == text(p, "name"));
        let own: Vec<&str> = all.iter().filter(is_open).map(|p| text(p, "name")).chain(self.open.iter().filter(|n| n.starts_with("Any")).map(String::as_str)).collect();
        let generics = if own.is_empty() { String::new() } else { format!("<{}>", own.join(", ")) };
        let more: Vec<String> = own.iter().filter_map(|n| {
            let Some(Ty::Bounds(bounds, _)) = any.types.get(*n) else { return None };
            let shown = docs.shown(&Ty::Bounds(bounds.clone(), String::new()));
            (!bounds.is_empty()).then(|| format!("`{n}`: {}", shown.trim_start_matches("impl ")))
        }).collect();
        let head = format!("extern rust fn {}{generics}({}){ret}{clause}", named(name), params.join(", "));
        // rustc has to hear what no parameter tells.
        let silent = all.iter().filter(is_open).any(|p| !told.iter().any(|t| t.mentions(text(p, "name"))));
        let path = if silent {
            let types: Vec<&str> = all.iter().map(|p| if is_open(&p) { text(p, "name") } else { "_" }).collect();
            format!("{path}::<{}>", types.join(", "))
        } else {
            path.to_string()
        };
        if direct && back.native && !waits {
            return Ok((format!("{head} = {path};"), more.join(", ")));
        }
        let code = code.replace('$', &format!("{path}({}){}", values.join(", "), if waits { ".await" } else { "" }));
        let text = if code.starts_with('{') { format!("{head} {code}") } else { format!("{head} {{ {code} }}") };
        Ok((text, more.join(", ")))
    }

    /// The type parameter `name` of the function that is being written, or a new one.
    fn opened(&mut self, name: &str) -> Way {
        let name = if name.is_empty() { format!("Any{}", self.open.len()) } else { name.to_string() };
        if !self.open.contains(&name) {
            self.open.push(name.clone());
        }
        Way { saanru: name, code: "$".to_string(), native: true }
    }

    /// Whether a value of type `t` still refers to something once it is in Saanru.
    fn refers(&self, t: &Ty) -> bool {
        match t {
            Ty::Own(_, ts, lives) => !lives.is_empty() || ts.iter().any(|t| self.refers(t)),
            Ty::Std(_, ts) | Ty::Tuple(ts) => ts.iter().any(|t| self.refers(t)),
            Ty::Bounds(bounds, _) => bounds.iter().flat_map(|b| &b.items).any(|(_, t)| self.refers(t)),
            Ty::Slice(t) | Ty::Array(t, _) | Ty::Ref(_, _, t) => self.refers(t),
            _ => false,
        }
    }

    /// How a parameter of type `t` gets there. `$` is what `glue.rs` has for the type in Saanru.
    fn taken(&mut self, t: &Ty) -> Fits<Way> {
        let none = || Err(self.docs.shown(t));
        match t {
            Ty::Ref(life, ..) if life == crate::lexer::STATIC => Err(format!("{}, which it keeps for good", self.docs.shown(t))),
            Ty::Ref(_, mutable, of) => match (&**of, mutable) {
                (Ty::Prim(n), false) if n == "str" => way("str", "$", true),
                (Ty::Prim(n), false) if is_number(n) => way(n.clone(), "&$", false),
                (Ty::Prim(n), false) if is_wide(n) => way("i64", format!("&saanru::fit::<{n}>($)"), false),
                (Ty::Slice(t), mutable) => match (&**t, mutable) {
                    (Ty::Prim(n), _) if is_number(n) => way(format!("&{}{VEC}<{n}>", if *mutable { "mut " } else { "" }), "$", true),
                    (Ty::Std(n, _), _) if n == "string::String" => way(format!("&{}{VEC}<String>", if *mutable { "mut " } else { "" }), "$", !*mutable),
                    (Ty::Ref(_, false, s), false) if matches!(&**s, Ty::Prim(n) if n == "str") => way(format!("&{VEC}<String>"), "&$.iter().map(|x| x.as_str()).collect::<Vec<_>>()", false),
                    (Ty::Prim(n), false) if is_wide(n) => way(format!("&{VEC}<i64>"), format!("&$.iter().map(|x| saanru::fit::<{n}>(*x)).collect::<Vec<_>>()[..]"), false),
                    (t, false) => {
                        let x = self.part(t)?;
                        let list = format!("{VEC}<{}>", x.saanru);
                        match self.shared(t) {
                            // `&[&T]` is what `glue.rs` has for those.
                            Some(true) if matches!(t, Ty::Own(..)) => way(format!("&{list}"), "&$.iter().map(|x| (*x).clone()).collect::<Vec<_>>()[..]", false),
                            None if x.code == "$" => way(format!("&{list}"), "$", true),
                            _ => way(list, format!("&$.into_iter().map(|x| {}).collect::<Vec<_>>()[..]", x.on("x")), false),
                        }
                    }
                    _ => none(),
                },
                (Ty::Array(t, n), mutable) => match &**t {
                    Ty::Prim(p) if is_number(p) && *mutable => way(format!("&mut {VEC}<{p}>"), "saanru::exact($)", false),
                    Ty::Prim(p) if is_number(p) => way(format!("&{VEC}<{p}>"), if is_length(n) { format!("&{}", sized(n)) } else { "saanru::exactly($)".to_string() }, false),
                    _ => none(),
                },
                (Ty::Std(n, _), true) if n == "string::String" => way("&mut String", "$", true),
                (Ty::Std(n, ts), true) if n == "vec::Vec" && matches!(ts.first(), Some(Ty::Std(n, _)) if n == "string::String") => way(format!("&mut {VEC}<String>"), "$", true),
                (Ty::Std(n, _), false) if matches!(n.as_str(), "path::Path" | "ffi::OsStr") => way("str", "$.as_ref()", false),
                (Ty::Own(..), mutable) => {
                    let known = self.own(of)?;
                    let m = if *mutable { "mut " } else { "" };
                    way(format!("&{m}{}", known.saanru), "$", true)
                }
                (Ty::Std(..), false) => {
                    let x = self.taken(of)?;
                    way(x.saanru, format!("&{}", x.code), false)
                }
                (Ty::Bounds(bounds, name), mutable) => {
                    let kept = self.kept.contains(name);
                    match if kept { none() } else { self.any(of, bounds) } {
                        // The type parameter is what the reference leads to.
                        Ok(x) if *mutable && x.saanru == "str" && bounds.iter().any(|b| b.name.starts_with("io::")) => way("str", format!("&mut {}", x.code), false),
                        Ok(x) if !*mutable => way(x.saanru.clone(), if x.saanru == "str" && x.code == "$" { "$".to_string() } else { format!("&{}", x.code) }, false),
                        _ if kept || self.can_open(bounds) => {
                            let x = self.opened(name);
                            way(format!("&{}{}", if *mutable { "mut " } else { "" }, x.saanru), "$", true)
                        }
                        Ok(_) | Err(_) => none(),
                    }
                }
                (Ty::Param(name), mutable) if self.kept.contains(name) => {
                    let x = self.opened(name);
                    way(format!("&{}{}", if *mutable { "mut " } else { "" }, x.saanru), "$", true)
                }
                _ => none(),
            },
            Ty::Std(n, ts) if n == "option::Option" => match ts.first() {
                Some(Ty::Ref(_, false, t)) if matches!(&**t, Ty::Prim(n) if n == "str") => way(format!("{MAYBE}<String>"), "$.as_deref()", false),
                Some(Ty::Ref(_, false, t)) if matches!(&**t, Ty::Slice(t) if matches!(&**t, Ty::Prim(n) if is_number(n))) => {
                    let Ty::Slice(t) = &**t else { return none() };
                    way(format!("{MAYBE}<{VEC}<{}>>", self.docs.shown(t)), "$.as_deref()", false)
                }
                _ => self.part(t),
            },
            Ty::Std(n, _) if matches!(n.as_str(), "string::String") => way("str", "$.to_string()", false),
            Ty::Std(n, _) if n == BYTES => way(format!("&{VEC}<u8>"), "$.to_vec().into()", false),
            Ty::Std(n, ts) if matches!((n.as_str(), ts.first()), ("borrow::Cow" | "boxed::Box" | "rc::Rc" | "sync::Arc", Some(Ty::Prim(n))) if n == "str") => way("str", format!("std::{n}::<str>::from($.to_string())"), false),
            Ty::Std(n, _) if matches!(n.as_str(), "path::PathBuf" | "ffi::OsString") => way("str", format!("std::{n}::from($)"), false),
            Ty::Std(n, _) if is_address(n) => way("str", format!("saanru::parsed::<std::{n}>($)"), false),
            Ty::Prim(n) if n == "char" => way("str", "saanru::letter($)", false),
            Ty::Array(of, n) => match &**of {
                Ty::Prim(p) if is_number(p) => way(format!("&{VEC}<{p}>"), sized(n), false),
                _ => none(),
            },
            Ty::Bounds(_, name) if self.kept.contains(name) => Ok(self.opened(name)),
            Ty::Bounds(bounds, name) => match self.any(t, bounds) {
                Err(_) if self.can_open(bounds) => Ok(self.opened(name)),
                known => known,
            },
            t => self.part(t),
        }
    }

    /// The same for a value in a container, where nothing is lent.
    fn part(&mut self, t: &Ty) -> Fits<Way> {
        let none = || Err(self.docs.shown(t));
        match t {
            Ty::Prim(n) if is_number(n) => way(n.clone(), "$", true),
            Ty::Prim(n) if is_wide(n) => way("i64", format!("saanru::fit::<{n}>($)"), false),
            Ty::Prim(n) if n == "char" => way(TEXT, "saanru::letter(&$)", false),
            Ty::Tuple(ts) if (1..=6).contains(&ts.len()) => {
                let ways = ts.iter().map(|t| self.part(t)).collect::<Fits<Vec<_>>>()?;
                let saanru = format!("({})", ways.iter().map(|w| w.saanru.as_str()).collect::<Vec<_>>().join(", "));
                let names: Vec<String> = (0..ways.len()).map(|i| format!("t{i}")).collect();
                let values: Vec<String> = ways.iter().zip(&names).map(|(w, n)| w.on(n)).collect();
                if ways.iter().all(|w| w.code == "$") { way(saanru, "$", true) } else { way(saanru, format!("{{ let ({},) = $; ({},) }}", names.join(", "), values.join(", ")), false) }
            }
            Ty::Std(n, ts) => match (n.as_str(), ts.as_slice()) {
                ("string::String", _) => way(TEXT, "$", true),
                ("path::PathBuf" | "ffi::OsString", _) => way(TEXT, format!("std::{n}::from($)"), false),
                (BYTES, _) => way(format!("{VEC}<u8>"), "$.into()", false),
                ("borrow::Cow" | "boxed::Box" | "rc::Rc" | "sync::Arc", [Ty::Prim(s)]) if s == "str" => way(TEXT, format!("std::{n}::<str>::from($)"), false),
                ("boxed::Box", [t]) => {
                    let x = self.part(t)?;
                    way(x.saanru, format!("Box::new({})", x.code), false)
                }
                ("time::Duration", _) => way("f64", "saanru::seconds($)", false),
                ("option::Option", [t]) => {
                    let x = self.part(t)?;
                    let code = if x.code == "$" { "$".to_string() } else { format!("$.map(|x| {})", x.on("x")) };
                    way(format!("{MAYBE}<{}>", x.saanru), code, x.native)
                }
                ("vec::Vec", [t, ..]) => {
                    let x = self.part(t)?;
                    let code = if x.code == "$" { "$".to_string() } else { format!("$.into_iter().map(|x| {}).collect::<Vec<_>>()", x.on("x")) };
                    way(format!("{VEC}<{}>", x.saanru), code, x.native)
                }
                ("collections::VecDeque" | "collections::BinaryHeap" | "collections::LinkedList", [t, ..]) => {
                    let x = self.part(t)?;
                    way(format!("{VEC}<{}>", x.saanru), format!("$.into_iter().map(|x| {}).collect()", x.on("x")), false)
                }
                ("collections::HashMap" | "collections::BTreeMap", [k, v, ..]) => {
                    let (a, b) = (self.part(k)?, self.part(v)?);
                    way(format!("std::map::Map<{}, {}>", a.saanru, b.saanru), format!("$.into_iter().map(|(k, v)| ({}, {})).collect()", a.on("k"), b.on("v")), false)
                }
                ("collections::HashSet" | "collections::BTreeSet", [t, ..]) => {
                    let x = self.part(t)?;
                    way(format!("std::set::Set<{}>", x.saanru), format!("$.into_iter().map(|x| {}).collect()", x.on("x")), false)
                }
                ("ops::Range", [t]) => {
                    let x = self.part(t)?;
                    way(format!("({0}, {0})", x.saanru), format!("{{ let (a, b) = $; {}..{} }}", x.on("a"), x.on("b")), false)
                }
                ("io::Cursor", _) => way("str", "std::io::Cursor::new($.as_bytes().to_vec())", false),
                (n, _) if is_address(n) => way(TEXT, format!("saanru::parsed::<std::{n}>(&$)"), false),
                _ => none(),
            },
            Ty::Own(..) => way(self.own(t)?.saanru, "$", true),
            Ty::Bounds(_, name) | Ty::Param(name) if self.kept.contains(name) => Ok(self.opened(name)),
            Ty::Bounds(bounds, _) if bounds.iter().any(is_textual) => way(TEXT, "$", true),
            Ty::Bounds(bounds, name) => match bounds.iter().find(|b| b.name == "convert::Into").and_then(|b| b.args.first()) {
                Some(t) => self.part(t),
                None if self.can_open(bounds) && !name.is_empty() => Ok(self.opened(name)),
                None => none(),
            },
            _ => none(),
        }
    }

    /// What goes where any type with some traits does.
    fn any(&mut self, t: &Ty, bounds: &[Bound]) -> Fits<Way> {
        let docs = self.docs;
        let none = || Err(docs.shown(t));
        let find = |names: &[&str]| bounds.iter().find(|b| names.contains(&b.name.as_str()));
        if let Some(b) = find(&["ops::Fn", "ops::FnMut", "ops::FnOnce"]) {
            if find(&["marker::Send"]).is_some() {
                return Err(format!("{}, which another thread may call", docs.shown(t)));
            }
            let Some((inputs, output)) = &b.call else { return none() };
            let args = inputs.iter().map(|t| self.shown_to(t)).collect::<Fits<Vec<_>>>()?;
            let ret = match &**output {
                Ty::Tuple(ts) if ts.is_empty() => way("()", "$", true)?,
                Ty::Std(n, ts) if n == "result::Result" && ts.len() == 2 => {
                    let x = if ts[0] == Ty::Tuple(Vec::new()) { way("()", "$", true)? } else { self.part(&ts[0])? };
                    let ours = (ts[1] == Ty::Other(ERROR.to_string())).then(|| ERROR.to_string());
                    if ours.is_some() {
                        return self.closure(args, way(format!("{RESULT}<{}, String>", x.saanru), format!("match $ {{ Ok(x) => Ok({}), Err(e) => Err({ERROR}(e)) }}", x.on("x")), false)?);
                    }
                    let made = docs.has(&ts[1], "convert::From", Some(&std_type("string::String"))).and_then(|_| docs.written(&ts[1]));
                    // An error that cannot be made of a text goes past the crate, as a panic does.
                    let bad = made.map_or("saanru::escape(e)".to_string(), |t| format!("Err(<{t}>::from(e))"));
                    way(format!("{RESULT}<{}, String>", x.saanru), format!("match $ {{ Ok(x) => Ok({}), Err(e) => {bad} }}", x.on("x")), false)?
                }
                t => self.part(t)?,
            };
            return self.closure(args, ret);
        }
        if let Some(b) = find(&["iter::IntoIterator", "iter::Iterator"]) {
            let end = if b.name == "iter::Iterator" { ".into_iter()" } else { "" };
            let Some((_, item)) = b.items.iter().find(|(n, _)| n == "Item") else { return none() };
            return match item {
                Ty::Ref(_, false, t) if matches!(&**t, Ty::Prim(n) if is_number(n)) => way(format!("&{VEC}<{}>", docs.shown(t)), "$.iter()", false),
                Ty::Ref(_, false, t) if matches!(&**t, Ty::Prim(n) if n == "str") => way(format!("&{VEC}<String>"), "$.iter().map(|x| x.as_str())", false),
                t => {
                    let x = self.part(t)?;
                    let code = if x.code == "$" { format!("${end}") } else { format!("$.into_iter().map(|x| {})", x.on("x")) };
                    way(format!("{VEC}<{}>", x.saanru), code, false)
                }
            };
        }
        if find(&["io::Read", "io::BufRead"]).is_some() {
            return way("str", "std::io::Cursor::new($.as_bytes().to_vec())", false);
        }
        if find(&["io::Write"]).is_some() {
            return way(format!("{VEC}<u8>"), if find(&["io::Seek"]).is_some() { "std::io::Cursor::new($)" } else { "$" }, false);
        }
        // What stays there is no loan.
        let (text, bytes) = if find(&[crate::lexer::STATIC]).is_some() { ("$.to_string()", "$.to_vec()") } else { ("$", "$") };
        for b in bounds {
            let first = b.args.first();
            match (b.name.as_str(), first) {
                // Text has bytes too.
                ("convert::AsRef", Some(Ty::Slice(t))) if bytes == "$" && **t == Ty::Prim("u8".to_string()) => {
                    let x = self.opened("");
                    return way(format!("&{}", x.saanru), "$", true);
                }
                ("convert::AsRef" | "borrow::Borrow", Some(Ty::Slice(t))) if matches!(&**t, Ty::Prim(n) if is_number(n)) => return way(format!("&{VEC}<{}>", docs.shown(t)), bytes, bytes == "$"),
                ("convert::Into", Some(t @ Ty::Own(..))) => {
                    // A value that is made from text is mostly given as text.
                    let made = docs.has(t, "convert::From", Some(&str_ref())).map(|_| "$").or_else(|| docs.has(t, "convert::From", Some(&std_type("string::String"))).map(|_| "$.to_string()"));
                    return match made {
                        Some(code) => way("str", code, false),
                        None => self.taken(t),
                    };
                }
                ("convert::Into", Some(Ty::Std(n, ts))) if n == "vec::Vec" && matches!(ts.first(), Some(Ty::Prim(n)) if is_number(n)) => return self.part(&Ty::Std(n.clone(), ts.clone())),
                _ if is_textual(b) => return way("str", if matches!(b.name.as_str(), "convert::Into" | "convert::TryInto") { "$.to_string()" } else { text }, false),
                ("convert::Into" | "convert::TryInto", Some(t)) => return self.taken(t),
                _ => {}
            }
        }
        // A trait of the crate itself that text or a number has.
        for b in bounds.iter().filter(|b| b.name.is_empty()) {
            let Some(tr) = docs.items.get(&b.id) else { continue };
            let all = list(inner(tr).1, "implementations").iter().filter_map(|i| Some(docs.ty(inner(docs.items.get(&i.as_usize()?)?).1.get("for")?, &Env::default())));
            // Text that is there for good is not what a program of Saanru has.
            let of: Vec<Ty> = all.filter(|t| !is_static(t)).map(|t| without_lives(&t)).collect();
            let borrowed = |t: &Ty| of.contains(t) || of.iter().any(|x| matches!(x, Ty::Ref(_, false, p) if matches!(&**p, Ty::Param(_))));
            // What numbers, `bool` and lists have as well is for any type.
            let wide = of.iter().any(|t| matches!(t, Ty::Prim(n) if matches!(n.as_str(), "bool" | "f64")) || matches!(t, Ty::Std(n, _) if matches!(n.as_str(), "option::Option" | "vec::Vec")));
            let textual = of.contains(&str_ref()) || of.contains(&std_type("string::String"));
            if wide && textual && self.can_open(bounds) {
                return none();
            }
            let words = if of.contains(&str_ref()) || of.contains(&Ty::Prim("str".to_string())) && borrowed(&str_ref()) {
                Some((text, text == "$"))
            } else if of.contains(&std_type("string::String")) {
                Some(("$.to_string()", false))
            } else {
                None
            };
            let mut numbers = ["f64", "i64", "usize", "u64", "i32", "u32", "f32"].into_iter().map(|n| Ty::Prim(n.to_string())).filter(|t| of.contains(t));
            let number = numbers.next();
            if !textual && numbers.next().is_some() && self.can_open(bounds) {
                return none();
            }
            // `random_range(1..7)`
            if let (true, Some(t)) = (of.iter().any(|t| matches!(t, Ty::Std(n, _) if n == "ops::Range")), b.args.first()) {
                let x = match t {
                    Ty::Bounds(_, name) | Ty::Param(name) if !name.is_empty() => self.opened(name),
                    t => self.part(t)?,
                };
                return way(format!("({0}, {0})", x.saanru), format!("{{ let (a, b) = $; {}..{} }}", x.on("a"), x.on("b")), false);
            }
            self.either |= words.is_some() && number.as_ref() == Some(&Ty::Prim("usize".to_string()));
            match (words, number) {
                (Some((code, native)), _) if !self.number => return way("str", code, native),
                (_, Some(n)) => return self.part(&n),
                (Some((code, native)), None) => return way("str", code, native),
                (None, None) => {}
            }
        }
        none()
    }

    /// How the result of the function `name` gets back.
    fn result(&mut self, t: &Ty, name: &str) -> Fits<Way> {
        match t {
            Ty::Std(n, ts) if n == "result::Result" => {
                let [good, bad] = ts.as_slice() else { return Err(self.docs.shown(t)) };
                // An iterator whose items can fail as well.
                if self.items(good).is_some_and(|t| matches!(&t, Ty::Std(n, _) if n == "result::Result")) {
                    let x = self.result(good, name)?;
                    return way(x.saanru.clone(), format!("match $ {{ Ok(x) => {}, Err(e) => Err(saanru_said!(e)) }}", x.on("x")), false);
                }
                let x = if *good == Ty::Tuple(Vec::new()) { way("()", "$", true)? } else { self.given(good)? };
                let saanru = format!("{RESULT}<{}, String>", x.saanru);
                if *bad == Ty::Other(ERROR.to_string()) {
                    return way(saanru, format!("match $ {{ Ok(x) => Ok({}), Err(e) => Err(e) }}", x.on("x")), x.native);
                }
                if *bad == Ty::Tuple(Vec::new()) {
                    return way(saanru, format!("match $ {{ Ok(x) => Ok({}), Err(_) => Err(saanru::Error(\"`{name}` failed\".to_string())) }}", x.on("x")), false);
                }
                let shows = matches!(bad, Ty::Std(..)) || self.docs.has(bad, "fmt::Display", None).is_some();
                way(saanru, format!("match $ {{ Ok(x) => Ok({}), Err(e) => Err(saanru_said!(e)) }}", x.on("x")), x.native && shows)
            }
            // `Option<Result<T, E>>` fails as a whole.
            Ty::Std(n, ts) if n == "option::Option" && matches!(ts.first(), Some(Ty::Std(n, _)) if n == "result::Result") => {
                let Some(Ty::Std(result, parts)) = ts.first() else { return Err(self.docs.shown(t)) };
                let [good, bad] = parts.as_slice() else { return Err(self.docs.shown(t)) };
                let turned = Ty::Std(result.clone(), vec![Ty::Std(n.clone(), vec![good.clone()]), bad.clone()]);
                let x = self.result(&turned, name)?;
                way(x.saanru, x.code.replace('$', "$.transpose()"), false)
            }
            Ty::Tuple(ts) if ts.is_empty() => way("()", "$", true),
            t => match self.items(t) {
                // Each item can fail.
                Some(Ty::Std(n, ts)) if n == "result::Result" && ts.len() == 2 => {
                    let all = Ty::Std("vec::Vec".to_string(), vec![ts[0].clone()]);
                    let x = self.result(&Ty::Std(n, vec![all, ts[1].clone()]), name)?;
                    way(x.saanru, x.code.replace('$', "$.collect::<Result<Vec<_>, _>>()"), false)
                }
                _ => self.given(t),
            },
        }
    }

    /// What `t` goes through, if it is an iterator.
    fn items(&self, t: &Ty) -> Option<Ty> {
        match t {
            Ty::Bounds(bounds, _) => bounds.iter().find(|b| matches!(b.name.as_str(), "iter::Iterator" | "iter::ExactSizeIterator" | "iter::DoubleEndedIterator")).and_then(|b| b.items.iter().find(|(n, _)| n == "Item")).map(|(_, t)| t.clone()),
            Ty::Own(..) if self.of.as_ref().is_some_and(|of| *of == t.bare()) => None,
            Ty::Own(..) => {
                let (body, env) = self.docs.has(t, "iter::Iterator", None)?;
                self.docs.item_of(body, "Item", &env)
            }
            Ty::Std(n, ts) => match (n.as_str(), ts.first()) {
                ("str::Chars", _) => Some(Ty::Prim("char".to_string())),
                ("str::Bytes", _) => Some(Ty::Prim("u8".to_string())),
                (n, _) if n.starts_with("str::") && !n.ends_with("Error") => Some(str_ref()),
                ("slice::Iter", Some(t)) => Some(Ty::Ref("'_".to_string(), false, Box::new(t.clone()))),
                ("vec::IntoIter" | "vec::Drain", Some(t)) => Some(t.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    /// How a value of type `t` gets to Saanru, where `$` is the value.
    fn given(&mut self, t: &Ty) -> Fits<Way> {
        let none = || Err(self.docs.shown(t));
        if let Some(item) = self.items(t) {
            let x = self.given(&item)?;
            let code = if x.code == "$" { "$.collect()".to_string() } else { format!("$.map(|x| {}).collect()", x.on("x")) };
            return way(format!("{VEC}<{}>", x.saanru), code, false);
        }
        match t {
            Ty::Prim(n) if is_number(n) => way(n.clone(), "$", true),
            Ty::Prim(n) if is_wide(n) => way("i64", "saanru::count($)", true),
            Ty::Prim(n) if n == "char" => way(TEXT, "$.to_string()", true),
            Ty::Tuple(ts) if (1..=6).contains(&ts.len()) => {
                let ways = ts.iter().map(|t| self.given(t)).collect::<Fits<Vec<_>>>()?;
                let saanru = format!("({})", ways.iter().map(|w| w.saanru.as_str()).collect::<Vec<_>>().join(", "));
                let names: Vec<String> = (0..ways.len()).map(|i| format!("t{i}")).collect();
                let values: Vec<String> = ways.iter().zip(&names).map(|(w, n)| w.on(n)).collect();
                let code = if ways.iter().all(|w| w.code == "$") { "$".to_string() } else { format!("{{ let ({},) = $; ({},) }}", names.join(", "), values.join(", ")) };
                way(saanru, code, ways.iter().all(|w| w.native))
            }
            Ty::Slice(t) | Ty::Array(t, _) => self.given_list(t, "$", false),
            // A copy would not change what the original does.
            Ty::Ref(_, true, _) => none(),
            Ty::Ref(_, _, of) => match &**of {
                Ty::Prim(n) if n == "str" => way(TEXT, "$.to_string()", true),
                Ty::Prim(n) if is_number(n) => way(n.clone(), "*$", false),
                Ty::Prim(_) => {
                    let x = self.given(of)?;
                    way(x.saanru, x.code.replace('$', "(*$)"), false)
                }
                Ty::Slice(t) => self.given_list(t, "$", true),
                Ty::Array(t, _) => self.given_list(t, "$", false),
                Ty::Param(name) | Ty::Bounds(_, name) if self.kept.contains(name) => {
                    let x = self.opened(name);
                    way(x.saanru, "$.clone()", false)
                }
                Ty::Ref(..) => {
                    let x = self.given(of)?;
                    way(x.saanru, x.code.replace('$', "(*$)"), false)
                }
                Ty::Std(n, ts) => match (n.as_str(), ts.as_slice()) {
                    ("string::String", _) => way(TEXT, "$.to_string()", true),
                    ("vec::Vec" | "collections::VecDeque", [t, ..]) => self.given_list(t, "$", false),
                    ("option::Option", [t]) => {
                        let x = self.given(&Ty::Ref("'_".to_string(), false, Box::new(t.clone())))?;
                        way(format!("{MAYBE}<{}>", x.saanru), format!("$.as_ref().map(|x| {})", x.on("x")), false)
                    }
                    ("boxed::Box", [t]) => {
                        let x = self.given(&Ty::Ref("'_".to_string(), false, Box::new(t.clone())))?;
                        way(x.saanru, x.code.replace('$', "(&**$)"), false)
                    }
                    ("collections::HashMap" | "collections::BTreeMap", [k, v, ..]) => {
                        let (a, b) = (self.given(&Ty::Ref("'_".to_string(), false, Box::new(k.clone())))?, self.given(&Ty::Ref("'_".to_string(), false, Box::new(v.clone())))?);
                        way(format!("std::map::Map<{}, {}>", a.saanru, b.saanru), format!("$.iter().map(|(k, v)| ({}, {})).collect()", a.on("k"), b.on("v")), false)
                    }
                    ("time::Duration", _) => way("f64", "$.as_secs_f64()", false),
                    _ => {
                        let x = self.given(of)?;
                        way(x.saanru, x.code.replace('$', "$.clone()"), false)
                    }
                },
                Ty::Own(..) => {
                    let known = self.own(of)?;
                    if known.clones { way(known.saanru, "$.clone()", false) } else { none() }
                }
                _ => none(),
            },
            Ty::Std(n, ts) => match (n.as_str(), ts.as_slice()) {
                ("string::String", _) => way(TEXT, "$", true),
                ("borrow::Cow" | "boxed::Box" | "rc::Rc" | "sync::Arc", [Ty::Prim(n)]) if n == "str" => way(TEXT, "$.to_string()", true),
                ("path::PathBuf" | "path::Path" | "ffi::OsString" | "ffi::OsStr", _) => way(TEXT, "$.to_string_lossy().into_owned()", true),
                ("borrow::Cow", [Ty::Slice(t)]) => self.given_list(t, "$", false),
                ("boxed::Box", [Ty::Slice(t)]) => self.given_list(t, "$", false),
                ("boxed::Box", [t]) => {
                    let x = self.given(t)?;
                    way(x.saanru, x.code.replace('$', "(*$)"), false)
                }
                ("vec::Vec", [t, ..]) => {
                    let x = self.given(t)?;
                    let code = if x.code == "$" { "$".to_string() } else { format!("$.into_iter().map(|x| {}).collect()", x.on("x")) };
                    way(format!("{VEC}<{}>", x.saanru), code, x.native)
                }
                ("collections::VecDeque" | "collections::BinaryHeap" | "collections::LinkedList", [t, ..]) => {
                    let x = self.given(t)?;
                    way(format!("{VEC}<{}>", x.saanru), format!("$.into_iter().map(|x| {}).collect()", x.on("x")), false)
                }
                ("collections::HashMap" | "collections::BTreeMap", [k, v, ..]) => {
                    let (a, b) = (self.given(k)?, self.given(v)?);
                    way(format!("std::map::Map<{}, {}>", a.saanru, b.saanru), format!("$.into_iter().map(|(k, v)| ({}, {})).collect()", a.on("k"), b.on("v")), a.native && b.native)
                }
                ("collections::HashSet" | "collections::BTreeSet", [t, ..]) => {
                    let x = self.given(t)?;
                    way(format!("std::set::Set<{}>", x.saanru), format!("$.into_iter().map(|x| {}).collect()", x.on("x")), x.native)
                }
                ("option::Option", [t]) => {
                    let x = self.given(t)?;
                    let code = if x.code == "$" { "$".to_string() } else { format!("$.map(|x| {})", x.on("x")) };
                    way(format!("{MAYBE}<{}>", x.saanru), code, x.native)
                }
                ("time::Duration", _) => way("f64", "$.as_secs_f64()", true),
                (BYTES, _) => way(format!("{VEC}<u8>"), "$.to_vec()", false),
                ("io::Cursor", [x]) => {
                    let x = self.given(x)?;
                    way(x.saanru, x.code.replace('$', "$.into_inner()"), false)
                }
                ("cmp::Ordering", _) => way("i64", "$ as i64", true),
                ("ops::Range", [t]) => {
                    let x = self.given(t)?;
                    way(format!("({0}, {0})", x.saanru), format!("{{ let r = $; ({}, {}) }}", x.on("r.start"), x.on("r.end")), false)
                }
                (n, _) if is_address(n) => way(TEXT, "$.to_string()", false),
                _ => none(),
            },
            Ty::Own(..) => match self.own(t) {
                Ok(known) => way(known.saanru, "$", true),
                // What it shows is mostly all that it is for.
                Err(_) if self.docs.has(t, "fmt::Display", None).is_some() => way(TEXT, "$.to_string()", false),
                Err(why) => Err(why),
            },
            Ty::Param(name) | Ty::Bounds(_, name) if self.kept.contains(name) || self.open.contains(name) => Ok(self.opened(name)),
            Ty::Bounds(bounds, _) if bounds.iter().any(|b| is_textual(b) && b.name != "convert::AsRef") => way(TEXT, "$.to_string()", false),
            _ => none(),
        }
    }

    /// A function of Saanru with these parameters and this result.
    fn closure(&self, args: Vec<Way>, ret: Way) -> Fits<Way> {
        let saanru = format!("fn({}) -> {}", args.iter().map(|w| w.saanru.as_str()).collect::<Vec<_>>().join(", "), ret.saanru);
        if args.iter().all(|w| w.code == "$") && ret.code == "$" {
            return way(saanru, "$", true);
        }
        let names: Vec<String> = (0..args.len()).map(|i| format!("p{i}")).collect();
        let values: Vec<String> = args.iter().zip(&names).map(|(w, n)| w.on(n)).collect();
        way(saanru, format!("{{ let f = $; move |{}| {} }}", names.join(", "), ret.on(&format!("f({})", values.join(", ")))), false)
    }

    /// How a parameter of a function of Saanru gets there. What is lent stays where it is.
    fn shown_to(&mut self, t: &Ty) -> Fits<Way> {
        match t {
            Ty::Ref(_, false, of) if matches!(&**of, Ty::Prim(n) if n == "str") => way("str", "$", true),
            Ty::Ref(_, mutable, of) if matches!(&**of, Ty::Own(..)) => {
                let known = self.own(of)?;
                if *mutable && known.plain {
                    return Err(self.docs.shown(t));
                }
                way(format!("&{}{}", if *mutable { "mut " } else { "" }, known.saanru), "$", true)
            }
            Ty::Bounds(_, name) if !name.is_empty() => Ok(self.opened(name)),
            t => self.given(t),
        }
    }

    /// Whether a value of type `t` has one in it that only Rust knows, and then whether it can
    /// be copied.
    fn shared(&mut self, t: &Ty) -> Option<bool> {
        match t {
            Ty::Own(..) => self.own(t).ok().filter(|k| !k.plain).map(|k| k.clones),
            Ty::Std(_, ts) | Ty::Tuple(ts) => ts.iter().filter_map(|t| self.shared(t)).reduce(|a, b| a && b),
            Ty::Slice(t) | Ty::Array(t, _) | Ty::Ref(_, _, t) => self.shared(t),
            // Nobody knows yet.
            Ty::Param(_) | Ty::Bounds(..) => Some(false),
            _ => None,
        }
    }

    /// Whether a type of Saanru could have all of these traits.
    fn can_open(&self, bounds: &[Bound]) -> bool {
        let docs = self.docs;
        bounds.iter().all(|b| match b.name.as_str() {
            // Those of other crates, such as `serde::Serialize`.
            "" => docs.items.get(&b.id).is_none_or(|t| !list(inner(t).1, "implementations").is_empty()),
            "marker::Send" | "ops::Fn" | "ops::FnMut" | "ops::FnOnce" | "future::Future" | "error::Error" | "any::Any" => false,
            n => !n.starts_with("io::") && !n.starts_with("iter::"),
        })
    }

    /// A list that somebody else has, or an array.
    fn given_list(&mut self, t: &Ty, code: &str, slice: bool) -> Fits<Way> {
        if let Ty::Prim(n) = t {
            if is_number(n) {
                return way(format!("{VEC}<{n}>"), format!("{code}.to_vec()"), slice);
            }
        }
        let x = self.given(&Ty::Ref("'_".to_string(), false, Box::new(t.clone())))?;
        way(format!("{VEC}<{}>", x.saanru), format!("{code}.iter().map(|x| {}).collect()", x.on("x")), false)
    }
}

/// A trait of what can stand for text.
fn is_textual(b: &Bound) -> bool {
    let text = |t: Option<&Ty>| match t {
        Some(Ty::Prim(n)) => n == "str",
        Some(Ty::Std(n, ts)) => match n.as_str() {
            "string::String" | "path::Path" | "path::PathBuf" | "ffi::OsStr" | "ffi::OsString" => true,
            "borrow::Cow" | "boxed::Box" | "rc::Rc" | "sync::Arc" => matches!(ts.first(), Some(Ty::Prim(n)) if n == "str"),
            _ => false,
        },
        _ => false,
    };
    match b.name.as_str() {
        "convert::AsRef" | "convert::Into" | "borrow::Borrow" => text(b.args.first()),
        "fmt::Display" | "string::ToString" => true,
        _ => false,
    }
}

/// The lifetimes that the types of crates in `t` have.
fn lives_in(t: &Ty) -> Vec<String> {
    match t {
        Ty::Own(_, ts, lives) => lives.iter().cloned().chain(ts.iter().flat_map(lives_in)).collect(),
        Ty::Std(_, ts) | Ty::Tuple(ts) => ts.iter().flat_map(lives_in).collect(),
        Ty::Bounds(bounds, _) => bounds.iter().flat_map(|b| &b.items).flat_map(|(_, t)| lives_in(t)).collect(),
        Ty::Slice(t) | Ty::Array(t, _) | Ty::Ref(_, _, t) => lives_in(t),
        _ => Vec::new(),
    }
}

/// Whether `t` is what stands for any reader or writer.
fn in_memory(t: &Ty) -> bool {
    let bytes = |ts: &[Ty]| ts.first() == Some(&Ty::Prim("u8".to_string()));
    match t {
        Ty::Std(n, ts) if n == "vec::Vec" => bytes(ts),
        Ty::Std(n, ts) if n == "io::Cursor" => matches!(ts.first(), Some(t @ Ty::Std(n, _)) if n == "vec::Vec" && in_memory(t)),
        _ => false,
    }
}

/// An address of the network is a text in Saanru.
fn is_address(name: &str) -> bool {
    matches!(name, "net::IpAddr" | "net::Ipv4Addr" | "net::Ipv6Addr" | "net::SocketAddr" | "net::SocketAddrV4" | "net::SocketAddrV6")
}

/// The lifetimes of the references in `t`.
fn references(t: &Ty) -> Vec<String> {
    match t {
        Ty::Ref(l, _, t) => std::iter::once(l.clone()).chain(references(t)).collect(),
        Ty::Own(_, ts, _) | Ty::Std(_, ts) | Ty::Tuple(ts) => ts.iter().flat_map(references).collect(),
        Ty::Slice(t) | Ty::Array(t, _) => references(t),
        _ => Vec::new(),
    }
}

/// Whether a `t` refers to nothing that somebody else has.
fn is_owned(t: &Ty) -> bool {
    match t {
        Ty::Ref(..) => false,
        Ty::Std(_, ts) | Ty::Tuple(ts) => ts.iter().all(is_owned),
        Ty::Slice(t) | Ty::Array(t, _) => is_owned(t),
        t => lives_in(t).is_empty(),
    }
}

impl Ty {
    /// The same without the errors of a `Result`.
    fn without_errors(&self) -> Ty {
        let all = |ts: &[Ty]| ts.iter().map(Ty::without_errors).collect::<Vec<_>>();
        match self {
            Ty::Std(n, ts) if n == "result::Result" => Ty::Std(n.clone(), all(&ts[..ts.len().min(1)])),
            Ty::Std(n, ts) => Ty::Std(n.clone(), all(ts)),
            Ty::Own(id, ts, lives) => Ty::Own(*id, all(ts), lives.clone()),
            Ty::Tuple(ts) => Ty::Tuple(all(ts)),
            Ty::Slice(t) => Ty::Slice(Box::new(t.without_errors())),
            Ty::Array(t, n) => Ty::Array(Box::new(t.without_errors()), n.clone()),
            Ty::Ref(l, m, t) => Ty::Ref(l.clone(), *m, Box::new(t.without_errors())),
            Ty::Bounds(bounds, n) => {
                let one = |b: &Bound| Bound {
                    name: b.name.clone(),
                    id: b.id,
                    args: all(&b.args),
                    items: b.items.iter().map(|(n, t)| (n.clone(), t.without_errors())).collect(),
                    call: b.call.as_ref().map(|(ps, r)| (all(ps), Box::new(r.without_errors()))),
                };
                Ty::Bounds(bounds.iter().map(one).collect(), n.clone())
            }
            t => t.clone(),
        }
    }

    /// Whether there is a part in it that nobody has worked out.
    fn is_vague(&self) -> bool {
        match self {
            Ty::Other(_) => true,
            Ty::Own(_, ts, _) | Ty::Std(_, ts) | Ty::Tuple(ts) => ts.iter().any(Ty::is_vague),
            Ty::Slice(t) | Ty::Array(t, _) | Ty::Ref(_, _, t) => t.is_vague(),
            _ => false,
        }
    }

    /// The same without lifetimes.
    fn bare(&self) -> Ty {
        let all = |ts: &[Ty]| ts.iter().map(Ty::bare).collect();
        match self {
            Ty::Own(id, ts, _) => Ty::Own(*id, all(ts), Vec::new()),
            Ty::Std(n, ts) => Ty::Std(n.clone(), all(ts)),
            Ty::Tuple(ts) => Ty::Tuple(all(ts)),
            Ty::Slice(t) => Ty::Slice(Box::new(t.bare())),
            Ty::Array(t, n) => Ty::Array(Box::new(t.bare()), n.clone()),
            Ty::Ref(_, m, t) => Ty::Ref(String::new(), *m, Box::new(t.bare())),
            t => t.clone(),
        }
    }

    /// How many types with arguments are around each other at most.
    fn depth(&self) -> usize {
        let all = |ts: &[Ty]| ts.iter().map(Ty::depth).max().unwrap_or(0);
        match self {
            Ty::Own(_, ts, _) | Ty::Std(_, ts) if !ts.is_empty() => 1 + all(ts),
            Ty::Tuple(ts) => all(ts),
            Ty::Slice(t) | Ty::Array(t, _) | Ty::Ref(_, _, t) => t.depth(),
            _ => 0,
        }
    }

    /// Whether the type parameter `name` is somewhere in it.
    fn mentions(&self, name: &str) -> bool {
        match self {
            Ty::Param(n) => n == name,
            Ty::Own(_, ts, _) | Ty::Std(_, ts) | Ty::Tuple(ts) => ts.iter().any(|t| t.mentions(name)),
            Ty::Bounds(bounds, n) => n == name || bounds.iter().any(|b| b.args.iter().chain(b.items.iter().map(|(_, t)| t)).any(|t| t.mentions(name)) || b.call.as_ref().is_some_and(|(ps, r)| ps.iter().chain([&**r]).any(|t| t.mentions(name)))),
            Ty::Slice(t) | Ty::Array(t, _) | Ty::Ref(_, _, t) => t.mentions(name),
            Ty::Prim(_) | Ty::Other(_) => false,
        }
    }
}

/// An array out of a list, whose length `n` is a number if it is known.
fn sized(n: &str) -> String {
    if is_length(n) { format!("saanru::sized::<_, {n}>($)") } else { "saanru::copied($)".to_string() }
}
fn is_length(n: &str) -> bool {
    n.parse::<u32>().is_ok()
}

/// What a function gives that writes into `saanru_out`, and how: those bytes, and what it has
/// returned if that is anything.
fn written(back: &Way) -> (String, String) {
    let (bytes, out) = (format!("{VEC}<u8>"), "saanru_out.into_inner()");
    let begin = "let mut saanru_out = std::io::Cursor::new(Vec::<u8>::new());";
    match back.saanru.strip_prefix(RESULT).and_then(|r| r.strip_prefix('<')?.strip_suffix(", String>")) {
        Some("()") => (format!("{RESULT}<{bytes}, String>"), format!("{{ {begin} let r = {}; r.map(|_| {out}) }}", back.code)),
        Some(good) => (format!("{RESULT}<({good}, {bytes}), String>"), format!("{{ {begin} let r = {}; r.map(|x| (x, {out})) }}", back.code)),
        None if back.saanru == "()" => (bytes, format!("{{ {begin} {}; {out} }}", back.code)),
        None => (format!("({}, {bytes})", back.saanru), format!("{{ {begin} let r = {}; (r, {out}) }}", back.code)),
    }
}

/// `Cursor<Vec<u8>>` as a part of a name: `CursorVecU8`.
fn joined(shown: &str) -> String {
    shown.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w[..1].to_uppercase() + &w[1..]).collect()
}

/// `csv::Reader<std::fs::File>` as the start of a path in an expression.
fn callable(rust: &str) -> String {
    match rust.split_once('<') {
        Some((name, args)) if args.trim_end_matches('>').split(", ").all(|a| a == crate::lexer::STATIC) => name.to_string(),
        Some(_) => format!("<{rust}>"),
        None => rust.to_string(),
    }
}

/// `text` as a comment of its own line.
fn commented(text: &str, indent: &str) -> String {
    if text.is_empty() { String::new() } else { format!("{indent}/// {text}\n") }
}

/// The first paragraph of what an item says about itself.
fn documentation(item: &Json, indent: &str) -> String {
    let first = text(item, "docs").split("\n\n").next().unwrap_or_default();
    first.lines().map(|l| format!("{indent}/// {}", l.trim()).trim_end().to_string() + "\n").collect()
}

/// Why there is no function that rustc has looked at.
const REFUSED: &str = "rustc refuses it as it would be here";
static NOTHING: std::sync::LazyLock<HashSet<String>> = std::sync::LazyLock::new(HashSet::new);

/// The methods of one type, of which each name exists once.
struct Methods<'a> {
    of: String,
    refused: &'a HashSet<String>,
    names: HashSet<String>,
    text: Vec<String>,
    missing: Vec<(String, String)>,
    /// They come after those that the type has itself.
    traits: Vec<(&'a Json, Env, &'a Json)>,
}

impl Default for Methods<'_> {
    fn default() -> Self {
        Methods { of: String::new(), refused: &NOTHING, names: HashSet::new(), text: Vec::new(), missing: Vec::new(), traits: Vec::new() }
    }
}

impl Methods<'_> {
    fn add(&mut self, name: &str, text: String) {
        if self.refused.contains(&format!("{}::{name}", self.of)) {
            self.missing.push((name.to_string(), REFUSED.to_string()));
        } else if self.names.insert(name.to_string()) {
            self.text.push(text);
        }
    }
}
