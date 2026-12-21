//! Abstract syntax tree for Krait.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Span {
    pub line: usize,
    pub col: usize,
}

impl Span {
    pub fn new(line: usize, col: usize) -> Self {
        Span { line, col }
    }
}

#[derive(Clone, Debug, PartialEq)]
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
            Type::String => write!(f, "String"),
            Type::Unit => write!(f, "()"),
            Type::Array(t, n) => write!(f, "[{}; {}]", t, n),
            Type::Named(n) => write!(f, "{}", n),
            Type::Param(n) => write!(f, "{}", n),
            Type::Ref(inner, m) => write!(f, "&{}{}", if *m { "mut " } else { "" }, inner),
            Type::App(n, args) => {
                let args: Vec<String> = args.iter().map(|t| t.to_string()).collect();
                write!(f, "{}<{}>", n, args.join(", "))
            }
            Type::IntLit => write!(f, "{{integer}}"),
            Type::Never => write!(f, "!"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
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
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Int(i64),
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
    ArrayLit(Vec<Expr>),
    ArrayRepeat(Box<Expr>, usize),
    Cast(Box<Expr>, Type),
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
    If {
        cond: Expr,
        then_block: Block,
        else_block: Option<Block>,
    },
    While {
        cond: Expr,
        body: Block,
    },
    Break,
    Continue,
    Block(Block),
    Match {
        scrutinee: Expr,
        arms: Vec<MatchArm>,
    },
}

#[derive(Clone, Debug)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Pattern {
    Wildcard,
    /// `Enum::Variant` or `Enum::Variant(a, b)`.
    Variant { enum_name: String, variant: String, bindings: Vec<String> },
}

#[derive(Clone, Debug)]
pub struct FnDecl {
    pub name: String,
    /// Type parameters with their trait bounds: `fn f<T: Show, U>`.
    pub type_params: Vec<(String, Vec<String>)>,
    pub params: Vec<(String, Type)>,
    pub ret: Type,
    pub requires: Vec<Expr>,
    pub ensures: Vec<Expr>,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct TraitMethodSig {
    pub name: String,
    pub params: Vec<(String, Type)>,
    pub ret: Type,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct TraitDecl {
    pub name: String,
    pub methods: Vec<TraitMethodSig>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct EnumDecl {
    pub name: String,
    pub variants: Vec<(String, Vec<Type>)>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct StructDecl {
    pub name: String,
    pub type_params: Vec<String>,
    pub fields: Vec<(String, Type)>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Item {
    Fn(FnDecl),
    Struct(StructDecl),
    Enum(EnumDecl),
    /// `impl Type { fn ... }` or `impl Trait for Type { fn ... }`
    Impl { trait_name: Option<String>, ty: Type, methods: Vec<FnDecl>, span: Span },
    /// `trait Name { fn m(&self) -> T; ... }`
    Trait(TraitDecl),
    /// `mod name;` - loads `name.kr` next to the current file.
    Mod { name: String, span: Span },
    /// `use a::b::c;` - imports the last segment.
    Use { path: Vec<String>, span: Span },
}

#[derive(Clone, Debug, Default)]
pub struct Program {
    pub items: Vec<Item>,
}
