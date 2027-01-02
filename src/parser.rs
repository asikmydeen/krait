//! Recursive-descent parser for Saanru.

use crate::ast::*;
use crate::lexer::{Tok, Token};

pub struct ParseError {
    pub span: Span,
    pub msg: String,
}

pub struct Parser {
    toks: Vec<Token>,
    pos: usize,
    pub errors: Vec<ParseError>,
    /// Type parameters in scope, innermost last.
    type_params: Vec<String>,
    /// Unique names for desugared bindings.
    desugar_counter: usize,
    /// `///` lines waiting for the next item or member.
    pending_docs: Vec<String>,
    /// `//!` lines of the module.
    module_docs: Vec<String>,
    /// What comes with the item that was just read: the other names of one `use`.
    more: Vec<Item>,
    /// Inside an `if`/`while`/`match`/`for` header: `Name {` is not a struct literal.
    no_struct_lit: bool,
    /// Statements written without a `;` before a closing `}`: allowed only as
    /// the value of a function body. The flag is false for `P => expr` arms,
    /// which are fine anywhere.
    tails: Vec<(Span, bool)>,
    /// Statements are the elements of a `ui { }`. Not in an expression, which has its own.
    in_ui: bool,
    /// Whether there was a `ui { }`.
    has_ui: bool,
}

type PResult<T> = Result<T, ParseError>;

impl Parser {
    pub fn new(toks: Vec<Token>) -> Self {
        Parser { toks, pos: 0, errors: Vec::new(), type_params: Vec::new(), desugar_counter: 0, pending_docs: Vec::new(), module_docs: Vec::new(), more: Vec::new(), no_struct_lit: false, tails: Vec::new(), in_ui: false, has_ui: false }
    }

    fn peek(&self) -> &Tok {
        &self.toks[self.pos.min(self.toks.len() - 1)].tok
    }

    fn peek_span(&self) -> Span {
        self.toks[self.pos.min(self.toks.len() - 1)].span
    }

    fn at(&self, t: &Tok) -> bool {
        self.peek() == t
    }

    fn bump(&mut self) -> Token {
        let t = self.toks[self.pos.min(self.toks.len() - 1)].clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn eat(&mut self, t: &Tok) -> bool {
        if self.at(t) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, t: Tok) -> PResult<Token> {
        if self.at(&t) {
            Ok(self.bump())
        } else {
            Err(ParseError {
                span: self.peek_span(),
                msg: format!("expected `{}`, found {}", t.text(), self.peek().describe()),
            })
        }
    }

    fn expect_ident(&mut self) -> PResult<(String, Span)> {
        let span = self.peek_span();
        match self.peek().clone() {
            Tok::Ident(s) if s == crate::lexer::STATIC => Err(ParseError { span, msg: "unexpected `'static`; leave out lifetimes".to_string() }),
            Tok::Ident(s) => {
                self.bump();
                Ok((s, span))
            }
            other => Err(ParseError {
                span,
                msg: format!("expected identifier, found {}", other.describe()),
            }),
        }
    }

    /// Consumes leading doc comments: `//!` lines join the module docs,
    /// `///` lines are returned for the next item or member.
    pub fn tokens(&self) -> &[Token] {
        &self.toks
    }

    fn take_docs(&mut self) -> Vec<String> {
        let mut docs = Vec::new();
        loop {
            match self.peek().clone() {
                Tok::Doc(t) => {
                    self.bump();
                    docs.push(t);
                }
                Tok::InnerDoc(t) => {
                    self.bump();
                    self.module_docs.push(t);
                }
                _ => break,
            }
        }
        docs
    }

    pub fn parse_program(&mut self) -> Result<Program, Vec<ParseError>> {
        let mut items = Vec::new();
        while !self.at(&Tok::Eof) {
            self.pending_docs = self.take_docs();
            if self.at(&Tok::Eof) {
                break;
            }
            match self.parse_item() {
                Ok(item) => {
                    items.push(item);
                    items.append(&mut self.more);
                }
                Err(e) => {
                    self.errors.push(e);
                    self.recover_item();
                }
            }
        }
        if self.errors.is_empty() {
            return Ok(Program { doc: self.module_docs.clone(), items, ui: self.has_ui, ..Program::default() });
        }
        let mut errors = std::mem::take(&mut self.errors);
        for e in errors.iter_mut().filter(|e| !e.msg.contains("; ")) {
            let at = self.toks.iter().position(|t| t.span == e.span);
            if let Some(hint) = at.and_then(|at| crate::suggest::syntax(&self.toks, at, &e.msg)) {
                e.msg = format!("{}; {}", e.msg, hint);
            }
        }
        Err(errors)
    }

    /// Skip tokens until a plausible item boundary so one error does not cascade.
    fn recover_item(&mut self) {
        while !self.at(&Tok::Eof) {
            let item = matches!(
                self.peek(),
                Tok::Fn | Tok::Struct | Tok::Enum | Tok::Impl | Tok::Trait | Tok::Const | Tok::Extern | Tok::Mod | Tok::Use
            );
            // A method is not an item, so `fn` only counts at the margin when
            // the error was inside an `impl`.
            if item && (self.peek_span().col == 1 || self.at(&Tok::Fn) || self.at(&Tok::Struct)) {
                return;
            }
            self.bump();
        }
    }

    fn parse_item(&mut self) -> PResult<Item> {
        match self.peek() {
            Tok::Fn => Ok(Item::Fn(self.parse_fn()?)),
            Tok::Ident(_) if self.at_async_fn() => Ok(Item::Fn(self.parse_fn()?)),
            Tok::Const => {
                let span = self.bump().span;
                let (name, _) = self.expect_ident()?;
                self.expect(Tok::Colon)?;
                let ty = self.parse_type()?;
                self.expect(Tok::Eq)?;
                let value = self.parse_expr()?;
                self.expect(Tok::Semi)?;
                Ok(Item::Const(ConstDecl {
                    name,
                    doc: std::mem::take(&mut self.pending_docs),
                    ty,
                    value,
                    span,
                }))
            }
            Tok::Extern => {
                let span = self.bump().span;
                if let Some(lang) = match self.peek() {
                    Tok::Ident(word) => Lang::of_word(word),
                    _ => None,
                } {
                    self.bump();
                    match self.peek().clone() {
                        Tok::Raw(code) => {
                            self.bump();
                            return Ok(Item::Foreign { lang, code, span });
                        }
                        Tok::Ident(n) if n == "type" && lang == Lang::Rust => return Ok(Item::Struct(self.parse_rust_type()?)),
                        Tok::Struct if lang == Lang::Rust => {
                            let span = self.bump().span;
                            return Ok(Item::Struct(self.parse_struct_after_keyword_at(false, true, span)?));
                        }
                        Tok::Enum if lang == Lang::Rust => return Ok(Item::Enum(self.parse_enum(true)?)),
                        _ => return Ok(Item::Fn(self.parse_any_fn(None, Some(lang))?)),
                    }
                }
                match self.peek() {
                    Tok::Struct => Ok(Item::Struct(self.parse_struct_after_keyword(true)?)),
                    Tok::Fn => Ok(Item::Fn(self.parse_extern_fn()?)),
                    Tok::Ident(n) if n == "type" => Ok(Item::Struct(self.parse_extern_type()?)),
                    other => Err(ParseError {
                        span: self.peek_span(),
                        msg: format!("expected `fn`, `struct` or `type` after `extern`, found {}", other.describe()),
                    }),
                }
            }
            Tok::Struct => Ok(Item::Struct(self.parse_struct()?)),
            Tok::Enum => Ok(Item::Enum(self.parse_enum(false)?)),
            Tok::Impl => self.parse_impl(),
            Tok::Trait => self.parse_trait(),
            Tok::Mod => {
                let span = self.bump().span;
                let (name, _) = self.expect_ident()?;
                self.expect(Tok::Semi)?;
                Ok(Item::Mod { name, span })
            }
            Tok::Use => {
                let span = self.bump().span;
                let mut all = Vec::new();
                self.parse_use(Vec::new(), span, None, &mut all)?;
                self.expect(Tok::Semi)?;
                let mut all = all.into_iter();
                let first = all.next().ok_or(ParseError { span, msg: "the braces are empty; name what is used".to_string() })?;
                self.more.extend(all);
                Ok(first)
            }
            other => Err(ParseError {
                span: self.peek_span(),
                msg: format!("expected `fn`, `struct`, `mod` or `use`, found {}", other.describe()),
            }),
        }
    }

    /// What `use` names behind `path`: `a::b`, `a::b as c`, or `a::{b, c::d, self}`.
    fn parse_use(&mut self, mut path: Vec<String>, mut span: Span, mut group: Option<Span>, all: &mut Vec<Item>) -> PResult<()> {
        loop {
            if self.at(&Tok::LBrace) && !path.is_empty() {
                let open = self.bump().span;
                group = group.or(Some(open));
                while !self.at(&Tok::RBrace) {
                    let at = self.peek_span();
                    self.parse_use(path.clone(), at, group, all)?;
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(Tok::RBrace)?;
                return Ok(());
            }
            if self.at(&Tok::Star) {
                let msg = format!("a path ends in one name; write `use {}::{{A, B}};`", written_path(&path));
                return Err(ParseError { span: self.peek_span(), msg });
            }
            if group.is_some() && matches!(self.peek(), Tok::Ident(n) if n == "self") && !matches!(self.toks.get(self.pos + 1).map(|t| &t.tok), Some(Tok::ColonColon)) {
                self.bump();
                break;
            }
            if group.is_some() {
                span = self.peek_span();
            }
            path.push(if path.is_empty() { self.expect_ident()?.0 } else { self.path_part()? });
            if !self.eat(&Tok::ColonColon) {
                break;
            }
        }
        let alias = if self.eat(&Tok::As) { Some(self.expect_ident()?.0) } else { None };
        let own = path.last().is_some_and(|n| n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        if alias.is_none() && !own {
            let msg = format!("this needs a name to use it by; write `use {} as NAME;`", written_path(&path));
            return Err(ParseError { span, msg });
        }
        all.push(Item::Use { path, alias, span, group });
        Ok(())
    }

    fn parse_path(&mut self) -> PResult<Vec<String>> {
        let mut path = vec![self.expect_ident()?.0];
        while self.eat(&Tok::ColonColon) {
            if self.at(&Tok::Lt) {
                return Err(self.turbofish());
            }
            if self.at(&Tok::LBrace) || self.at(&Tok::Star) {
                let msg = format!("a path ends in one name; write `{}::NAME`", path.join("::"));
                return Err(ParseError { span: self.peek_span(), msg });
            }
            path.push(self.expect_ident()?.0);
        }
        Ok(path)
    }

    fn turbofish(&self) -> ParseError {
        let msg = "type arguments follow the name of a function without `::`; write `f<i64>(x)`, or give the result a type with `let`";
        ParseError { span: self.peek_span(), msg: msg.to_string() }
    }

    /// `<K, V = i64>` after the name of a struct or enum: the names, and the types given
    /// for the last of them.
    fn parse_type_params(&mut self) -> PResult<(Vec<String>, Vec<Type>)> {
        let (mut names, mut defaults) = (Vec::new(), Vec::new());
        if !self.eat(&Tok::Lt) {
            return Ok((names, defaults));
        }
        while !self.at(&Tok::Gt) && !self.at(&Tok::Eof) {
            let (name, span) = self.expect_ident()?;
            if self.eat(&Tok::Eq) {
                defaults.push(self.parse_type()?);
            } else if !defaults.is_empty() {
                return Err(ParseError { span, msg: format!("`{}` needs a default as well, because one before it has one", name) });
            }
            names.push(name);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::Gt)?;
        Ok((names, defaults))
    }

    fn parse_struct(&mut self) -> PResult<StructDecl> {
        let span = self.expect(Tok::Struct)?.span;
        self.parse_struct_after_keyword_at(false, false, span)
    }

    fn parse_struct_after_keyword(&mut self, is_extern: bool) -> PResult<StructDecl> {
        let span = self.expect(Tok::Struct)?.span;
        self.parse_struct_after_keyword_at(is_extern, false, span)
    }

    fn parse_struct_after_keyword_at(&mut self, is_extern: bool, is_rust: bool, span: Span) -> PResult<StructDecl> {
        let (name, _) = self.expect_ident()?;
        let rust = if is_rust { Some(self.parse_rust_name(&name)?) } else { None };
        let (type_params, defaults) = self.parse_type_params()?;
        let outer = std::mem::replace(&mut self.type_params, type_params.clone());
        self.expect(Tok::LBrace)?;
        let mut fields = Vec::new();
        while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
            let _member_docs = self.take_docs();
            if self.at(&Tok::RBrace) {
                break;
            }
            let (fname, _) = self.expect_ident()?;
            self.expect(Tok::Colon)?;
            let ty = self.parse_type()?;
            fields.push((fname, ty));
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RBrace)?;
        self.type_params = outer;
        Ok(StructDecl { name, doc: std::mem::take(&mut self.pending_docs), is_extern, opaque: None, rust, type_params, defaults, fields, span })
    }

    /// `extern type Name { clone: f, drop: g }`, where `f` and `g` are functions of C.
    fn parse_extern_type(&mut self) -> PResult<StructDecl> {
        let span = self.bump().span;
        let (name, _) = self.expect_ident()?;
        self.expect(Tok::LBrace)?;
        let (mut clone, mut drop) = (None, None);
        while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
            let (what, at) = self.expect_ident()?;
            self.expect(Tok::Colon)?;
            let (function, _) = self.expect_ident()?;
            if (what == "clone" && clone.is_some()) || (what == "drop" && drop.is_some()) {
                return Err(ParseError { span: at, msg: format!("duplicate `{}`; an `extern type` has one", what) });
            }
            match what.as_str() {
                "clone" => clone = Some(function),
                "drop" => drop = Some(function),
                _ => return Err(ParseError { span: at, msg: format!("expected `clone` or `drop`, found `{}`", what) }),
            }
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RBrace)?;
        let Some(drop) = drop else {
            let msg = format!("`extern type {}` needs the C function that frees it; write `extern type {} {{ drop: NAME }}`, or use `Ptr` for what nobody has to free", name, name);
            return Err(ParseError { span, msg });
        };
        Ok(StructDecl {
            name,
            doc: std::mem::take(&mut self.pending_docs),
            is_extern: false,
            opaque: Some(Opaque { clone, drop, rust: None }),
            rust: None,
            type_params: Vec::new(),
            defaults: Vec::new(),
            fields: Vec::new(),
            span,
        })
    }

    /// `type Name = regex::Regex;` after `extern rust`: a type that only Rust knows.
    fn parse_rust_type(&mut self) -> PResult<StructDecl> {
        let span = self.bump().span;
        let (name, _) = self.expect_ident()?;
        self.expect(Tok::Eq)?;
        let rust = self.parse_rust_text(&Tok::Semi)?;
        self.expect(Tok::Semi)?;
        Ok(StructDecl {
            name,
            doc: std::mem::take(&mut self.pending_docs),
            is_extern: false,
            opaque: Some(Opaque { clone: None, drop: format!("saanru_rust_drop_{}", crate::codegen_c::mangle(&rust)), rust: Some(rust) }),
            rust: None,
            type_params: Vec::new(),
            defaults: Vec::new(),
            fields: Vec::new(),
            span,
        })
    }

    /// `= semver::Op` behind the name of a struct or enum: the one that Rust has.
    fn parse_rust_name(&mut self, name: &str) -> PResult<String> {
        if !self.at(&Tok::Eq) {
            let msg = format!("expected what `{name}` is in Rust, such as `= semver::Op`, found {}", self.peek().describe());
            return Err(ParseError { span: self.peek_span(), msg });
        }
        self.bump();
        self.parse_rust_text(&Tok::LBrace)
    }

    /// A path or type of Rust up to `end`, as rustfmt writes it.
    fn parse_rust_text(&mut self, end: &Tok) -> PResult<String> {
        let (mut text, mut open) = (String::new(), 0);
        while !(self.at(&Tok::Eof) || open == 0 && self.at(end)) {
            let t = self.bump();
            match t.tok {
                Tok::LParen | Tok::LBracket => open += 1,
                Tok::RParen | Tok::RBracket => open -= 1,
                _ => {}
            }
            let word = match &t.tok {
                Tok::Ident(n) => n.clone(),
                Tok::Int(n) => n.to_string(),
                tok => tok.text().to_string(),
            };
            let spaced = matches!(word.as_str(), "+" | "->" | "=" | "as");
            if spaced || text.ends_with(|c: char| c.is_alphanumeric() || c == '_') && word.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
                text.truncate(text.trim_end().len());
                text.push(' ');
            }
            text.push_str(&word);
            if spaced || matches!(t.tok, Tok::Comma | Tok::Semi) {
                text.push(' ');
            }
        }
        if text.is_empty() {
            return Err(ParseError { span: self.peek_span(), msg: "expected what this is in Rust, such as `regex::Regex`".to_string() });
        }
        Ok(text.trim_end().to_string())
    }

    fn parse_trait(&mut self) -> PResult<Item> {
        let span = self.expect(Tok::Trait)?.span;
        let (name, _) = self.expect_ident()?;
        self.expect(Tok::LBrace)?;
        let mut methods = Vec::new();
        while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
            let _member_docs = self.take_docs();
            if self.at(&Tok::RBrace) {
                break;
            }
            let mspan = self.expect(Tok::Fn)?.span;
            let (mname, _) = self.expect_ident()?;
            // `Self` is a type parameter inside a trait declaration.
            self.type_params.push("Self".to_string());
            let parsed = (|p: &mut Parser| -> PResult<(Vec<(String, Type)>, Type, Option<Block>)> {
                p.expect(Tok::LParen)?;
                let mut params = Vec::new();
                while !p.at(&Tok::RParen) && !p.at(&Tok::Eof) {
                    params.push(p.parse_param(&Some(Type::Param("Self".to_string())))?);
                    if !p.eat(&Tok::Comma) {
                        break;
                    }
                }
                p.expect(Tok::RParen)?;
                let ret = if p.eat(&Tok::Arrow) { p.parse_type()? } else { Type::Unit };
                let default = if p.at(&Tok::LBrace) {
                    Some(p.parse_body(&ret)?)
                } else {
                    p.expect(Tok::Semi)?;
                    None
                };
                Ok((params, ret, default))
            })(self);
            self.type_params.pop();
            let (params, ret, default) = parsed?;
            methods.push(TraitMethodSig { name: mname, params, ret, default, span: mspan });
        }
        self.expect(Tok::RBrace)?;
        Ok(Item::Trait(TraitDecl { name, doc: std::mem::take(&mut self.pending_docs), methods, span }))
    }
    fn parse_impl(&mut self) -> PResult<Item> {
        let span = self.expect(Tok::Impl)?.span;
        let mut outer = Vec::new();
        let mut impl_params: Vec<String> = Vec::new();
        if self.eat(&Tok::Lt) {
            let mut params = Vec::new();
            while !self.at(&Tok::Gt) && !self.at(&Tok::Eof) {
                let (tp, _) = self.expect_ident()?;
                params.push(tp);
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            self.expect(Tok::Gt)?;
            impl_params = params.clone();
            outer = std::mem::replace(&mut self.type_params, params);
        }
        let first = self.parse_type()?;
        let (trait_name, ty) = if self.eat(&Tok::For) {
            let tname = first.to_string();
            (Some(tname), self.parse_type()?)
        } else {
            (None, first)
        };
        self.expect(Tok::LBrace)?;
        let mut methods = Vec::new();
        while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
            self.pending_docs = self.take_docs();
            if self.at(&Tok::RBrace) {
                break;
            }
            // `extern python fn` and the like.
            let lang = match (self.peek(), self.toks.get(self.pos + 1).map(|t| &t.tok)) {
                (Tok::Extern, Some(Tok::Ident(word))) => Lang::of_word(word),
                _ => None,
            };
            if lang.is_some() {
                self.bump();
                self.bump();
            }
            if !self.at(&Tok::Fn) && !self.at_async_fn() {
                return Err(ParseError {
                    span: self.peek_span(),
                    msg: format!("expected `fn` in impl block, found {}", self.peek().describe()),
                });
            }
            let col = self.peek_span().col;
            match self.parse_any_fn(Some(ty.clone()), lang) {
                Ok(f) => methods.push(f),
                Err(e) => {
                    // Go on with the next method, so one error stays one.
                    self.errors.push(e);
                    while !self.at(&Tok::Eof) {
                        let here = self.peek_span().col;
                        if here == col && self.at(&Tok::Fn) || here == span.col && self.at(&Tok::RBrace) {
                            break;
                        }
                        if here == 1 && matches!(self.peek(), Tok::Fn | Tok::Struct | Tok::Enum | Tok::Impl | Tok::Trait | Tok::Const | Tok::Extern | Tok::Mod | Tok::Use) {
                            self.type_params = outer;
                            return Ok(Item::Impl { trait_name, ty, methods, type_params: impl_params, span });
                        }
                        self.bump();
                    }
                    if self.at(&Tok::Eof) {
                        self.type_params = outer;
                        return Ok(Item::Impl { trait_name, ty, methods, type_params: impl_params, span });
                    }
                }
            }
        }
        self.expect(Tok::RBrace)?;
        self.type_params = outer;
        Ok(Item::Impl { trait_name, ty, methods, type_params: impl_params, span })
    }

    fn parse_enum(&mut self, is_rust: bool) -> PResult<EnumDecl> {
        let span = self.expect(Tok::Enum)?.span;
        let (name, _) = self.expect_ident()?;
        let rust = if is_rust { Some(self.parse_rust_name(&name)?) } else { None };
        let (type_params, defaults) = self.parse_type_params()?;
        let outer = std::mem::replace(&mut self.type_params, type_params.clone());
        self.expect(Tok::LBrace)?;
        let mut variants = Vec::new();
        while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
            let _member_docs = self.take_docs();
            if self.at(&Tok::RBrace) {
                break;
            }
            let (vname, _) = self.expect_ident()?;
            let mut payload = Vec::new();
            if self.eat(&Tok::LParen) {
                while !self.at(&Tok::RParen) && !self.at(&Tok::Eof) {
                    payload.push(self.parse_type()?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(Tok::RParen)?;
            }
            variants.push((vname, payload));
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RBrace)?;
        self.type_params = outer;
        Ok(EnumDecl { name, doc: std::mem::take(&mut self.pending_docs), rust, type_params, defaults, variants, span })
    }

    fn parse_fn(&mut self) -> PResult<FnDecl> {
        self.parse_any_fn(None, None)
    }

    /// `extern fn name(params) -> ret;`, a function of C.
    fn parse_extern_fn(&mut self) -> PResult<FnDecl> {
        let span = self.expect(Tok::Fn)?.span;
        let (name, _) = self.expect_ident()?;
        self.expect(Tok::LParen)?;
        let mut params = Vec::new();
        while !self.at(&Tok::RParen) && !self.at(&Tok::Eof) {
            params.push(self.parse_param(&None)?);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen)?;
        let ret = if self.eat(&Tok::Arrow) { self.parse_type()? } else { Type::Unit };
        self.expect(Tok::Semi)?;
        Ok(FnDecl {
            name: name.clone(),
            doc: std::mem::take(&mut self.pending_docs),
            c_symbol: Some(name),
            foreign: None,
            is_extern: true,
            is_async: false,
            type_params: Vec::new(),
            params,
            ret,
            refined_params: Vec::new(),
            refined_result: false,
            requires: Vec::new(),
            ensures: Vec::new(),
            decreases: Vec::new(),
            body: Block { stmts: Vec::new(), span },
            span,
        })
    }

    /// `= numpy.mean;`, or its code in braces, after `extern python fn name(params) -> ret`.
    fn parse_foreign_source(&mut self, lang: Lang) -> PResult<Source> {
        match self.peek().clone() {
            Tok::Raw(text) => Ok(Source::Code { text, at: self.bump().span }),
            Tok::Eq if lang == Lang::Rust => {
                let span = self.bump().span;
                let path = self.parse_rust_text(&Tok::Semi)?;
                self.expect(Tok::Semi)?;
                if !path.contains("::") {
                    return Err(ParseError { span, msg: format!("expected a path that begins with a crate, such as `libm::hypot`, found `{0}`; call what is in the program in braces: `{{ {0}(x) }}`", path) });
                }
                Ok(Source::Path(vec![path]))
            }
            Tok::Eq => {
                self.bump();
                let mut path = vec![self.path_part()?];
                while self.eat(&Tok::ColonColon) || self.eat(&Tok::Dot) {
                    path.push(self.path_part()?);
                }
                self.expect(Tok::Semi)?;
                Ok(Source::Path(path))
            }
            other => {
                let example = match lang {
                    Lang::Python => "= numpy.mean;",
                    Lang::Js => "= npm::lodash.camelCase;",
                    Lang::Rust => "= libm::hypot;",
                };
                let msg = format!("expected where {} has the function, such as `{}`, or its code in `{{ }}`, found {}", lang.name(), example, other.describe());
                Err(ParseError { span: self.peek_span(), msg })
            }
        }
    }

    /// A name in a path, or one in quotes: `npm::"@scope/name"`.
    fn path_part(&mut self) -> PResult<String> {
        match self.peek().clone() {
            Tok::Str(s) => {
                self.bump();
                Ok(s)
            }
            _ => Ok(self.expect_ident()?.0),
        }
    }

    /// Parses a function, allowing `self`, `&self` and `&mut self` as the
    /// first parameter when `self_ty` is given (inside an impl block). One that another
    /// language has comes after `extern python`; the loader gives it its body.
    fn parse_any_fn(&mut self, self_ty: Option<Type>, lang: Option<Lang>) -> PResult<FnDecl> {
        let is_async = self.at_async_fn();
        if is_async {
            self.bump();
        }
        let span = self.expect(Tok::Fn)?.span;
        let (name, _) = self.expect_ident()?;
        let mut type_params: Vec<(String, Vec<String>)> = Vec::new();
        if self.eat(&Tok::Lt) {
            while !self.at(&Tok::Gt) && !self.at(&Tok::Eof) {
                let (tp, _) = self.expect_ident()?;
                if type_params.iter().any(|(n, _)| *n == tp) {
                    return Err(ParseError { span, msg: format!("duplicate type parameter `{}`", tp) });
                }
                let mut bounds = Vec::new();
                if self.eat(&Tok::Colon) {
                    loop {
                        bounds.push(self.parse_path()?.join("::"));
                        if !self.eat(&Tok::Plus) {
                            break;
                        }
                    }
                }
                type_params.push((tp, bounds));
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            self.expect(Tok::Gt)?;
        }
        // A function's own parameters extend the enclosing scope (an impl
        // block's parameters stay visible inside its methods).
        let mut names: Vec<String> = self.type_params.clone();
        names.extend(type_params.iter().map(|(n, _)| n.clone()));
        let outer = std::mem::replace(&mut self.type_params, names);
        self.expect(Tok::LParen)?;
        let mut params = Vec::new();
        let mut requires = Vec::new();
        let mut refined_params = Vec::new();
        while !self.at(&Tok::RParen) && !self.at(&Tok::Eof) {
            params.push(self.parse_param(&self_ty)?);
            if matches!(self.peek(), Tok::Ident(n) if n == "where") {
                self.bump();
                refined_params.push(params.len() - 1);
                requires.push(self.parse_condition()?);
            }
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen)?;
        let ret = if self.eat(&Tok::Arrow) { self.parse_type()? } else { Type::Unit };
        let mut ensures = Vec::new();
        let refined_result = matches!(self.peek(), Tok::Ident(n) if n == "where");
        if refined_result {
            self.bump();
            ensures.push(self.parse_condition()?);
        }
        if (!refined_params.is_empty() || refined_result) && (self_ty.is_some() || !type_params.is_empty()) {
            return Err(ParseError { span, msg: "refinements require a concrete free function".into() });
        }
        let mut decreases = Vec::new();
        let mut borrows = None;
        loop {
            if lang == Some(Lang::Rust) && borrows.is_none() && matches!(self.peek(), Tok::Ident(n) if n == "borrows") {
                self.bump();
                borrows = Some(self.parse_borrows(&params)?);
            } else if self.eat(&Tok::Requires) {
                requires.push(self.parse_condition()?);
            } else if self.eat(&Tok::Ensures) {
                ensures.push(self.parse_condition()?);
            } else if decreases.is_empty() && matches!(self.peek(), Tok::Ident(n) if n == "decreases") {
                decreases = self.parse_decreases()?;
            } else {
                break;
            }
        }
        let foreign = match lang {
            Some(lang) => Some(Foreign { lang, source: self.parse_foreign_source(lang)?, borrows, types: Vec::new() }),
            None => None,
        };
        let mut body = if foreign.is_some() { Block { stmts: Vec::new(), span } } else { self.parse_body(&ret)? };
        self.type_params = outer;
        // `main` waits for nobody, so there it says nothing.
        let is_async = is_async && name != "main";
        let mut ret = ret;
        if is_async {
            if let Some((p, _)) = params.iter().find(|(_, t)| matches!(t, Type::Ref(..))) {
                let instead = if lang == Some(Lang::Rust) { "leave out `async`, and the call waits while other tasks go on" } else { "take the value itself" };
                let msg = format!("the task of an `async fn` can outlive its caller, so `{}` cannot be a reference; {}", p, instead);
                return Err(ParseError { span, msg });
            }
            if !requires.is_empty() || !ensures.is_empty() || !decreases.is_empty() {
                return Err(ParseError { span, msg: "an `async fn` cannot have contracts; put them on a function that it calls".to_string() });
            }
            if foreign.is_none() {
                body = async_body(&params, &ret, body);
                ret = Type::App(TASK.to_string(), vec![ret]);
            }
        }
        Ok(FnDecl {
            name,
            doc: std::mem::take(&mut self.pending_docs),
            c_symbol: None,
            foreign,
            is_extern: false,
            is_async,
            type_params,
            params,
            ret,
            refined_params,
            refined_result,
            requires,
            ensures,
            decreases,
            body,
            span,
        })
    }

    /// `{ self, text }`: some of the parameters.
    fn parse_borrows(&mut self, params: &[(String, Type)]) -> PResult<Vec<String>> {
        self.expect(Tok::LBrace)?;
        let mut names = Vec::new();
        while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
            let (name, span) = self.expect_ident()?;
            if !params.iter().any(|(n, _)| *n == name) {
                return Err(ParseError { span, msg: format!("`borrows` names parameters, and `{name}` is none") });
            }
            names.push(name);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RBrace)?;
        Ok(names)
    }

    fn at_async_fn(&self) -> bool {
        matches!(self.peek(), Tok::Ident(n) if n == "async") && matches!(self.toks.get(self.pos + 1).map(|t| &t.tok), Some(Tok::Fn))
    }

    /// Whether `async { ... }` or `async -> T { ... }` starts here. `async move` is Rust's
    /// way to say what a closure does here anyway.
    fn at_async_block(&self) -> bool {
        let next = |n: usize| self.toks.get(self.pos + n).map(|t| &t.tok);
        let after = if matches!(next(1), Some(Tok::Ident(n)) if n == "move") { 2 } else { 1 };
        matches!(self.peek(), Tok::Ident(n) if n == "async") && matches!(next(after), Some(Tok::LBrace | Tok::Arrow))
    }

    fn parse_async_block(&mut self) -> PResult<Expr> {
        let span = self.bump().span;
        if matches!(self.peek(), Tok::Ident(_)) {
            self.bump();
        }
        let ret = if self.eat(&Tok::Arrow) { self.parse_type()? } else { FOUND_LATER };
        let body = self.parse_body(&ret)?;
        Ok(start_task(ret, body, span))
    }

    fn parse_param(&mut self, self_ty: &Option<Type>) -> PResult<(String, Type)> {
        if let Some(st) = self_ty {
            if self.at(&Tok::Amp) {
                self.bump();
                let m = self.eat(&Tok::Mut);
                let (n, span) = self.expect_ident()?;
                if n != "self" {
                    return Err(ParseError { span, msg: "expected `self` after `&`".to_string() });
                }
                return Ok(("self".to_string(), Type::Ref(Box::new(st.clone()), m)));
            }
            if let Tok::Ident(n) = self.peek().clone() {
                if n == "self" {
                    self.bump();
                    if self.eat(&Tok::Colon) {
                        let t = self.parse_type()?;
                        return Ok(("self".to_string(), t));
                    }
                    return Ok(("self".to_string(), st.clone()));
                }
            }
        }
        let (name, _) = self.expect_ident()?;
        self.expect(Tok::Colon)?;
        let ty = self.parse_type()?;
        Ok((name, ty))
    }

    fn parse_type(&mut self) -> PResult<Type> {
        let span = self.peek_span();
        if self.eat(&Tok::Amp) {
            let mutable = self.eat(&Tok::Mut);
            let inner = self.parse_type()?;
            return Ok(Type::Ref(Box::new(inner), mutable));
        }
        if self.at(&Tok::LParen) {
            self.bump();
            if self.eat(&Tok::RParen) {
                return Ok(Type::Unit);
            }
            let mut items = vec![self.parse_type()?];
            while self.eat(&Tok::Comma) {
                if self.at(&Tok::RParen) {
                    break;
                }
                items.push(self.parse_type()?);
            }
            self.expect(Tok::RParen)?;
            return Ok(if items.len() == 1 { items.pop().unwrap() } else { Type::Tuple(items) });
        }
        if self.at(&Tok::Fn) {
            self.bump();
            self.expect(Tok::LParen)?;
            let mut params = Vec::new();
            while !self.at(&Tok::RParen) && !self.at(&Tok::Eof) {
                params.push(self.parse_type()?);
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            self.expect(Tok::RParen)?;
            let ret = if self.eat(&Tok::Arrow) { self.parse_type()? } else { Type::Unit };
            return Ok(Type::Fn(params, Box::new(ret)));
        }
        // `dyn Trait`
        if let Tok::Ident(n) = self.peek().clone() {
            if n == "dyn" && !self.type_params.contains(&n) {
                self.bump();
                let path = self.parse_path()?;
                return Ok(Type::Dyn(path.join("::")));
            }
        }
        let t = match self.peek().clone() {
            Tok::Ident(_) => {
                let path = self.parse_path()?;
                let s = path.join("::");
                if path.len() == 1 && self.type_params.contains(&s) {
                    return Ok(Type::Param(s));
                }
                if self.at(&Tok::Lt) {
                    let args = match self.try_parse_type_args() {
                        Some(a) => a,
                        None => {
                            return Err(ParseError { span, msg: "malformed type arguments".to_string() })
                        }
                    };
                    return Ok(Type::App(s, args));
                }
                match s.as_str() {
                    "i8" => Type::I8,
                    "i16" => Type::I16,
                    "i32" => Type::I32,
                    "i64" => Type::I64,
                    "u8" => Type::U8,
                    "u16" => Type::U16,
                    "u32" => Type::U32,
                    "u64" => Type::U64,
                    "f32" => Type::F32,
                    "f64" => Type::F64,
                    "bool" => Type::Bool,
                    "str" => Type::Str,
                    "String" => Type::String,
                    "CStr" => Type::CStr,
                    "Ptr" => Type::Ptr,
                    "Thread" => Type::Thread,
                    _ => Type::Named(s),
                }
            }
            Tok::LBracket => {
                self.bump();
                let elem = self.parse_type()?;
                self.expect(Tok::Semi)?;
                let n = match self.bump().tok {
                    Tok::Int(n) if (0..=usize::MAX as i128).contains(&n) => n as usize,
                    other => {
                        return Err(ParseError {
                            span,
                            msg: format!("expected array length, found {}", other.describe()),
                        })
                    }
                };
                self.expect(Tok::RBracket)?;
                Type::Array(Box::new(elem), n)
            }
            other => {
                return Err(ParseError {
                    span,
                    msg: format!("expected type, found {}", other.describe()),
                })
            }
        };
        Ok(t)
    }

    fn parse_pattern(&mut self) -> PResult<Pattern> {
        let first = self.parse_single_pattern()?;
        if !self.at(&Tok::PipePipe) && !self.at(&Tok::Pipe) {
            return Ok(first);
        }
        let mut alts = vec![first];
        while self.eat(&Tok::Pipe) {
            alts.push(self.parse_single_pattern()?);
        }
        Ok(Pattern::Or(alts))
    }

    /// `if c` behind the pattern of an arm.
    fn parse_guard(&mut self) -> PResult<Option<Stmt>> {
        let span = self.peek_span();
        if !self.eat(&Tok::If) {
            return Ok(None);
        }
        let e = self.parse_expr()?;
        if let Some(t) = e.find_try() {
            return Err(ParseError { span: t.span, msg: "`?` returns from the function, so a guard cannot use it; use it in the arm, or before the `match`".to_string() });
        }
        if let Some(b) = e.values().first() {
            return Err(ParseError { span: b.span, msg: "a guard cannot contain statements; use a function that returns the value".to_string() });
        }
        Ok(Some(Stmt { kind: StmtKind::Guard(e), span }))
    }

    fn parse_single_pattern(&mut self) -> PResult<Pattern> {
        let span = self.peek_span();
        if let Some(e) = self.parse_literal_pattern()? {
            return self.parse_range(Some(e), span);
        }
        match self.peek().clone() {
            Tok::DotDot | Tok::DotDotEq => return self.parse_range(None, span),
            Tok::LParen => return self.parse_group(),
            Tok::Float(x) => return Err(ParseError { span, msg: format!("a float cannot be a pattern; write `x if x == {:?}`", x) }),
            Tok::Ident(n) if n == "_" => {
                self.bump();
                return Ok(Pattern::Wildcard);
            }
            _ => {}
        }
        let path = self.parse_path()?;
        if self.at(&Tok::LBrace) && path.last().is_some_and(|n| n.starts_with(char::is_uppercase)) {
            return self.parse_struct_pattern(path.join("::"));
        }
        let Some((variant, of)) = path.split_last().filter(|(_, of)| !of.is_empty()) else { return self.parse_name(&path[0], span) };
        let parts = if self.eat(&Tok::LParen) { self.parse_parts()?.0 } else { Vec::new() };
        Ok(Pattern::Variant { enum_name: of.join("::"), variant: variant.clone(), parts })
    }

    /// The patterns up to the `)`, and whether there is a comma behind the last one.
    fn parse_parts(&mut self) -> PResult<(Vec<Pattern>, bool)> {
        let (mut parts, mut comma) = (Vec::new(), false);
        while !self.at(&Tok::RParen) && !self.at(&Tok::Eof) {
            if self.at(&Tok::DotDot) && matches!(self.toks.get(self.pos + 1).map(|t| &t.tok), Some(Tok::RParen | Tok::Comma)) {
                return Err(ParseError { span: self.peek_span(), msg: "unexpected `..`; it stands for the fields of a struct, so write `_` for each part here".to_string() });
            }
            parts.push(self.parse_pattern()?);
            comma = self.eat(&Tok::Comma);
            if !comma {
                break;
            }
        }
        self.expect(Tok::RParen)?;
        Ok((parts, comma))
    }

    /// `{ x, y: 0, .. }` behind the name of a struct.
    fn parse_struct_pattern(&mut self, name: String) -> PResult<Pattern> {
        self.expect(Tok::LBrace)?;
        let (mut fields, mut rest) = (Vec::new(), false);
        while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
            rest = self.eat(&Tok::DotDot);
            if rest {
                break;
            }
            let (field, span) = self.expect_ident()?;
            if fields.iter().any(|(f, _)| *f == field) {
                return Err(ParseError { span, msg: format!("duplicate field `{}` in this pattern", field) });
            }
            let p = if self.eat(&Tok::Colon) { self.parse_pattern()? } else { Pattern::Name(field.clone(), None) };
            fields.push((field, p));
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RBrace)?;
        Ok(Pattern::Struct { name, fields, rest })
    }

    /// A literal that a pattern can be, or the end of a range.
    fn parse_literal_pattern(&mut self) -> PResult<Option<Expr>> {
        let span = self.peek_span();
        match self.peek().clone() {
            Tok::Byte(n) => {
                self.bump();
                Ok(Some(Expr { kind: ExprKind::Int(n.into()), span }))
            }
            Tok::Int(_) | Tok::Str(_) | Tok::True | Tok::False | Tok::Minus => {
                let e = self.parse_unary()?;
                if !matches!(e.kind, ExprKind::Int(_) | ExprKind::Big(_) | ExprKind::Str(_) | ExprKind::Bool(_) | ExprKind::Unary(UnOp::Neg, _)) {
                    return Err(ParseError { span, msg: "unsupported literal pattern".to_string() });
                }
                Ok(Some(e))
            }
            _ => Ok(None),
        }
    }

    /// `1..=5` and the like behind their first number, or that number alone.
    fn parse_range(&mut self, low: Option<Expr>, span: Span) -> PResult<Pattern> {
        let inclusive = match self.peek() {
            Tok::DotDotEq => true,
            Tok::DotDot => false,
            _ => return low.map(Pattern::Lit).ok_or_else(|| ParseError { span, msg: "expected a pattern".to_string() }),
        };
        self.bump();
        let high = self.parse_literal_pattern()?;
        let error = |msg: String| Err(ParseError { span, msg });
        if low.iter().chain(&high).any(|e| whole(e).is_none()) {
            return error("a range in a pattern has whole numbers at its ends, or bytes such as `b'a'`".to_string());
        }
        if high.is_none() && (inclusive || low.is_none()) {
            return error(format!("expected a number behind `{}` in this pattern", if inclusive { "..=" } else { ".." }));
        }
        let range = Pattern::Range { low, high, inclusive };
        match range.numbers() {
            Some((Some(a), Some(b))) if a > b => error(format!("no number is in the range `{}`", range.text(&mut crate::check::expr_source))),
            _ => Ok(range),
        }
    }

    /// `(P, Q)`, or `(P)`, which keeps `n @ (1 | 2)` together.
    fn parse_group(&mut self) -> PResult<Pattern> {
        self.expect(Tok::LParen)?;
        let (mut parts, comma) = self.parse_parts()?;
        Ok(if parts.len() == 1 && !comma { parts.remove(0) } else { Pattern::Tuple(parts) })
    }

    /// `n`, or `n @ P`.
    fn parse_name(&mut self, name: &str, span: Span) -> PResult<Pattern> {
        // As a name it would take every value.
        if name.starts_with(char::is_uppercase) {
            let hint = match crate::suggest::elsewhere("fn", name).filter(|_| matches!(name, "Some" | "None" | "Ok" | "Err")) {
                Some(hint) => hint,
                None => format!("write `x if x == {0}` for a constant, or `Enum::{0}` for a variant", name),
            };
            return Err(ParseError { span, msg: format!("a pattern must be `_`, a name in small letters, a literal, a range or `Enum::Variant`; {}", hint) });
        }
        let inside = if self.eat(&Tok::At) { Some(Box::new(self.parse_single_pattern()?)) } else { None };
        Ok(Pattern::Name(name.to_string(), inside))
    }

    /// A function or closure body. Its last expression, written without `;`, is
    /// the returned value - also through the branches of a final `if`/`match`.
    fn parse_body(&mut self, ret: &Type) -> PResult<Block> {
        let outer = std::mem::take(&mut self.tails);
        let body = self.in_brackets(Self::parse_block);
        let mut tails = std::mem::replace(&mut self.tails, outer);
        let mut body = body?;
        return_tail(&mut body, *ret != Type::Unit, &mut tails);
        only_last(&tails)?;
        Ok(body)
    }

    fn parse_block(&mut self) -> PResult<Block> {
        let span = self.expect(Tok::LBrace)?.span;
        let mut stmts = Vec::new();
        while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
            let _ = self.take_docs();
            if self.at(&Tok::RBrace) {
                break;
            }
            // `let (a, b) = e;` expands to several statements in this scope.
            match self.at_let_pattern() {
                Some(tuple) => {
                    let span = self.bump().span;
                    let mutable = self.eat(&Tok::Mut);
                    stmts.extend(if tuple { self.parse_let_tuple(mutable, span)? } else { self.parse_let_pattern(mutable, span)? });
                }
                None => stmts.push(self.parse_stmt()?),
            }
        }
        self.expect(Tok::RBrace)?;
        Ok(Block { stmts, span })
    }

    /// The `;` after `return`, `break` or `continue`, optional before a `}`.
    fn end_jump(&mut self) -> PResult<()> {
        if !self.at(&Tok::RBrace) {
            self.expect(Tok::Semi)?;
        }
        Ok(())
    }

    /// `ui { ... }`. In the header of an `if`, `ui` is a variable.
    fn at_ui(&self) -> bool {
        !self.no_struct_lit && matches!(self.peek(), Tok::Ident(n) if n == "ui") && self.toks.get(self.pos + 1).is_some_and(|t| t.tok == Tok::LBrace)
    }

    fn parse_ui(&mut self) -> PResult<Expr> {
        let span = self.bump().span;
        self.has_ui = true;
        Ok(Expr { kind: ExprKind::Ui(Box::new(Ui::Nodes(self.parse_nodes()?))), span })
    }

    /// `{ ... }` with elements in it.
    fn parse_nodes(&mut self) -> PResult<Block> {
        let outer = std::mem::take(&mut self.tails);
        let saved = std::mem::replace(&mut self.in_ui, true);
        let nodes = self.in_brackets(Self::parse_block);
        self.in_ui = saved;
        self.tails = outer;
        nodes
    }

    /// `row(gap = 8) { ... }`, a call of a component, or a variable that is a `Ui`.
    fn parse_node(&mut self) -> PResult<Expr> {
        let mut e = self.parse_header_expr()?;
        if self.at(&Tok::LBrace) {
            let at = self.peek_span();
            let nodes = Expr { kind: ExprKind::Ui(Box::new(Ui::Nodes(self.parse_nodes()?))), span: at };
            match &mut e.kind {
                ExprKind::Var(n) => e.kind = ExprKind::Call(std::mem::take(n), vec![nodes]),
                ExprKind::Call(_, args) | ExprKind::GenericCall(_, _, args) | ExprKind::MethodCall(_, _, args) | ExprKind::GenericMethod(_, _, _, args) => args.push(nodes),
                _ => return Err(ParseError { span: at, msg: "unexpected `{`; only an element or a component takes a block".to_string() }),
            }
        }
        if self.at(&Tok::Semi) {
            return Err(ParseError { span: self.peek_span(), msg: "unexpected `;`; elements have none between them".to_string() });
        }
        Ok(e)
    }

    /// `for t in m.tasks key t.id { ... }` between elements.
    fn parse_rows(&mut self) -> PResult<Expr> {
        let span = self.bump().span;
        let (name, _) = self.expect_ident()?;
        self.expect(Tok::In)?;
        let over = self.parse_header_expr()?;
        let end = match self.peek() {
            Tok::DotDot | Tok::DotDotEq => {
                let inclusive = self.bump().tok == Tok::DotDotEq;
                Some((self.parse_header_expr()?, inclusive))
            }
            _ => None,
        };
        let key = if matches!(self.peek(), Tok::Ident(n) if n == "key") {
            self.bump();
            Some(self.parse_header_expr()?)
        } else {
            None
        };
        let body = self.parse_block()?;
        Ok(Expr { kind: ExprKind::Ui(Box::new(Ui::Rows(Rows { name, over, end, key, body }))), span })
    }

    fn parse_stmt(&mut self) -> PResult<Stmt> {
        let span = self.peek_span();
        if self.in_ui {
            match self.peek() {
                Tok::Let | Tok::If | Tok::Match => {}
                Tok::For => return Ok(Stmt { kind: StmtKind::Expr(self.parse_rows()?), span }),
                Tok::While | Tok::Return | Tok::Break | Tok::Continue | Tok::LBrace => {
                    let msg = format!("unexpected {} in `ui {{ }}`; it has elements, `if`, `match`, `for` and `let`", self.peek().describe());
                    return Err(ParseError { span, msg });
                }
                _ => return Ok(Stmt { kind: StmtKind::Expr(self.parse_node()?), span }),
            }
        }
        match self.peek().clone() {
            Tok::Let => {
                self.bump();
                let mutable = self.eat(&Tok::Mut);
                let (name, _) = self.expect_ident()?;
                let ty = if self.eat(&Tok::Colon) { Some(self.parse_type()?) } else { None };
                self.expect(Tok::Eq)?;
                let init = self.parse_expr()?;
                self.expect(Tok::Semi)?;
                Ok(Stmt { kind: StmtKind::Let { name, ty, mutable, init }, span })
            }
            Tok::Return => {
                self.bump();
                let bare = self.at(&Tok::Semi) || self.at(&Tok::RBrace);
                let value = if bare { None } else { Some(self.parse_expr()?) };
                self.end_jump()?;
                Ok(Stmt { kind: StmtKind::Return(value), span })
            }
            Tok::If => {
                self.bump();
                // `if let P = e { A } else { B }` is a `match e { P => A, _ => B }`.
                if self.eat(&Tok::Let) {
                    let pattern = self.parse_pattern()?;
                    self.expect(Tok::Eq)?;
                    let scrutinee = self.parse_header_expr()?;
                    let then_block = self.parse_block()?;
                    let else_block = if self.eat(&Tok::Else) {
                        if self.at(&Tok::If) {
                            let s = self.parse_stmt()?;
                            Block { stmts: vec![s], span }
                        } else {
                            self.parse_block()?
                        }
                    } else {
                        Block { stmts: Vec::new(), span }
                    };
                    let arms = vec![
                        MatchArm { pattern, body: then_block, span },
                        MatchArm { pattern: Pattern::Wildcard, body: else_block, span },
                    ];
                    return Ok(Stmt { kind: StmtKind::Match { scrutinee, arms }, span });
                }
                let cond = self.parse_header_expr()?;
                let then_block = self.parse_block()?;
                let else_block = if self.eat(&Tok::Else) {
                    if self.at(&Tok::If) {
                        let s = self.parse_stmt()?;
                        Some(Block { stmts: vec![s], span })
                    } else {
                        Some(self.parse_block()?)
                    }
                } else {
                    None
                };
                Ok(Stmt { kind: StmtKind::If { cond, then_block, else_block }, span })
            }
            Tok::While => {
                self.bump();
                // `while let P = e { B }` is `while true { match e { P => B, _ => { break; } } }`.
                if self.eat(&Tok::Let) {
                    let pattern = self.parse_pattern()?;
                    self.expect(Tok::Eq)?;
                    let scrutinee = self.parse_header_expr()?;
                    let body = self.parse_block()?;
                    let mut arms = vec![MatchArm { pattern: pattern.clone(), body, span }];
                    if !matches!(pattern, Pattern::Wildcard) {
                        let brk = Stmt { kind: StmtKind::Break, span };
                        arms.push(MatchArm {
                            pattern: Pattern::Wildcard,
                            body: Block { stmts: vec![brk], span },
                            span,
                        });
                    }
                    let inner = Stmt { kind: StmtKind::Match { scrutinee, arms }, span };
                    let loop_body = Block { stmts: vec![inner], span };
                    let cond = Expr { kind: ExprKind::Bool(true), span };
                    return Ok(Stmt {
                        kind: StmtKind::While { cond, invariants: Vec::new(), decreases: Vec::new(), body: loop_body },
                        span,
                    });
                }
                let cond = self.parse_header_expr()?;
                let mut invariants = Vec::new();
                while matches!(self.peek(), Tok::Ident(n) if n == "invariant") {
                    self.bump();
                    invariants.push(self.parse_condition()?);
                }
                let decreases = self.parse_decreases()?;
                let body = self.parse_block()?;
                Ok(Stmt { kind: StmtKind::While { cond, invariants, decreases, body }, span })
            }
            // `loop { B }` is `while true { B }`.
            Tok::Ident(n) if n == "loop" && self.toks.get(self.pos + 1).is_some_and(|t| t.tok == Tok::LBrace) => {
                self.bump();
                let body = self.parse_block()?;
                let cond = Expr { kind: ExprKind::Bool(true), span };
                Ok(Stmt { kind: StmtKind::While { cond, invariants: Vec::new(), decreases: Vec::new(), body }, span })
            }
            Tok::Break => {
                self.bump();
                self.end_jump()?;
                Ok(Stmt { kind: StmtKind::Break, span })
            }
            Tok::Continue => {
                self.bump();
                self.end_jump()?;
                Ok(Stmt { kind: StmtKind::Continue, span })
            }
            Tok::LBrace => {
                let b = self.parse_block()?;
                Ok(Stmt { kind: StmtKind::Block(b), span })
            }
            Tok::For => {
                self.bump();
                let (var, _) = self.expect_ident()?;
                self.expect(Tok::In)?;
                let start = self.parse_header_expr()?;
                let mut inclusive = false;
                let is_range = if self.eat(&Tok::DotDotEq) {
                    inclusive = true;
                    true
                } else {
                    self.eat(&Tok::DotDot)
                };
                let end = if is_range { Some(self.parse_header_expr()?) } else { None };
                let body = self.parse_block()?;
                Ok(desugar_for(var, start, end, inclusive, body, span))
            }
            Tok::Match => {
                self.bump();
                let scrutinee = self.parse_header_expr()?;
                self.expect(Tok::LBrace)?;
                let mut arms = Vec::new();
                while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
                    let arm_span = self.peek_span();
                    let pattern = self.parse_pattern()?;
                    let guard = self.parse_guard()?;
                    self.expect(Tok::FatArrow)?;
                    let mut body = if self.at(&Tok::LBrace) {
                        self.parse_block()?
                    } else if self.in_ui {
                        let stmt = self.parse_stmt()?;
                        if !self.at(&Tok::RBrace) && !self.at(&Tok::Comma) {
                            self.expect(Tok::Comma)?;
                        }
                        Block { span: stmt.span, stmts: vec![stmt] }
                    } else {
                        // `P => expr,`, or `P => return expr,` and the like.
                        let span = self.peek_span();
                        let kind = if self.eat(&Tok::Return) {
                            let bare = self.at(&Tok::Comma) || self.at(&Tok::RBrace);
                            StmtKind::Return(if bare { None } else { Some(self.parse_expr()?) })
                        } else if self.eat(&Tok::Break) {
                            StmtKind::Break
                        } else if self.eat(&Tok::Continue) {
                            StmtKind::Continue
                        } else {
                            self.tails.push((span, false));
                            StmtKind::Expr(self.parse_expr()?)
                        };
                        if !self.at(&Tok::RBrace) && !self.at(&Tok::Comma) {
                            self.expect(Tok::Comma)?;
                        }
                        Block { stmts: vec![Stmt { kind, span }], span }
                    };
                    body.stmts.splice(..0, guard);
                    arms.push(MatchArm { pattern, body, span: arm_span });
                    self.eat(&Tok::Comma);
                }
                self.expect(Tok::RBrace)?;
                Ok(Stmt { kind: StmtKind::Match { scrutinee, arms }, span })
            }
            _ => {
                let e = self.parse_expr()?;
                let compound = match self.peek() {
                    Tok::PlusEq => Some(BinOp::Add),
                    Tok::MinusEq => Some(BinOp::Sub),
                    Tok::StarEq => Some(BinOp::Mul),
                    Tok::SlashEq => Some(BinOp::Div),
                    Tok::PercentEq => Some(BinOp::Rem),
                    Tok::CaretEq => Some(BinOp::BitXor),
                    Tok::PipeEq => Some(BinOp::BitOr),
                    Tok::AmpEq => Some(BinOp::BitAnd),
                    _ => None,
                };
                if let Some(op) = compound {
                    self.bump();
                    let value = self.parse_expr()?;
                    self.expect(Tok::Semi)?;
                    return Ok(desugar_compound(e, op, value, span));
                }
                if self.eat(&Tok::Eq) {
                    let value = self.parse_expr()?;
                    self.expect(Tok::Semi)?;
                    Ok(Stmt { kind: StmtKind::Assign { target: e, value }, span })
                } else {
                    if self.at(&Tok::RBrace) {
                        // `{ () }` drops nothing, wherever it stands.
                        let unit = matches!(&e.kind, ExprKind::TupleLit(items) if items.is_empty());
                        self.tails.push((span, !unit));
                    } else {
                        self.expect(Tok::Semi)?;
                    }
                    Ok(Stmt { kind: StmtKind::Expr(e), span })
                }
            }
        }
    }

    /// Whether a `let` with a pattern begins here: true for `let (a, b)`, which has only names.
    fn at_let_pattern(&self) -> Option<bool> {
        let tok = |i: usize| self.toks.get(self.pos + i).map_or(&Tok::Eof, |t| &t.tok);
        if *tok(0) != Tok::Let {
            return None;
        }
        let from = 1 + usize::from(*tok(1) == Tok::Mut);
        match (tok(from), tok(from + 1)) {
            (Tok::LParen, _) => {
                let end = (from + 1..).find(|i| matches!(tok(*i), Tok::RParen | Tok::Eof))?;
                // `mut` belongs in front of all, which `parse_let_tuple` says.
                Some((from + 1..end).all(|i| matches!(tok(i), Tok::Ident(_) | Tok::Comma | Tok::Mut)))
            }
            (Tok::Ident(n), Tok::LBrace) => n.starts_with(char::is_uppercase).then_some(false),
            (Tok::Ident(_), Tok::ColonColon | Tok::At) => Some(false),
            _ => None,
        }
    }

    /// The rest of an `f"..."` that begins with the text `first`: see `JOIN`.
    fn parse_text(&mut self, first: String, span: Span) -> PResult<Expr> {
        let string = |text, span| Expr { kind: ExprKind::Str(text), span };
        let mut parts = vec![string(first, span)];
        while !matches!(self.peek(), Tok::TextEnd(_)) {
            let at = self.peek_span();
            if matches!(self.peek(), Tok::TextNext(..)) {
                return Err(ParseError { span: at, msg: "there is no value in these braces; write `f\"{x} of {n}\"`, or `{{}}` for the braces themselves".to_string() });
            }
            let saved = std::mem::replace(&mut self.no_struct_lit, false);
            let value = self.parse_expr();
            self.no_struct_lit = saved;
            let mut shown = vec![value?];
            let behind = self.peek_span();
            let Tok::TextNext(layout, text) = self.peek().clone() else {
                return Err(ParseError { span: behind, msg: format!("expected `}}` after the value, found {}", self.peek().describe()) });
            };
            self.bump();
            if !layout.is_empty() {
                if crate::text::Layout::parse(&layout).is_none() {
                    return Err(ParseError { span: behind, msg: no_layout(&layout) });
                }
                shown.push(string(layout, behind));
            }
            parts.push(Expr { kind: ExprKind::Call(SHOW.to_string(), shown), span: at });
            parts.push(string(text, behind));
        }
        self.bump();
        parts.retain(|p| !matches!(&p.kind, ExprKind::Str(text) if text.is_empty()));
        Ok(Expr { kind: ExprKind::Call(JOIN.to_string(), parts), span })
    }

    /// `let P { a, .. } = e;`: see `LET`.
    fn parse_let_pattern(&mut self, mutable: bool, span: Span) -> PResult<Vec<Stmt>> {
        let pattern = self.parse_pattern()?;
        self.expect(Tok::Eq)?;
        let scrutinee = self.parse_expr()?;
        self.expect(Tok::Semi)?;
        let hidden = format!("{}{}", LET, self.desugar_counter);
        self.desugar_counter += 1;
        // Where each name is in the value. The whole comes last, since that moves it.
        fn places(p: &Pattern, at: Expr, out: &mut Vec<(String, Expr)>) -> bool {
            let of = |name: String| Expr { kind: ExprKind::Field(Box::new(at.clone()), name), span: at.span };
            let mut each = |parts: Vec<(String, &Pattern)>| parts.into_iter().all(|(n, p)| places(p, of(n), out));
            match p {
                Pattern::Name(n, inside) => {
                    let found = inside.as_ref().is_none_or(|p| places(p, at.clone(), out));
                    out.push((n.clone(), at));
                    found
                }
                Pattern::Tuple(parts) => each(parts.iter().enumerate().map(|(i, p)| (i.to_string(), p)).collect()),
                Pattern::Struct { fields, .. } => each(fields.iter().map(|(n, p)| (n.clone(), p)).collect()),
                p => !matches!(p, Pattern::Variant { .. }) && p.binding_names().is_empty() && p.parts().is_empty(),
            }
        }
        let expr = |kind| Expr { kind, span };
        let (mut names, mut gives) = (Vec::new(), Vec::new());
        if !places(&pattern, var(&hidden, span), &mut names) {
            let each = pattern.binding_names();
            let value = |mut all: Vec<Expr>| if all.len() == 1 { all.remove(0) } else { expr(ExprKind::TupleLit(all)) };
            gives.push(Stmt { kind: StmtKind::Give(value(each.iter().map(|n| var(n, span)).collect())), span });
            let part = |i: usize| if each.len() == 1 { var(&hidden, span) } else { expr(ExprKind::Field(Box::new(var(&hidden, span)), i.to_string())) };
            names = each.iter().enumerate().map(|(i, n)| (n.clone(), part(i))).collect();
        }
        let arm = MatchArm { pattern, body: Block { stmts: gives, span }, span };
        let choice = Stmt { kind: StmtKind::Match { scrutinee, arms: vec![arm] }, span };
        let init = expr(ExprKind::Value(Box::new(Block { stmts: vec![choice], span })));
        let mut stmts = vec![let_stmt(&hidden, false, init, span)];
        stmts.extend(names.into_iter().map(|(n, at)| let_stmt(&n, mutable, at, span)));
        Ok(stmts)
    }

    /// `let (a, b) = e;` becomes a hidden binding plus one `let` per element.
    fn parse_let_tuple(&mut self, mutable: bool, span: Span) -> PResult<Vec<Stmt>> {
        self.expect(Tok::LParen)?;
        let mut names = Vec::new();
        while !self.at(&Tok::RParen) && !self.at(&Tok::Eof) {
            names.push(self.expect_ident()?.0);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen)?;
        self.expect(Tok::Eq)?;
        let init = self.parse_expr()?;
        self.expect(Tok::Semi)?;
        let tmp = format!("__tuple_let_{}", self.desugar_counter);
        self.desugar_counter += 1;
        let tmp = tmp.as_str();
        let mut stmts = vec![Stmt {
            kind: StmtKind::Let { name: tmp.to_string(), ty: None, mutable: false, init },
            span,
        }];
        for (i, name) in names.iter().enumerate() {
            let elem = Expr {
                kind: ExprKind::Field(Box::new(Expr { kind: ExprKind::Var(tmp.to_string()), span }), i.to_string()),
                span,
            };
            stmts.push(Stmt {
                kind: StmtKind::Let { name: name.clone(), ty: None, mutable, init: elem },
                span,
            });
        }
        Ok(stmts)
    }

    /// Parses an `if`/`while`/`match`/`for` header expression, where `Name {`
    /// starts a block rather than a struct literal (parentheses re-enable it).
    fn parse_header_expr(&mut self) -> PResult<Expr> {
        let saved = std::mem::replace(&mut self.no_struct_lit, true);
        let r = self.parse_expr();
        self.no_struct_lit = saved;
        r
    }

    pub fn parse_expr(&mut self) -> PResult<Expr> {
        let saved = std::mem::replace(&mut self.in_ui, false);
        let e = self.parse_bin(0);
        self.in_ui = saved;
        e
    }

    fn parse_bin(&mut self, min_prec: u8) -> PResult<Expr> {
        let mut lhs = self.parse_unary()?;
        loop {
            // `<<` and `>>` are two tokens, so that `Vec<Vec<i64>>` still closes.
            let shift = match (self.peek(), self.toks.get(self.pos + 1)) {
                (t @ (Tok::Lt | Tok::Gt), Some(next)) if next.tok == *t => {
                    let here = self.peek_span();
                    next.span.line == here.line && next.span.col == here.col + 1
                }
                _ => false,
            };
            let (op, prec) = match self.peek() {
                Tok::Lt if shift => (BinOp::Shl, 8),
                Tok::Gt if shift => (BinOp::Shr, 8),
                Tok::Pipe => (BinOp::BitOr, 5),
                Tok::Caret => (BinOp::BitXor, 6),
                Tok::Amp => (BinOp::BitAnd, 7),
                Tok::PipePipe => (BinOp::Or, 1),
                Tok::AmpAmp => (BinOp::And, 2),
                Tok::EqEq => (BinOp::Eq, 3),
                Tok::BangEq => (BinOp::Ne, 3),
                Tok::Lt => (BinOp::Lt, 4),
                Tok::LtEq => (BinOp::Le, 4),
                Tok::Gt => (BinOp::Gt, 4),
                Tok::GtEq => (BinOp::Ge, 4),
                Tok::Plus => (BinOp::Add, 9),
                Tok::Minus => (BinOp::Sub, 9),
                Tok::Star => (BinOp::Mul, 10),
                Tok::Slash => (BinOp::Div, 10),
                Tok::Percent => (BinOp::Rem, 10),
                Tok::As => {
                    if 11 < min_prec {
                        break;
                    }
                    let span = self.bump().span;
                    let ty = self.parse_type()?;
                    lhs = Expr { kind: ExprKind::Cast(Box::new(lhs), ty), span };
                    continue;
                }
                _ => break,
            };
            if prec < min_prec {
                break;
            }
            let span = self.bump().span;
            if shift {
                self.bump();
            }
            let rhs = self.parse_bin(prec + 1)?;
            lhs = Expr { kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), span };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> PResult<Expr> {
        let span = self.peek_span();
        match self.peek() {
            Tok::Amp => {
                self.bump();
                let mutable = self.eat(&Tok::Mut);
                let e = self.parse_unary()?;
                Ok(Expr { kind: ExprKind::Borrow(Box::new(e), mutable), span })
            }
            Tok::Minus => {
                self.bump();
                // Its positive counterpart is a `u64`.
                if self.at(&Tok::Int(1 << 63)) {
                    self.bump();
                    return Ok(Expr { kind: ExprKind::Int(i64::MIN), span });
                }
                let e = self.parse_unary()?;
                Ok(Expr { kind: ExprKind::Unary(UnOp::Neg, Box::new(e)), span })
            }
            Tok::Bang => {
                self.bump();
                let e = self.parse_unary()?;
                Ok(Expr { kind: ExprKind::Unary(UnOp::Not, Box::new(e)), span })
            }
            _ => self.parse_postfix(),
        }
    }

    /// Parses something in brackets, where `{` cannot open the body that a header waits for.
    fn in_brackets<T>(&mut self, parse: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        let in_header = std::mem::replace(&mut self.no_struct_lit, false);
        let r = parse(self);
        self.no_struct_lit = in_header;
        r
    }

    /// `(a, b, name = c)` after what is called.
    fn parse_args(&mut self) -> PResult<Vec<Expr>> {
        self.expect(Tok::LParen)?;
        let mut args: Vec<Expr> = Vec::new();
        while !self.at(&Tok::RParen) && !self.at(&Tok::Eof) {
            let span = self.peek_span();
            let named = match (self.peek().clone(), self.toks.get(self.pos + 1).map(|t| &t.tok)) {
                (Tok::Ident(n), Some(Tok::Eq)) => Some(n),
                _ => None,
            };
            if let Some(name) = named {
                if args.iter().any(|a| matches!(&a.kind, ExprKind::StructLit(n, _, fields) if n == NAMED && fields[0].0 == name)) {
                    return Err(ParseError { span, msg: format!("duplicate argument `{}`", name) });
                }
                self.bump();
                self.bump();
                let value = self.in_brackets(Self::parse_expr)?;
                args.push(Expr { kind: ExprKind::StructLit(NAMED.to_string(), Vec::new(), vec![(name, value)]), span });
            } else if args.last().is_some_and(|a| matches!(&a.kind, ExprKind::StructLit(n, ..) if n == NAMED)) {
                return Err(ParseError { span, msg: "arguments with a name come after those without".to_string() });
            } else {
                args.push(self.in_brackets(Self::parse_expr)?);
            }
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen)?;
        Ok(args)
    }

    fn parse_postfix(&mut self) -> PResult<Expr> {
        let mut e = self.parse_primary()?;
        loop {
            let span = self.peek_span();
            match self.peek() {
                Tok::LParen => {
                    let name = match &e.kind {
                        ExprKind::Var(n) => Some(n.clone()),
                        _ => None,
                    };
                    let args = self.parse_args()?;
                    e = Expr {
                        kind: match name {
                            Some(n) => ExprKind::Call(n, args),
                            None => ExprKind::CallValue(Box::new(e), args),
                        },
                        span,
                    };
                }
                Tok::LBracket => {
                    self.bump();
                    let idx = self.in_brackets(Self::parse_expr)?;
                    self.expect(Tok::RBracket)?;
                    e = Expr { kind: ExprKind::Index(Box::new(e), Box::new(idx)), span };
                }
                Tok::Dot => {
                    self.bump();
                    let name = match self.peek().clone() {
                        Tok::Int(n) if n >= 0 => {
                            self.bump();
                            n.to_string()
                        }
                        _ => self.expect_ident()?.0,
                    };
                    if self.at(&Tok::ColonColon) {
                        return Err(self.turbofish());
                    }
                    // `x.name<types>(`, as for a function.
                    let mut types = Vec::new();
                    if self.at(&Tok::Lt) {
                        let save = self.pos;
                        match self.try_parse_type_args() {
                            Some(ts) if self.at(&Tok::LParen) => types = ts,
                            _ => self.pos = save,
                        }
                    }
                    if self.at(&Tok::LParen) {
                        let args = self.parse_args()?;
                        let kind = if types.is_empty() { ExprKind::MethodCall(Box::new(e), name, args) } else { ExprKind::GenericMethod(Box::new(e), name, types, args) };
                        e = Expr { kind, span };
                    } else if name == "await" {
                        e = Expr { kind: ExprKind::MethodCall(Box::new(e), name, Vec::new()), span };
                    } else {
                        e = Expr { kind: ExprKind::Field(Box::new(e), name), span };
                    }
                }
                Tok::Question => {
                    self.bump();
                    e = Expr { kind: ExprKind::Try(Box::new(e)), span };
                }
                _ => break,
            }
        }
        Ok(e)
    }

    /// `decreases { a, b }`, or nothing.
    fn parse_decreases(&mut self) -> PResult<Vec<Expr>> {
        let mut all = Vec::new();
        if matches!(self.peek(), Tok::Ident(n) if n == "decreases") {
            self.bump();
            self.expect(Tok::LBrace)?;
            loop {
                let e = self.parse_expr()?;
                if let Some(t) = e.find_try() {
                    return Err(ParseError { span: t.span, msg: "`?` returns from the function, so `decreases` cannot use it".to_string() });
                }
                all.push(e);
                if !self.eat(&Tok::Comma) || self.at(&Tok::RBrace) {
                    break;
                }
            }
            self.expect(Tok::RBrace)?;
        }
        Ok(all)
    }

    /// Finite universal claims elaborate to a balanced conjunction. Only
    /// expressions without nested binders can be substituted this way.
    fn finite_forall(&mut self) -> PResult<Expr> {
        let span = self.bump().span;
        let (name, _) = self.expect_ident()?;
        self.expect(Tok::In)?;
        let bound = |p: &mut Self| {
            let token = p.bump();
            match token.tok {
                Tok::Int(n) if n >= 0 && n <= i64::MAX as _ => Ok(n as i64),
                _ => Err(ParseError { span: token.span, msg: "forall bounds must be nonnegative i64 literals".into() }),
            }
        };
        let start = bound(self)?;
        self.expect(Tok::DotDot)?;
        let end = bound(self)?;
        if end <= start || end - start > 256 {
            return Err(ParseError { span, msg: "forall needs 1 to 256 instances in its half-open range".into() });
        }
        self.expect(Tok::LBrace)?;
        let body = self.parse_expr()?;
        self.expect(Tok::RBrace)?;
        fn subst(e: &mut Expr, name: &str, n: i64, budget: &mut usize) -> PResult<bool> {
            *budget = budget.checked_sub(1).ok_or_else(|| ParseError { span: e.span, msg: "forall expansion too large".into() })?;
            match &e.kind {
                ExprKind::Var(v) if v == name => { e.kind = ExprKind::Int(n); return Ok(true); }
                ExprKind::Int(_) | ExprKind::Bool(_) | ExprKind::Var(_) | ExprKind::Field(..)
                | ExprKind::Binary(..) | ExprKind::Unary(..) | ExprKind::Index(..) => {}
                _ => return Err(ParseError { span: e.span, msg: "forall expects a scalar predicate without calls or bindings".into() }),
            }
            let mut used = false;
            for child in e.children_mut() { used |= subst(child, name, n, budget)?; }
            Ok(used)
        }
        fn conjunction(mut terms: Vec<Expr>, span: Span) -> Expr {
            if terms.len() == 1 { return terms.pop().unwrap(); }
            let right = terms.split_off(terms.len() / 2);
            let a = Box::new(conjunction(terms, span));
            let b = Box::new(conjunction(right, span));
            Expr { kind: ExprKind::Binary(BinOp::And, a, b), span }
        }
        let mut terms = Vec::new();
        let mut budget = 8192;
        for n in start..end {
            let mut term = body.clone();
            if !subst(&mut term, &name, n, &mut budget)? {
                return Err(ParseError { span, msg: format!("forall predicate must mention `{name}`") });
            }
            terms.push(term);
        }
        Ok(conjunction(terms, span))
    }

    /// The condition of a contract or loop invariant.
    fn parse_condition(&mut self) -> PResult<Expr> {
        self.expect(Tok::LBrace)?;
        let e = if matches!(self.peek(), Tok::Ident(n) if n == "forall")
            && matches!(self.toks.get(self.pos + 1).map(|t| &t.tok), Some(Tok::Ident(_))) {
            self.finite_forall()?
        } else { self.parse_expr()? };
        if let Some(t) = e.find_try() {
            return Err(ParseError { span: t.span, msg: "`?` returns from the function, so a contract or invariant cannot use it".to_string() });
        }
        self.expect(Tok::RBrace)?;
        Ok(e)
    }

    /// Parses `<T, U>` and returns the arguments, or None (position restored
    /// by the caller) when this is not a type argument list.
    fn try_parse_type_args(&mut self) -> Option<Vec<Type>> {
        let save = self.pos;
        let mut out = Vec::new();
        if !self.eat(&Tok::Lt) {
            return None;
        }
        while !self.at(&Tok::Gt) && !self.at(&Tok::Eof) {
            match self.parse_type() {
                Ok(t) => out.push(t),
                Err(_) => {
                    self.pos = save;
                    return None;
                }
            }
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        if !self.eat(&Tok::Gt) {
            self.pos = save;
            return None;
        }
        Some(out)
    }

    /// `if`, `match` or a block where an expression is expected.
    fn parse_value(&mut self) -> PResult<Expr> {
        let span = self.peek_span();
        let outer = std::mem::take(&mut self.tails);
        let stmt = self.in_brackets(Self::parse_stmt);
        let mut tails = std::mem::replace(&mut self.tails, outer);
        let mut block = match stmt? {
            Stmt { kind: StmtKind::Block(b), .. } => b,
            s => Block { stmts: vec![s], span },
        };
        give_tail(&mut block, &mut tails)?;
        only_last(&tails)?;
        Ok(Expr { kind: ExprKind::Value(Box::new(block)), span })
    }

    fn parse_primary(&mut self) -> PResult<Expr> {
        let span = self.peek_span();
        match self.peek().clone() {
            Tok::If | Tok::Match => self.parse_value(),
            // In a header, `{` opens the body.
            Tok::LBrace if !self.no_struct_lit => self.parse_value(),
            Tok::Int(n) => {
                self.bump();
                // The lexer has no number past `u64::MAX`.
                let kind = i64::try_from(n).map_or(ExprKind::Big(n as u64), ExprKind::Int);
                Ok(Expr { kind, span })
            }
            // See `Expr::byte`.
            Tok::Byte(n) => {
                self.bump();
                let number = Expr { kind: ExprKind::Int(n.into()), span };
                Ok(Expr { kind: ExprKind::Cast(Box::new(number), Type::U8), span })
            }
            Tok::Float(x) => {
                self.bump();
                Ok(Expr { kind: ExprKind::Float(x), span })
            }
            Tok::Str(s) => {
                self.bump();
                Ok(Expr { kind: ExprKind::Str(s), span })
            }
            Tok::Text(first) => {
                self.bump();
                self.parse_text(first, span)
            }
            Tok::True => {
                self.bump();
                Ok(Expr { kind: ExprKind::Bool(true), span })
            }
            Tok::False => {
                self.bump();
                Ok(Expr { kind: ExprKind::Bool(false), span })
            }
            Tok::Ident(_) if self.at_async_block() => self.parse_async_block(),
            Tok::Ident(_) if self.at_ui() => self.parse_ui(),
            Tok::Ident(_) => {
                let path = self.parse_path()?;
                let name = path.join("::");
                let last = path.last().cloned().unwrap_or_default();
                let next = self.toks.get(self.pos + 1).map(|t| &t.tok);
                if self.at(&Tok::Bang) && matches!(next, Some(Tok::LParen | Tok::LBracket | Tok::LBrace)) {
                    let hint = crate::suggest::elsewhere("macro", &last).unwrap_or("call a function, without the `!`".to_string());
                    return Err(ParseError { span, msg: format!("`{}!` is a macro, and there are none; {}", name, hint) });
                }
                // `name<types>(`: a generic call, or `name<types> {`: a literal.
                let mut type_args: Vec<Type> = Vec::new();
                if self.at(&Tok::Lt) {
                    let save = self.pos;
                    match self.try_parse_type_args() {
                        Some(targs) if self.at(&Tok::LParen) || self.at(&Tok::LBrace) => {
                            type_args = targs;
                        }
                        _ => self.pos = save,
                    }
                }
                if !type_args.is_empty() && self.at(&Tok::LParen) {
                    let args = self.parse_args()?;
                    return Ok(Expr { kind: ExprKind::GenericCall(name, type_args, args), span });
                }
                // Struct literal? `Name { field: expr, ... }`.
                // Parsed
                // speculatively so that an uppercase name in `if x > MAX { ... }`
                // (or `match MAX { ... }`) is not mistaken for a struct literal.
                if !self.no_struct_lit
                    && self.at(&Tok::LBrace)
                    && last.chars().next().map(|c| c.is_uppercase()).unwrap_or(false)
                {
                    let save = self.pos;
                    let attempt = (|p: &mut Parser| -> PResult<Vec<(String, Expr)>> {
                        p.expect(Tok::LBrace)?;
                        let mut fields = Vec::new();
                        while !p.at(&Tok::RBrace) && !p.at(&Tok::Eof) {
                            let (fname, _) = p.expect_ident()?;
                            p.expect(Tok::Colon)?;
                            let val = p.parse_expr()?;
                            fields.push((fname, val));
                            if !p.eat(&Tok::Comma) {
                                break;
                            }
                        }
                        p.expect(Tok::RBrace)?;
                        Ok(fields)
                    })(self);
                    match attempt {
                        Ok(fields) => Ok(Expr { kind: ExprKind::StructLit(name, type_args, fields), span }),
                        Err(_) => {
                            self.pos = save;
                            Ok(Expr { kind: ExprKind::Var(name), span })
                        }
                    }
                } else {
                    Ok(Expr { kind: ExprKind::Var(name), span })
                }
            }
            Tok::LParen => {
                self.bump();
                if self.eat(&Tok::RParen) {
                    return Ok(Expr { kind: ExprKind::TupleLit(Vec::new()), span });
                }
                let first = self.in_brackets(Self::parse_expr)?;
                if self.eat(&Tok::Comma) {
                    let mut items = vec![first];
                    while !self.at(&Tok::RParen) && !self.at(&Tok::Eof) {
                        items.push(self.in_brackets(Self::parse_expr)?);
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    self.expect(Tok::RParen)?;
                    return Ok(Expr { kind: ExprKind::TupleLit(items), span });
                }
                self.expect(Tok::RParen)?;
                Ok(first)
            }
            Tok::Pipe | Tok::PipePipe => {
                let mut params = Vec::new();
                if self.eat(&Tok::Pipe) {
                    while !self.at(&Tok::Pipe) && !self.at(&Tok::Eof) {
                        let next = self.toks.get(self.pos + 1).map(|t| &t.tok);
                        if matches!(self.peek(), Tok::Ident(_)) && matches!(next, Some(Tok::Comma | Tok::Pipe)) {
                            let msg = "a closure needs its types; write `|x: i64| -> i64 { x + 1 }`".to_string();
                            return Err(ParseError { span: self.peek_span(), msg });
                        }
                        params.push(self.parse_param(&None)?);
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    self.expect(Tok::Pipe)?;
                } else {
                    self.bump(); // `||` is an empty parameter list
                }
                let ret = if self.eat(&Tok::Arrow) { self.parse_type()? } else { Type::Unit };
                let body = self.parse_body(&ret)?;
                Ok(Expr { kind: ExprKind::Closure(ClosureExpr { params, ret, body, span, lends: false }), span })
            }
            Tok::LBracket => {
                self.bump();
                if self.eat(&Tok::RBracket) {
                    return Ok(Expr { kind: ExprKind::ArrayLit(Vec::new()), span });
                }
                let first = self.in_brackets(Self::parse_expr)?;
                if self.eat(&Tok::Semi) {
                    let n = match self.bump().tok {
                        Tok::Int(n) if (0..=usize::MAX as i128).contains(&n) => n as usize,
                        other => {
                            return Err(ParseError {
                                span,
                                msg: format!("expected repeat count, found {}", other.describe()),
                            })
                        }
                    };
                    self.expect(Tok::RBracket)?;
                    return Ok(Expr { kind: ExprKind::ArrayRepeat(Box::new(first), n), span });
                }
                let mut elems = vec![first];
                while self.eat(&Tok::Comma) {
                    if self.at(&Tok::RBracket) {
                        break;
                    }
                    elems.push(self.in_brackets(Self::parse_expr)?);
                }
                self.expect(Tok::RBracket)?;
                Ok(Expr { kind: ExprKind::ArrayLit(elems), span })
            }
            Tok::Star if self.pos > 0 && self.toks[self.pos - 1].tok == Tok::Star => Err(ParseError {
                span,
                msg: "expected expression, found `*`; there is no `**`: write `pow(x, y)`, or `python::pow(x, y)` for objects".to_string(),
            }),
            Tok::Star => Err(ParseError {
                span,
                msg: "expected expression, found `*`; a reference is read and assigned without it: `x`, not `*x`".to_string(),
            }),
            other => Err(ParseError { span, msg: format!("expected expression, found {}", other.describe()) }),
        }
    }
}

/// An error for any expression left without its `;` that is not a value.
fn only_last(tails: &[(Span, bool)]) -> PResult<()> {
    match tails.iter().find(|(_, strict)| *strict) {
        Some((span, _)) => Err(ParseError {
            span: *span,
            msg: "expected `;` after this expression: only the last expression of a block is its value".to_string(),
        }),
        None => Ok(()),
    }
}

/// Marks what a block used as a value ends with. Every branch has to give a
/// value or leave.
fn give_tail(b: &mut Block, tails: &mut Vec<(Span, bool)>) -> PResult<()> {
    let none = |span: Span, msg: &str| Err(ParseError { span, msg: msg.to_string() });
    let Some(last) = b.stmts.last_mut() else {
        return none(b.span, "this branch has no value; end it with an expression without `;`");
    };
    let span = last.span;
    match &mut last.kind {
        StmtKind::Expr(e) => match tails.iter().position(|(s, _)| *s == span) {
            Some(i) => {
                tails.remove(i);
                let e = std::mem::replace(e, Expr { kind: ExprKind::Bool(false), span });
                last.kind = StmtKind::Give(e);
                Ok(())
            }
            None => none(span, "this branch has no value; leave out the `;` after its last expression"),
        },
        StmtKind::If { then_block, else_block, .. } => {
            give_tail(then_block, tails)?;
            match else_block {
                Some(eb) => give_tail(eb, tails),
                None => none(span, "an `if` used as a value needs an `else`; add `else { ... }` with the value for the other case"),
            }
        }
        StmtKind::Match { arms, .. } => {
            for a in arms {
                // The arm an `if let` without `else` gets.
                if a.body.stmts.is_empty() && a.body.span == span {
                    return none(span, "an `if let` used as a value needs an `else`; add `else { ... }` with the value for the other case");
                }
                give_tail(&mut a.body, tails)?;
            }
            Ok(())
        }
        StmtKind::Block(inner) => give_tail(inner, tails),
        StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue => Ok(()),
        _ => none(span, "this branch has no value; end it with an expression without `;`"),
    }
}

/// Marks the final statement of a body as its value: the expression becomes a
/// `return` when the function returns something.
fn return_tail(b: &mut Block, returns: bool, tails: &mut Vec<(Span, bool)>) {
    let Some(last) = b.stmts.last_mut() else { return };
    match &mut last.kind {
        StmtKind::Expr(e) => {
            if let Some(i) = tails.iter().position(|(s, _)| *s == last.span) {
                tails.remove(i);
                if returns {
                    let e = std::mem::replace(e, Expr { kind: ExprKind::Bool(false), span: last.span });
                    last.kind = StmtKind::Return(Some(e));
                }
            }
        }
        StmtKind::If { then_block, else_block, .. } => {
            return_tail(then_block, returns, tails);
            if let Some(eb) = else_block {
                return_tail(eb, returns, tails);
            }
        }
        StmtKind::Match { arms, .. } => {
            for a in arms {
                return_tail(&mut a.body, returns, tails);
            }
        }
        StmtKind::Block(inner) => return_tail(inner, returns, tails),
        _ => {}
    }
}

/// `async { body }` is `std::task::start(|| { body }, false)`.
fn start_task(ret: Type, body: Block, span: Span) -> Expr {
    let work = Expr { kind: ExprKind::Closure(ClosureExpr { params: Vec::new(), ret, body, span, lends: false }), span };
    let lends = Expr { kind: ExprKind::Bool(false), span };
    Expr { kind: ExprKind::Call(TASK_START.to_string(), vec![work, lends]), span }
}

/// The body of an `async fn`: it starts the task and returns it. A `str` is a view of what
/// the caller has, so the task gets a `String` of its own.
pub fn async_body(params: &[(String, Type)], ret: &Type, body: Block) -> Block {
    let span = body.span;
    let mut outer = Vec::new();
    let mut inner = Vec::new();
    for (name, _) in params.iter().filter(|(_, t)| *t == Type::Str) {
        let own = format!("__own_{}", name);
        let copy = Expr { kind: ExprKind::Call("str_from".to_string(), vec![var(name, span)]), span };
        outer.push(let_stmt(&own, false, copy, span));
        inner.push(let_stmt(name, false, var(&own, span), span));
    }
    let body = if inner.is_empty() {
        body
    } else {
        inner.push(Stmt { kind: StmtKind::Block(body), span });
        Block { stmts: inner, span }
    };
    outer.push(Stmt { kind: StmtKind::Return(Some(start_task(ret.clone(), body, span))), span });
    Block { stmts: outer, span }
}

/// A path as `use` has it, with quotes around what is no name.
pub fn written_path(path: &[String]) -> String {
    quoted_parts(path).join("::")
}

/// The path behind the `=` of an `extern python fn`.
pub fn foreign_path(lang: Lang, path: &[String]) -> String {
    let parts = if lang == Lang::Rust { path.to_vec() } else { quoted_parts(path) };
    match (lang, parts.split_first()) {
        (Lang::Rust, _) => parts.concat(),
        (Lang::Js, Some((root, rest))) if is_js_root(root) && !rest.is_empty() => format!("{}::{}", root, rest.join(".")),
        _ => parts.join("."),
    }
}

/// What a path in JavaScript starts with: a package, a module of Node, or what is there
/// anyway.
pub fn is_js_root(name: &str) -> bool {
    matches!(name, "npm" | "node" | "js")
}

fn quoted_parts(path: &[String]) -> Vec<String> {
    let plain = |s: &String| s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    path.iter().map(|s| if plain(s) { s.clone() } else { format!("{:?}", s) }).collect()
}

fn var(name: &str, span: Span) -> Expr {
    Expr { kind: ExprKind::Var(name.to_string()), span }
}

fn one(span: Span) -> Expr {
    Expr { kind: ExprKind::Int(1), span }
}

fn let_stmt(name: &str, mutable: bool, init: Expr, span: Span) -> Stmt {
    Stmt { kind: StmtKind::Let { name: name.to_string(), ty: None, mutable, init }, span }
}

fn assign_add(name: &str, span: Span) -> Stmt {
    let value = Expr {
        kind: ExprKind::Binary(BinOp::Add, Box::new(var(name, span)), Box::new(one(span))),
        span,
    };
    Stmt { kind: StmtKind::Assign { target: var(name, span), value }, span }
}

/// `for i in a..b { body }` and `for x in arr { body }` become ordinary
/// blocks and `while` loops, so every later stage already understands them.
/// The counter is advanced before the body, so `continue` still terminates.
fn desugar_for(var_name: String, start: Expr, end: Option<Expr>, inclusive: bool, body: Block, span: Span) -> Stmt {
    let mut outer = Vec::new();
    let mut inner = Vec::new();
    let cond = match end {
        Some(end) => {
            outer.push(let_stmt("__for_i", true, start, span));
            outer.push(let_stmt("__for_end", false, end, span));
            inner.push(let_stmt(&var_name, false, var("__for_i", span), span));
            inner.push(assign_add("__for_i", span));
            let op = if inclusive { BinOp::Le } else { BinOp::Lt };
            Expr {
                kind: ExprKind::Binary(
                    op,
                    Box::new(var("__for_i", span)),
                    Box::new(var("__for_end", span)),
                ),
                span,
            }
        }
        None => {
            outer.push(let_stmt("__for_arr", false, start, span));
            outer.push(let_stmt("__for_i", true, Expr { kind: ExprKind::Int(0), span }, span));
            let idx = var("__for_i", span);
            let elem = Expr { kind: ExprKind::Index(Box::new(var("__for_arr", span)), Box::new(idx)), span };
            inner.push(let_stmt(&var_name, false, elem, span));
            inner.push(assign_add("__for_i", span));
            let len_call = Expr { kind: ExprKind::Call("len".to_string(), vec![var("__for_arr", span)]), span };
            less_than(var("__for_i", span), len_call, span)
        }
    };
    inner.extend(body.stmts);
    outer.push(Stmt {
        kind: StmtKind::While { cond, invariants: Vec::new(), decreases: Vec::new(), body: Block { stmts: inner, span } },
        span,
    });
    Stmt { kind: StmtKind::Block(Block { stmts: outer, span }), span }
}

/// `target += value` becomes `target = target + value`, with index expressions
/// evaluated once into hidden bindings.
fn desugar_compound(target: Expr, op: BinOp, value: Expr, span: Span) -> Stmt {
    let mut place = target;
    let mut temps: Vec<(String, Expr)> = Vec::new();
    hoist_indices(&mut place, &mut temps);
    let read = place.clone();
    let bin = Expr { kind: ExprKind::Binary(op, Box::new(read), Box::new(value)), span };
    let mut stmts = Vec::new();
    for (name, expr) in temps {
        stmts.push(Stmt { kind: StmtKind::Let { name, ty: None, mutable: false, init: expr }, span });
    }
    stmts.push(Stmt { kind: StmtKind::Assign { target: place, value: bin }, span });
    if stmts.len() == 1 {
        return stmts.pop().unwrap();
    }
    Stmt { kind: StmtKind::Block(Block { stmts, span }), span }
}

fn hoist_indices(e: &mut Expr, temps: &mut Vec<(String, Expr)>) {
    match &mut e.kind {
        ExprKind::Index(base, idx) => {
            hoist_indices(base, temps);
            if !matches!(idx.kind, ExprKind::Var(_) | ExprKind::Int(_)) {
                let name = format!("__ca_{}", temps.len());
                let original = (**idx).clone();
                temps.push((name.clone(), original));
                **idx = Expr { kind: ExprKind::Var(name), span: idx.span };
            }
        }
        ExprKind::Field(base, _) => hoist_indices(base, temps),
        _ => {}
    }
}

fn less_than(a: Expr, b: Expr, span: Span) -> Expr {
    Expr { kind: ExprKind::Binary(BinOp::Lt, Box::new(a), Box::new(b)), span }
}

/// What is wrong with `layout`, which stands behind the `:` of a value in a text.
pub fn no_layout(layout: &str) -> String {
    let hint = match layout {
        "?" | "#?" => "leave out the `:?`, since every value is shown as `println` does".to_string(),
        "x" | "X" | "b" | "o" | "#x" | "e" => "there are only decimal numbers".to_string(),
        l if l.contains(['{', '$']) => "a width is a number; for one that is computed, write `x.pad_left(width, \" \")` for a text `x`".to_string(),
        l if l.ends_with(['f', 'd', 's']) && crate::text::Layout::parse(&l[..l.len() - 1]).is_some() => format!("leave out the `{}`", &l[l.len() - 1..]),
        _ => format!("write a width such as `:>8`, `:<8`, `:^8` or `:08`, decimals `:.2`, or both `:>8.2`, with numbers up to {}", crate::text::MOST),
    };
    format!("`:{}` says nothing about how to show a value; {}", layout, hint)
}
