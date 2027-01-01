//! Abstract syntax tree for Saanru.

/// True when a type-application name refers to `Vec` (module-qualified or not).
pub fn is_vec_name(name: &str) -> bool {
    name.rsplit("::").next() == Some("Vec")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Span {
    pub line: usize,
    pub col: usize,
    /// Which source file, as an index into the list `file_id` builds. 0 is the
    /// file the compiler was started on.
    pub file: u32,
}

impl Span {
    pub fn new(line: usize, col: usize) -> Self {
        Span { line, col, file: 0 }
    }

    /// The span's number in the tables of places that generated C carries, which is how native code
    /// reports errors: which table, and then 16 bits for the entry in it. 0 is "no place".
    pub fn code(&self) -> usize {
        let mut sites = SITES.lock().unwrap_or_else(|e| e.into_inner());
        let Sites { known, tables, open } = &mut *sites;
        *known.entry(*self).or_insert_with(|| {
            let table = open.entry(self.file).or_insert(usize::MAX);
            if tables.get(*table).is_none_or(|t: &Vec<Span>| t.len() == 0xffff) {
                *table = tables.len();
                tables.push(Vec::new());
            }
            tables[*table].push(*self);
            *table << 16 | tables[*table].len()
        })
    }

    /// The path of the span's file; `root` for the starting file.
    pub fn file_name(&self, root: &str) -> String {
        module_files().get(self.file as usize).filter(|p| !p.is_empty()).cloned().unwrap_or_else(|| root.to_string())
    }
}

/// Each file begins a table of its own, so an edit in one of them leaves the numbers in the code of all others as they are.
struct Sites {
    known: std::collections::BTreeMap<Span, usize>,
    tables: Vec<Vec<Span>>,
    /// Which table a file fills now.
    open: std::collections::BTreeMap<u32, usize>,
}
static SITES: std::sync::Mutex<Sites> = std::sync::Mutex::new(Sites { known: std::collections::BTreeMap::new(), tables: Vec::new(), open: std::collections::BTreeMap::new() });

/// Every span whose `code` was taken, as `site_of` finds them.
pub fn sites() -> Vec<Vec<Span>> {
    SITES.lock().unwrap_or_else(|e| e.into_inner()).tables.clone()
}

/// The span with this `code`.
pub fn site_of(tables: &[Vec<Span>], code: usize) -> Option<Span> {
    tables.get(code >> 16)?.get((code & 0xffff).checked_sub(1)?).copied()
}

static FILES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Start the next watch revision after its predecessor's program and audit have been dropped.
/// Cached syntax is reusable only when the new loader gives its file the same numeric id.
pub fn reset_source_locations() {
    FILES.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let mut sites = SITES.lock().unwrap_or_else(|e| e.into_inner());
    sites.known.clear();
    sites.tables.clear();
    sites.open.clear();
}

/// The number spans use for a module's file.
pub fn file_id(path: &str) -> u32 {
    let mut files = FILES.lock().unwrap_or_else(|e| e.into_inner());
    if files.is_empty() {
        files.push(String::new());
    }
    let i = files.iter().position(|p| p == path).unwrap_or_else(|| {
        files.push(path.to_string());
        files.len() - 1
    });
    i as u32
}

/// Every module file seen so far, by id. Entry 0 is empty.
pub fn module_files() -> Vec<String> {
    FILES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// A language that a program can use things of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lang {
    Python,
    Js,
    Rust,
}

impl Lang {
    /// Those whose objects a program can hold and use as they are.
    pub const OF_OBJECTS: [Lang; 2] = [Lang::Python, Lang::Js];

    pub fn name(self) -> &'static str {
        match self {
            Lang::Python => "Python",
            Lang::Js => "JavaScript",
            Lang::Rust => "Rust",
        }
    }

    /// What `extern` calls it.
    pub fn word(self) -> &'static str {
        match self {
            Lang::Python => "python",
            Lang::Js => "js",
            Lang::Rust => "rust",
        }
    }

    pub fn of_word(word: &str) -> Option<Lang> {
        [Lang::Python, Lang::Js, Lang::Rust].into_iter().find(|l| l.word() == word)
    }

    fn prefix(self) -> &'static str {
        match self {
            Lang::Python => "py",
            Lang::Js => "js",
            Lang::Rust => "rs",
        }
    }

    /// What the checker calls for the operation `what` on an object, like `py.get` for
    /// `x.name`. No name in a program has a dot in it.
    pub fn op(self, what: &str) -> String {
        format!("{}.{}", self.prefix(), what)
    }

    /// The operation behind such a name.
    pub fn of(call: &str) -> Option<(Lang, &str)> {
        let (prefix, what) = call.split_once('.')?;
        [Lang::Python, Lang::Js, Lang::Rust].into_iter().find(|l| l.prefix() == prefix).map(|l| (l, what))
    }
}

/// `f(a, k = v)` has its last argument in a `StructLit` of this name, with the field `k`.
pub const NAMED: &str = "=";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    F32,
    F64,
    Bool,
    Str,
    /// NUL-terminated C string, for the C ABI.
    CStr,
    /// Opaque C pointer (handle), for the C ABI.
    Ptr,
    /// Heap-allocated, growable, owned string.
    String,
    Unit,
    Array(Box<Type>, usize),
    Named(String),
    /// A generic type parameter, e.g. `T` in `fn id<T>(x: T) -> T`.
    Param(String),
    /// A generic type application, e.g. `Pair<i64, bool>`.
    App(String, Vec<Type>),
    /// `&T` or `&mut T`.
    Ref(Box<Type>, bool),
    /// `fn(A, B) -> C`
    Fn(Vec<Type>, Box<Type>),
    /// `(A, B)`
    Tuple(Vec<Type>),
    /// `dyn Trait` - dynamic dispatch through a trait.
    Dyn(String),
    /// `Thread` - a handle returned by `spawn`.
    Thread,
    /// `Py` or `Js`: any object of that language.
    Foreign(Lang),
    /// Internal: a type argument that is left to later uses, by number.
    Open(usize),
    /// Internal: type of an integer literal before it is pinned down.
    IntLit,
    /// Internal: type of a `return`/`break` expression position.
    Never,
}

impl Type {
    pub fn is_integer(&self) -> bool {
        matches!(
            self,
            Type::I8 | Type::I16 | Type::I32 | Type::I64 | Type::U8 | Type::U16 | Type::U32 | Type::U64 | Type::IntLit
        )
    }

    pub fn is_float(&self) -> bool {
        matches!(self, Type::F32 | Type::F64)
    }

    pub fn is_numeric(&self) -> bool {
        self.is_integer() || self.is_float()
    }
}

impl std::fmt::Display for Type {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Type::I8 => write!(f, "i8"),
            Type::I16 => write!(f, "i16"),
            Type::I32 => write!(f, "i32"),
            Type::I64 => write!(f, "i64"),
            Type::U8 => write!(f, "u8"),
            Type::U16 => write!(f, "u16"),
            Type::U32 => write!(f, "u32"),
            Type::U64 => write!(f, "u64"),
            Type::F32 => write!(f, "f32"),
            Type::F64 => write!(f, "f64"),
            Type::Bool => write!(f, "bool"),
            Type::Str => write!(f, "str"),
            Type::CStr => write!(f, "CStr"),
            Type::Ptr => write!(f, "Ptr"),
            Type::String => write!(f, "String"),
            Type::Unit => write!(f, "()"),
            Type::Array(t, n) => write!(f, "[{}; {}]", t, n),
            Type::Named(n) => write!(f, "{}", n),
            Type::Param(n) => write!(f, "{}", n),
            Type::Ref(inner, m) => write!(f, "&{}{}", if *m { "mut " } else { "" }, inner),
            Type::Tuple(items) => {
                let items: Vec<String> = items.iter().map(|t| t.to_string()).collect();
                write!(f, "({})", items.join(", "))
            }
            Type::Dyn(name) => write!(f, "dyn {}", name),
            Type::Thread => write!(f, "Thread"),
            Type::Foreign(Lang::Python) => write!(f, "Py"),
            Type::Foreign(Lang::Js) => write!(f, "Js"),
            Type::Foreign(Lang::Rust) => write!(f, "Rs"),
            Type::Fn(params, ret) => {
                let params: Vec<String> = params.iter().map(|t| t.to_string()).collect();
                write!(f, "fn({}) -> {}", params.join(", "), ret)
            }
            Type::App(n, args) => {
                let args: Vec<String> = args.iter().map(|t| t.to_string()).collect();
                write!(f, "{}<{}>", n, args.join(", "))
            }
            Type::Open(_) => write!(f, "_"),
            Type::IntLit => write!(f, "{{integer}}"),
            Type::Never => write!(f, "!"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

impl BinOp {
    pub fn is_bitwise(self) -> bool {
        matches!(self, BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr)
    }

    /// The operator on 64-bit integers; `None` for a shift outside 0..=63.
    /// Shifting left drops the bits that leave, shifting right keeps the sign.
    /// The exact result of an operation on integers of 64 bits, before it has to fit
    /// `unsigned` (`u64`) or `i64`. `None` for a division by 0, a shift by an amount
    /// outside 0..=63, and what is not arithmetic. A left shift drops the bits that
    /// leave the 64.
    pub fn exact(self, a: i128, b: i128, unsigned: bool) -> Option<i128> {
        match self {
            BinOp::Add => Some(a + b),
            BinOp::Sub => Some(a - b),
            // Two numbers near 2^64 have a product that only 128 unsigned bits hold;
            // anything outside the type will do for it.
            BinOp::Mul => Some(a.checked_mul(b).unwrap_or(i128::MAX)),
            BinOp::Div => a.checked_div(b),
            BinOp::Rem => a.checked_rem(b),
            BinOp::BitAnd => Some(a & b),
            BinOp::BitOr => Some(a | b),
            BinOp::BitXor => Some(a ^ b),
            BinOp::Shl if unsigned => (0..64).contains(&b).then(|| ((a as u64) << b).into()),
            BinOp::Shl => (0..64).contains(&b).then(|| (((a as u64) << b) as i64).into()),
            BinOp::Shr => (0..64).contains(&b).then(|| a >> b),
            _ => None,
        }
    }

    pub fn bitwise(self, a: i64, b: i64) -> Option<i64> {
        match self {
            BinOp::BitAnd => Some(a & b),
            BinOp::BitOr => Some(a | b),
            BinOp::BitXor => Some(a ^ b),
            BinOp::Shl => (0..64).contains(&b).then(|| ((a as u64) << b) as i64),
            BinOp::Shr => (0..64).contains(&b).then(|| a >> b),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Int(i64),
    /// A literal above `i64::MAX`, which is a `u64`. Apart, to keep the others small.
    Big(u64),
    Float(f64),
    Str(String),
    Bool(bool),
    Var(String),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    /// `f<T, U>(args)` - expanded away by monomorphization.
    GenericCall(String, Vec<Type>, Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
    Field(Box<Expr>, String),
    /// `Name { field: value }` or `Name<T, U> { field: value }`.
    StructLit(String, Vec<Type>, Vec<(String, Expr)>),
    /// `&place` or `&mut place`.
    Borrow(Box<Expr>, bool),
    /// `receiver.method(args)`
    MethodCall(Box<Expr>, String, Vec<Expr>),
    /// `receiver.method<T>(args)`. The checker finds whose method that is; monomorphization
    /// makes it a call of the copy for those types.
    GenericMethod(Box<Expr>, String, Vec<Type>, Vec<Expr>),
    /// `(a, b)`; `()` when empty, the only value of type `()`.
    TupleLit(Vec<Expr>),
    /// `|x: i64| -> i64 { ... }`
    Closure(ClosureExpr),
    /// Calling a value of function type: `f(args)` where `f` is not a name.
    CallValue(Box<Expr>, Vec<Expr>),
    ArrayLit(Vec<Expr>),
    ArrayRepeat(Box<Expr>, usize),
    Cast(Box<Expr>, Type),
    /// Inserted after type checking around `i8`..`u64` arithmetic: the value,
    /// or an overflow trap when it does not fit the type.
    Check(Box<Expr>, Type),
    /// `if`, `match` or `{ ... }` used as a value: the block runs, and the
    /// `Give` it ends at is the result. An `if` or `match` is the block's only
    /// statement.
    Value(Box<Block>),
    /// `e?`. The checker finds which enum it is about, then monomorphization
    /// turns it into a `Value` that matches on `e`, so later stages never see it.
    Try(Box<Expr>),
    /// `ui { ... }`, and what is in it that is no statement elsewhere. `ui.rs` rewrites these
    /// right after loading, so only the loader and the formatter know them.
    Ui(Box<Ui>),
}

#[derive(Clone, Debug)]
pub enum Ui {
    /// The elements between `{` and `}`: of `ui`, or the last argument of the call that
    /// `row(gap = 8) { ... }` is. Those without arguments, `row { ... }`, have the place of
    /// their name instead of that of a `(`.
    Nodes(Block),
    /// `for name in over key k { ... }` between elements.
    Rows(Rows),
}

#[derive(Clone, Debug)]
pub struct Rows {
    pub name: String,
    pub over: Expr,
    /// The other end of a range, and whether that is part of it.
    pub end: Option<(Expr, bool)>,
    pub key: Option<Expr>,
    pub body: Block,
}

/// `async { ... }` calls this, with a closure and whether that uses variables of others.
pub const TASK_START: &str = "std::task::start";
/// The type of what it returns.
pub const TASK: &str = "std::task::Task";
/// What is inside of that. While it is there, so is what the task uses.
pub const TASK_HANDLE: &str = "std::task::Handle";
/// The result of an `async { ... }` that does not say what it gives. The checker finds out.
pub const FOUND_LATER: Type = Type::Open(usize::MAX);

/// The closure in `async { ... }`.
pub fn started(e: &Expr) -> Option<&ClosureExpr> {
    match &e.kind {
        ExprKind::Call(f, args) if f == TASK_START || f.starts_with(TASK_START) && f[TASK_START.len()..].starts_with('<') => match args.first().map(|a| &a.kind) {
            Some(ExprKind::Closure(c)) => Some(c),
            _ => None,
        },
        _ => None,
    }
}

/// What a `let` with a pattern calls the value, before the names in the pattern get their parts.
/// `let P { x, .. } = e;` is `let __let_0 = match e { P { x, .. } => {} }; let x = __let_0.x;`: the
/// checker looks at the pattern and leaves `e` of the `match`. A pattern with a variant in it needs
/// the `match`, whose arm then gives the names.
pub const LET: &str = "__let_";

/// The value and the arm of the `match` in such a `let`.
pub fn let_pattern<'e>(name: &str, init: &'e Expr) -> Option<(&'e Expr, &'e MatchArm)> {
    let ExprKind::Value(b) = &init.kind else { return None };
    match b.stmts.as_slice() {
        // `sugar.rs` may have put the name of a borrow before it.
        [.., Stmt { kind: StmtKind::Match { scrutinee, arms }, .. }] if name.starts_with(LET) && arms.len() == 1 => Some((scrutinee, &arms[0])),
        _ => None,
    }
}

/// The builtin that puts its texts into one new `String`, which is what `f"..."` means.
pub const JOIN: &str = "text.join";
/// The same for `a + b + c`, once the checker knows that these are texts.
pub const ADD: &str = "text.add";
/// The builtin that gives the text of a value in an `f"..."`: as `println` shows it, or with the
/// layout that the second argument has. See `text.rs`.
pub const SHOW: &str = "text.show";

/// What a `Try` binds the payload to; read exactly once.
pub const TRY_BINDING: &str = "__try";

impl Expr {
    /// The value of a literal such as `b'a'`: a number that is cast to `u8` where it
    /// stands. The cast in `97 as u8` has a place of its own.
    pub fn byte(&self) -> Option<u8> {
        match &self.kind {
            ExprKind::Cast(x, Type::U8) if x.span == self.span => if let ExprKind::Int(n) = x.kind { u8::try_from(n).ok() } else { None },
            _ => None,
        }
    }

    /// What the program says there, without the conversions that the checker has put
    /// around it. Those have the place of what they convert.
    pub fn written(&self) -> &Expr {
        match &self.kind {
            ExprKind::Cast(x, _) | ExprKind::Check(x, _) if x.span == self.span && self.byte().is_none() => x.written(),
            _ => self,
        }
    }

    /// Direct subexpressions, in evaluation order. A closure has none, since
    /// its body runs later, and neither has a `Value`: it holds statements.
    pub fn children(&self) -> Vec<&Expr> {
        match &self.kind {
            ExprKind::Int(_)
            | ExprKind::Big(_)
            | ExprKind::Float(_)
            | ExprKind::Str(_)
            | ExprKind::Bool(_)
            | ExprKind::Var(_)
            | ExprKind::Closure(_)
            | ExprKind::Ui(_)
            | ExprKind::Value(_) => Vec::new(),
            ExprKind::Unary(_, x)
            | ExprKind::Cast(x, _)
            | ExprKind::Check(x, _)
            | ExprKind::ArrayRepeat(x, _)
            | ExprKind::Borrow(x, _)
            | ExprKind::Try(x)
            | ExprKind::Field(x, _) => vec![x],
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => vec![a, b],
            ExprKind::Call(_, args)
            | ExprKind::GenericCall(_, _, args)
            | ExprKind::ArrayLit(args)
            | ExprKind::TupleLit(args) => args.iter().collect(),
            ExprKind::StructLit(_, _, fields) => fields.iter().map(|(_, v)| v).collect(),
            ExprKind::MethodCall(base, _, args) | ExprKind::GenericMethod(base, _, _, args) | ExprKind::CallValue(base, args) => {
                std::iter::once(&**base).chain(args).collect()
            }
        }
    }

    /// `children`, for rewriting them.
    pub fn children_mut(&mut self) -> Vec<&mut Expr> {
        match &mut self.kind {
            ExprKind::Int(_)
            | ExprKind::Big(_)
            | ExprKind::Float(_)
            | ExprKind::Str(_)
            | ExprKind::Bool(_)
            | ExprKind::Var(_)
            | ExprKind::Closure(_)
            | ExprKind::Ui(_)
            | ExprKind::Value(_) => Vec::new(),
            ExprKind::Unary(_, x)
            | ExprKind::Cast(x, _)
            | ExprKind::Check(x, _)
            | ExprKind::ArrayRepeat(x, _)
            | ExprKind::Borrow(x, _)
            | ExprKind::Try(x)
            | ExprKind::Field(x, _) => vec![x],
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => vec![a, b],
            ExprKind::Call(_, args)
            | ExprKind::GenericCall(_, _, args)
            | ExprKind::ArrayLit(args)
            | ExprKind::TupleLit(args) => args.iter_mut().collect(),
            ExprKind::StructLit(_, _, fields) => fields.iter_mut().map(|(_, v)| v).collect(),
            ExprKind::MethodCall(base, _, args) | ExprKind::GenericMethod(base, _, _, args) | ExprKind::CallValue(base, args) => {
                std::iter::once(&mut **base).chain(args).collect()
            }
        }
    }
}

impl Expr {
    /// The blocks of every `Value` in this expression, outermost only.
    pub fn values(&self) -> Vec<&Block> {
        let mut out = Vec::new();
        self.collect_values(&mut out);
        out
    }

    /// How a variable or fields of it are written: `self.out`. Other expressions have none.
    pub fn path(&self) -> Option<String> {
        match &self.kind {
            ExprKind::Var(n) => Some(n.clone()),
            ExprKind::Field(x, field) => Some(format!("{}.{}", x.path()?, field)),
            _ => None,
        }
    }

    /// The same for elements, and for what is in them, where it is the place of all elements:
    /// `self.items` for `self.items[i].name`.
    pub fn place(&self) -> Option<String> {
        self.path().or_else(|| match &self.kind {
            ExprKind::Field(x, _) | ExprKind::Index(x, _) => x.place(),
            _ => None,
        })
    }

    /// The first `?` in this expression.
    pub fn find_try(&self) -> Option<&Expr> {
        match self.kind {
            ExprKind::Try(_) => Some(self),
            _ => self.children().into_iter().find_map(Expr::find_try),
        }
    }

    fn collect_values<'e>(&'e self, out: &mut Vec<&'e Block>) {
        if let ExprKind::Value(b) = &self.kind {
            out.push(b);
        }
        for x in self.children() {
            x.collect_values(out);
        }
    }
}

/// What an expression consists of.
pub struct Parts<'e> {
    /// The expression itself, then its parts in the order in which they are evaluated, but
    /// nothing that is in a value or a closure.
    pub all: Vec<&'e Expr>,
    /// The places that those mention.
    inside: Vec<String>,
    /// The other places, each as a whole.
    places: Vec<String>,
}

impl<'e> Parts<'e> {
    pub fn of(e: &'e Expr) -> Parts<'e> {
        let (mut all, mut inside) = (Vec::new(), Vec::new());
        parts_of(e, &mut all, &mut inside);
        let bases: std::collections::HashSet<usize> = all.iter().filter_map(|e| if let ExprKind::Field(x, _) = &e.kind { Some(&**x as *const Expr as usize) } else { None }).collect();
        let places = all.iter().filter(|e| !bases.contains(&(**e as *const Expr as usize))).filter_map(|e| e.path()).collect();
        Parts { all, inside, places }
    }

    /// Whether only one part uses the place `p`, or something in it.
    pub fn once(&self, p: &str) -> bool {
        self.places.iter().filter(|q| overlap(p, q)).count() == 1 && !self.inside.iter().any(|q| overlap(p, q))
    }
}

/// `e` and what it consists of. For what a value or a closure has inside there are only
/// the places that it mentions, in `inside`.
pub fn parts_of<'e>(e: &'e Expr, all: &mut Vec<&'e Expr>, inside: &mut Vec<String>) {
    all.push(e);
    match &e.kind {
        ExprKind::Value(b) => inside.extend(free_places(b, &[])),
        ExprKind::Closure(cl) => inside.extend(free_vars(&cl.body, &cl.params)),
        _ => e.children().into_iter().for_each(|x| parts_of(x, all, inside)),
    }
}

impl Stmt {
    /// The expression whose parts can hand over what a variable has when this runs.
    pub fn taking(&self) -> Option<&Expr> {
        match &self.kind {
            StmtKind::Assign { value: e, .. }
            | StmtKind::Let { init: e, .. }
            | StmtKind::Return(Some(e))
            | StmtKind::Expr(e)
            | StmtKind::Give(e)
            | StmtKind::If { cond: e, .. }
            | StmtKind::Match { scrutinee: e, .. } => Some(e),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Let {
        name: String,
        ty: Option<Type>,
        mutable: bool,
        init: Expr,
    },
    Assign {
        target: Expr,
        value: Expr,
    },
    Expr(Expr),
    Return(Option<Expr>),
    /// The value of the `ExprKind::Value` this statement ends.
    Give(Expr),
    If {
        cond: Expr,
        then_block: Block,
        else_block: Option<Block>,
    },
    While {
        cond: Expr,
        /// `invariant { P }` clauses: proved by induction in range analysis.
        invariants: Vec<Expr>,
        /// `decreases { a, b }`: why the loop ends.
        decreases: Vec<Expr>,
        body: Block,
    },
    Break,
    Continue,
    Block(Block),
    Match {
        scrutinee: Expr,
        arms: Vec<MatchArm>,
    },
    /// `if c` behind the pattern of an arm, and always the first statement of its body: where `c`
    /// is false, the arm is left and the next one has its turn. See `MatchArm::guard`.
    Guard(Expr),
}

#[derive(Clone, Debug)]
pub struct ClosureExpr {
    pub params: Vec<(String, Type)>,
    pub ret: Type,
    pub body: Block,
    pub span: Span,
    /// Of a `ui { }`: it is gone before anything can change, so it takes nothing away from
    /// the code around it.
    pub lends: bool,
}

impl Pattern {
    /// The patterns that this one is made of, in the order in which they are written.
    pub fn parts(&self) -> Vec<&Pattern> {
        match self {
            Pattern::Wildcard | Pattern::Lit(_) | Pattern::Range { .. } => Vec::new(),
            Pattern::Name(_, p) => p.iter().map(|p| &**p).collect(),
            Pattern::Variant { parts, .. } | Pattern::Tuple(parts) | Pattern::Or(parts) => parts.iter().collect(),
            Pattern::Struct { fields, .. } => fields.iter().map(|(_, p)| p).collect(),
        }
    }

    /// All variable names bound by a pattern (including inside `Or`s).
    pub fn binding_names(&self) -> Vec<String> {
        fn walk(p: &Pattern, out: &mut Vec<String>) {
            if let Pattern::Name(n, _) = p {
                if !out.contains(n) {
                    out.push(n.clone());
                }
            }
            p.parts().into_iter().for_each(|p| walk(p, out));
        }
        let mut out = Vec::new();
        walk(self, &mut out);
        out
    }

    fn binds(&self) -> bool {
        matches!(self, Pattern::Name(..)) || self.parts().into_iter().any(Pattern::binds)
    }

    /// What a part of a variant is called when it is no more than a name: `_` for none.
    pub fn plain_name(&self) -> Option<&str> {
        match self {
            Pattern::Wildcard => Some("_"),
            Pattern::Name(n, None) => Some(n),
            _ => None,
        }
    }

    /// Whether it is one of those that a `switch` can tell apart: a literal, `_`, a variant with
    /// nothing but names in it, or several of these.
    pub fn is_flat(&self) -> bool {
        match self {
            Pattern::Wildcard | Pattern::Lit(_) => true,
            Pattern::Range { .. } | Pattern::Name(..) | Pattern::Struct { .. } | Pattern::Tuple(_) => false,
            Pattern::Variant { parts, .. } => parts.iter().all(|p| p.plain_name().is_some()),
            Pattern::Or(alts) => alts.iter().all(Pattern::is_flat),
        }
    }

    /// Whether every value fits, as far as the pattern alone shows.
    pub fn takes_all(&self) -> bool {
        match self {
            Pattern::Wildcard => true,
            Pattern::Name(_, p) => p.as_ref().is_none_or(|p| p.takes_all()),
            Pattern::Struct { .. } | Pattern::Tuple(_) => self.parts().into_iter().all(Pattern::takes_all),
            Pattern::Or(alts) => alts.iter().any(Pattern::takes_all),
            Pattern::Lit(_) | Pattern::Range { .. } | Pattern::Variant { .. } => false,
        }
    }

    /// The first and the last number that a literal or a range takes, as far as it has them.
    pub fn numbers(&self) -> Option<(Option<i128>, Option<i128>)> {
        match self {
            Pattern::Lit(e) => whole(e).map(|n| (Some(n), Some(n))),
            Pattern::Range { low, high, inclusive } => {
                // An end that is no number is not the same as none: all of this is unknown then.
                let end = |e: &Option<Expr>| e.as_ref().map_or(Some(None), |e| whole(e).map(Some));
                Some((end(low)?, end(high)?.map(|n| if *inclusive { n } else { n - 1 })))
            }
            _ => None,
        }
    }

    /// Whether some alternatives in it bind names, so that a value can fit in more than one way.
    pub fn splits(&self) -> bool {
        matches!(self, Pattern::Or(_)) && self.binds() || self.parts().into_iter().any(Pattern::splits)
    }

    /// The patterns that this one is short for, in the order in which they are tried: one for
    /// each way in which the names can get a value. `|` between patterns without names is only
    /// one test.
    pub fn ways(&self) -> Vec<Pattern> {
        if !self.splits() {
            return vec![self.clone()];
        }
        // Those of the first part change last.
        let each = |parts: &[Pattern]| {
            parts.iter().fold(vec![Vec::new()], |all: Vec<Vec<Pattern>>, p| {
                let ways = p.ways();
                all.iter().flat_map(|before| ways.iter().map(|w| [before.as_slice(), std::slice::from_ref(w)].concat())).collect()
            })
        };
        match self {
            Pattern::Or(alts) => alts.iter().flat_map(Pattern::ways).collect(),
            Pattern::Name(n, Some(p)) => p.ways().into_iter().map(|p| Pattern::Name(n.clone(), Some(Box::new(p)))).collect(),
            Pattern::Variant { enum_name, variant, parts } => {
                each(parts).into_iter().map(|parts| Pattern::Variant { enum_name: enum_name.clone(), variant: variant.clone(), parts }).collect()
            }
            Pattern::Tuple(parts) => each(parts).into_iter().map(Pattern::Tuple).collect(),
            Pattern::Struct { name, fields, rest } => {
                let (names, parts): (Vec<String>, Vec<Pattern>) = fields.iter().cloned().unzip();
                let with = |parts: Vec<Pattern>| Pattern::Struct { name: name.clone(), fields: names.iter().cloned().zip(parts).collect(), rest: *rest };
                each(&parts).into_iter().map(with).collect()
            }
            Pattern::Wildcard | Pattern::Lit(_) | Pattern::Range { .. } | Pattern::Name(_, None) => vec![self.clone()],
        }
    }

    /// The text of a pattern, with `show` for the literals in it.
    pub fn text(&self, show: &mut dyn FnMut(&Expr) -> String) -> String {
        match self {
            Pattern::Wildcard => "_".to_string(),
            Pattern::Lit(e) => show(e),
            Pattern::Range { low, high, inclusive } => {
                let mut end = |e: &Option<Expr>| e.as_ref().map_or(String::new(), &mut *show);
                let low = end(low);
                format!("{}{}{}", low, if *inclusive { "..=" } else { ".." }, end(high))
            }
            Pattern::Name(n, None) => n.clone(),
            // `n @ 1 | 2` would be a name for the first one only.
            Pattern::Name(n, Some(p)) if matches!(**p, Pattern::Or(_)) => format!("{} @ ({})", n, p.text(show)),
            Pattern::Name(n, Some(p)) => format!("{} @ {}", n, p.text(show)),
            Pattern::Variant { enum_name, variant, parts } if parts.is_empty() => format!("{}::{}", enum_name, variant),
            Pattern::Variant { enum_name, variant, parts } => {
                format!("{}::{}({})", enum_name, variant, parts.iter().map(|p| p.text(show)).collect::<Vec<_>>().join(", "))
            }
            Pattern::Tuple(parts) if parts.len() == 1 => format!("({},)", parts[0].text(show)),
            Pattern::Tuple(parts) => format!("({})", parts.iter().map(|p| p.text(show)).collect::<Vec<_>>().join(", ")),
            Pattern::Struct { name, fields, rest } => {
                // `x` is short for `x: x`.
                let field = |(n, p): &(String, Pattern)| if p.plain_name() == Some(n) { n.clone() } else { format!("{}: {}", n, p.text(show)) };
                let mut all: Vec<String> = fields.iter().map(field).collect();
                all.extend(rest.then(|| "..".to_string()));
                if all.is_empty() { format!("{} {{}}", name) } else { format!("{} {{ {} }}", name, all.join(", ")) }
            }
            Pattern::Or(alts) => alts.iter().map(|p| p.text(show)).collect::<Vec<_>>().join(" | "),
        }
    }
}

/// The value of an integer literal, negated or not.
pub fn whole(e: &Expr) -> Option<i128> {
    match &e.kind {
        ExprKind::Int(n) => Some((*n).into()),
        ExprKind::Big(n) => Some((*n).into()),
        ExprKind::Unary(UnOp::Neg, x) => whole(x).map(|n| -n),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct MatchArm {
    pub pattern: Pattern,
    /// It starts with a `StmtKind::Guard` if the arm has one. So all that goes through
    /// statements sees the condition, with what the pattern binds.
    pub body: Block,
    pub span: Span,
}

impl MatchArm {
    /// The condition behind the pattern.
    pub fn guard(&self) -> Option<&Expr> {
        match self.body.stmts.first() {
            Some(Stmt { kind: StmtKind::Guard(e), .. }) => Some(e),
            _ => None,
        }
    }

    /// The body without the guard.
    pub fn rest(&self) -> &[Stmt] {
        &self.body.stmts[usize::from(self.guard().is_some())..]
    }
}

#[derive(Clone, Debug)]
pub enum Pattern {
    Wildcard,
    /// A literal pattern: `0`, `-1`, `true`, `"text"`.
    Lit(Expr),
    /// `1..=5`, `1..5`, `5..`, `..5`: `inclusive` says whether `high` is part of it.
    Range { low: Option<Expr>, high: Option<Expr>, inclusive: bool },
    /// `n`, a name for the value, or `n @ P` for one that `P` takes.
    Name(String, Option<Box<Pattern>>),
    /// `P { x, y: 0, .. }`: `rest` is the `..`, for fields that it does not name.
    Struct { name: String, fields: Vec<(String, Pattern)>, rest: bool },
    /// `(a, b)`, and `()` for the only value of its type.
    Tuple(Vec<Pattern>),
    /// `Enum::Variant` or `Enum::Variant(a, b)`.
    Variant { enum_name: String, variant: String, parts: Vec<Pattern> },
    /// `P1 | P2 | ...`
    Or(Vec<Pattern>),
}

/// A compile-time constant value.
#[derive(Clone, Debug, PartialEq)]
pub enum ConstValue {
    Int(i128),
    Float(f64),
    Bool(bool),
    Str(String),
}

#[derive(Clone, Debug)]
pub struct ConstDecl {
    pub name: String,
    pub doc: Vec<String>,
    pub ty: Type,
    pub value: Expr,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct FnDecl {
    pub name: String,
    /// `///` documentation lines.
    pub doc: Vec<String>,
    /// For `extern fn`: the C symbol to call (no body is generated).
    pub c_symbol: Option<String>,
    /// For `extern python fn` and the like, up to the loader, which gives them a body. That of
    /// a function of Rust is `rs.call(...)`, which calls `c_symbol`; it keeps this, because
    /// the native build makes that symbol.
    pub foreign: Option<Foreign>,
    pub is_extern: bool,
    /// `async fn f() -> T`: `ret` is a `Task<T>`, and the body starts it.
    pub is_async: bool,
    /// Type parameters with their trait bounds: `fn f<T: Show, U>`.
    pub type_params: Vec<(String, Vec<String>)>,
    pub params: Vec<(String, Type)>,
    pub ret: Type,
    /// Parameter indices for the leading, statically required preconditions.
    pub refined_params: Vec<usize>,
    /// The first postcondition is a statically required result refinement.
    pub refined_result: bool,
    pub requires: Vec<Expr>,
    pub ensures: Vec<Expr>,
    /// `decreases { a, b }`: why the recursion ends. See `decreases.rs`.
    pub decreases: Vec<Expr>,
    pub body: Block,
    pub span: Span,
}

/// Where a function is that another language has.
#[derive(Clone, Debug)]
pub struct Foreign {
    pub lang: Lang,
    pub source: Source,
    /// `borrows { a, b }`: the parameters that a value of Rust in the result refers to.
    /// Without it, all that are lent.
    pub borrows: Option<Vec<String>>,
    /// In a copy of a generic function: what its type parameters are.
    pub types: Vec<(String, Type)>,
}

#[derive(Clone, Debug)]
pub enum Source {
    /// `= numpy.mean`. In Rust it is one text, since it can have types in it.
    Path(Vec<String>),
    /// `{ ... }`: what is between the braces, and where the first one is.
    Code { text: String, at: Span },
}

impl FnDecl {
    pub fn is_rust(&self) -> bool {
        matches!(self.foreign, Some(Foreign { lang: Lang::Rust, .. }))
    }
}

/// The code of another language in one file of the program, at the lines it has there.
#[derive(Clone, Debug)]
pub struct Guest {
    pub lang: Lang,
    pub file: String,
    /// What spans in it have as their file.
    pub id: u32,
    /// The folder of the file, from the root of the file system.
    pub dir: String,
    pub source: String,
}

#[derive(Clone, Debug)]
pub struct TraitMethodSig {
    pub name: String,
    pub params: Vec<(String, Type)>,
    pub ret: Type,
    /// An optional default body, copied into impls that do not define it.
    pub default: Option<Block>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct TraitDecl {
    pub name: String,
    pub doc: Vec<String>,
    pub methods: Vec<TraitMethodSig>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct EnumDecl {
    pub name: String,
    pub doc: Vec<String>,
    /// `extern rust enum Op = semver::Op { ... }`: the enum there.
    pub rust: Option<String>,
    pub type_params: Vec<String>,
    /// For the last of `type_params`: the arguments when they are left out.
    pub defaults: Vec<Type>,
    pub variants: Vec<(String, Vec<Type>)>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct StructDecl {
    pub name: String,
    pub doc: Vec<String>,
    /// `extern struct`: C layout and ABI field widths, shareable with C.
    pub is_extern: bool,
    /// `extern type`: a pointer whose inside only C knows. It has no fields.
    pub opaque: Option<Opaque>,
    /// `extern rust struct P = geo::Point { ... }`: the struct there.
    pub rust: Option<String>,
    pub type_params: Vec<String>,
    /// For the last of `type_params`: the arguments when they are left out.
    pub defaults: Vec<Type>,
    pub fields: Vec<(String, Type)>,
    pub span: Span,
}

/// What C calls to keep an `extern type` and to give it up.
#[derive(Clone, Debug)]
pub struct Opaque {
    /// `clone: f`: the value counts its owners itself, and `f` adds one. Without it Saanru
    /// counts them.
    pub clone: Option<String>,
    /// `drop: f`: frees the value, or takes one owner away.
    pub drop: String,
    /// `extern rust type Regex = regex::Regex;`: the type there. The native build makes `drop`.
    pub rust: Option<String>,
}

/// `<K, V = i64>` as it is written, or nothing.
pub fn shown_params(params: &[String], defaults: &[Type], show: fn(&Type) -> String) -> String {
    if params.is_empty() {
        return String::new();
    }
    let plain = params.len() - defaults.len();
    let all = params.iter().enumerate().map(|(i, p)| match i.checked_sub(plain) {
        Some(d) => format!("{} = {}", p, show(&defaults[d])),
        None => p.clone(),
    });
    format!("<{}>", all.collect::<Vec<_>>().join(", "))
}

#[derive(Clone, Debug)]
pub enum Item {
    Fn(FnDecl),
    Const(ConstDecl),
    Struct(StructDecl),
    Enum(EnumDecl),
    /// `impl Type { fn ... }` or `impl Trait for Type { fn ... }`
    Impl {
        trait_name: Option<String>,
        ty: Type,
        methods: Vec<FnDecl>,
        type_params: Vec<String>,
        span: Span,
    },
    /// `trait Name { fn m(&self) -> T; ... }`
    Trait(TraitDecl),
    /// `mod name;` - loads `name.snru` next to the current file.
    Mod { name: String, span: Span },
    /// `use a::b::c;` - imports the last segment, or `use a::b::c as d;`. Of `use a::{b, c};`
    /// there is one for each name, and `group` is where the `{` is.
    Use { path: Vec<String>, alias: Option<String>, span: Span, group: Option<Span> },
    /// `extern python { ... }`: code for the functions of this file that Python has.
    Foreign { lang: Lang, code: String, span: Span },
}

#[derive(Clone, Debug, Default)]
pub struct Program {
    /// `//!` module documentation.
    pub doc: Vec<String>,
    pub items: Vec<Item>,
    /// Whether it has anything of another language in it: most programs do not.
    pub foreign: bool,
    /// Whether it has a `ui { }` in it.
    pub ui: bool,
    pub guests: Vec<Guest>,
    /// Package graph index for each loaded source id, including modules resolved via SAANRU_PATH.
    pub file_packages: std::collections::BTreeMap<u32, usize>,
}

/// Names a block uses that it does not declare (parameters count as declared),
/// including the functions it calls and bare enum variants.
/// Used to decide what a closure captures.
pub fn free_vars(b: &Block, params: &[(String, Type)]) -> Vec<String> {
    let mut bound: Vec<std::collections::HashSet<String>> =
        vec![params.iter().map(|(n, _)| n.clone()).collect()];
    let mut out: Vec<String> = Vec::new();
    walk_block(b, &mut bound, &mut out, false);
    out
}

/// Whether two places, as `Expr::path` writes them, share storage: one is the other or a part of it.
pub fn overlap(a: &str, b: &str) -> bool {
    let within = |a: &str, b: &str| a.strip_prefix(b).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'));
    within(a, b) || within(b, a)
}

/// The same, but where a block only uses a field of a variable, that is the place: `self.out`.
pub fn free_places(b: &Block, params: &[(String, Type)]) -> Vec<String> {
    let mut bound = vec![params.iter().map(|(n, _)| n.clone()).collect()];
    let mut out = Vec::new();
    walk_block(b, &mut bound, &mut out, true);
    out
}

fn mention(bound: &[std::collections::HashSet<String>], out: &mut Vec<String>, name: &str) {
    let root = name.split('.').next().unwrap_or(name);
    let is_bound = bound.iter().any(|s| s.contains(root));
    if !is_bound && !out.iter().any(|n| n == name) {
        out.push(name.to_string());
    }
}

fn walk_block(
    b: &Block,
    bound: &mut Vec<std::collections::HashSet<String>>,
    out: &mut Vec<String>,
    fields: bool,
) {
    bound.push(Default::default());
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Let { name, init, .. } => {
                walk_expr(init, bound, out, fields);
                bound.last_mut().unwrap().insert(name.clone());
            }
            StmtKind::Assign { target, value } => {
                walk_expr(target, bound, out, fields);
                walk_expr(value, bound, out, fields);
            }
            StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) => walk_expr(e, bound, out, fields),
            StmtKind::Return(v) => {
                if let Some(e) = v {
                    walk_expr(e, bound, out, fields);
                }
            }
            StmtKind::If { cond, then_block, else_block } => {
                walk_expr(cond, bound, out, fields);
                walk_block(then_block, bound, out, fields);
                if let Some(eb) = else_block {
                    walk_block(eb, bound, out, fields);
                }
            }
            StmtKind::While { cond, invariants, body, .. } => {
                walk_expr(cond, bound, out, fields);
                for inv in invariants {
                    walk_expr(inv, bound, out, fields);
                }
                walk_block(body, bound, out, fields);
            }
            StmtKind::Block(inner) => walk_block(inner, bound, out, fields),
            StmtKind::Match { scrutinee, arms } => {
                walk_expr(scrutinee, bound, out, fields);
                for arm in arms {
                    bound.push(Default::default());
                    for name in arm.pattern.binding_names() {
                        bound.last_mut().unwrap().insert(name);
                    }
                    walk_block(&arm.body, bound, out, fields);
                    bound.pop();
                }
            }
            StmtKind::Break | StmtKind::Continue => {}
        }
    }
    bound.pop();
}

fn walk_expr(
    e: &Expr,
    bound: &mut Vec<std::collections::HashSet<String>>,
    out: &mut Vec<String>,
    fields: bool,
) {
    match &e.kind {
        ExprKind::Var(n) => mention(bound, out, n),
        ExprKind::Call(name, args) => {
            // The callee may be a variable that holds a function.
            mention(bound, out, name);
            for a in args {
                walk_expr(a, bound, out, fields);
            }
        }
        ExprKind::ArrayLit(args) => {
            for a in args {
                walk_expr(a, bound, out, fields);
            }
        }
        ExprKind::GenericCall(_, _, args) => {
            for a in args {
                walk_expr(a, bound, out, fields);
            }
        }
        ExprKind::Unary(_, x)
        | ExprKind::Cast(x, _)
        | ExprKind::Check(x, _)
        | ExprKind::ArrayRepeat(x, _)
        | ExprKind::Try(x)
        | ExprKind::Borrow(x, _) => {
            walk_expr(x, bound, out, fields)
        }
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
            walk_expr(a, bound, out, fields);
            walk_expr(b, bound, out, fields);
        }
        ExprKind::Field(a, _) => match e.path() {
            Some(place) if fields => mention(bound, out, &place),
            _ => walk_expr(a, bound, out, fields),
        },
        ExprKind::TupleLit(items) => {
            for t in items {
                walk_expr(t, bound, out, fields);
            }
        }
        ExprKind::StructLit(_, _, fs) => {
            for (_, v) in fs {
                walk_expr(v, bound, out, fields);
            }
        }
        ExprKind::MethodCall(base, _, args) | ExprKind::GenericMethod(base, _, _, args) => {
            walk_expr(base, bound, out, fields);
            for a in args {
                walk_expr(a, bound, out, fields);
            }
        }
        ExprKind::CallValue(callee, args) => {
            walk_expr(callee, bound, out, fields);
            for a in args {
                walk_expr(a, bound, out, fields);
            }
        }
        ExprKind::Closure(cl) => {
            bound.push(cl.params.iter().map(|(n, _)| n.clone()).collect());
            // It keeps the whole variable.
            walk_block(&cl.body, bound, out, false);
            bound.pop();
        }
        ExprKind::Value(b) => walk_block(b, bound, out, fields),
        ExprKind::Int(_) | ExprKind::Big(_) | ExprKind::Float(_) | ExprKind::Str(_) | ExprKind::Bool(_) | ExprKind::Ui(_) => {}
    }
}

/// How a program writes the byte `n`: `b'a'`, `b'\n'`.
pub fn byte_text(n: u8) -> String {
    match n {
        0 => "b'\\0'".to_string(),
        _ if n.is_ascii() => format!("b'{}'", (n as char).escape_default()),
        _ => n.to_string(),
    }
}
