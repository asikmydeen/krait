//! Tasks in the interpreter, and all code that may have to wait for another task.
//!
//! Each task is a future, and `take_turns` polls one after the other. `Turns` decides who goes on
//! as `runtime/task.c` does, function by function, so that both backends print the same in the
//! same order: a change there needs one here. `tests/task_fuzz.py` compares the two.
//!
//! `Interp` evaluates on the stack of the thread, which a task cannot leave in the middle. `Walk`
//! evaluates what may have to wait, and only that: it goes from part to part, and what remains to
//! be done with their values is a function of `Interp`. `Waits` knows what may wait. In a program
//! without tasks nothing does, and none of this runs.

use super::*;
use crate::ast::{Parts, TASK_HANDLE, TASK_START};
use crate::check::port::PORT_END;
use crate::range::LocalTypes;
use input::{piece, Place, Shared, Source};
use port::Port;
use std::cell::Cell;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

/// Tasks that wait for the same, the first one first. A `Line` of `std::task` is one too.
pub type Queue = Rc<RefCell<VecDeque<Rc<Task>>>>;

#[derive(Default)]
pub struct Task {
    /// Where its future is.
    seat: Cell<usize>,
    /// It uses variables of the task that started it.
    lends: bool,
    /// A run-time error ends only this task.
    guarded: bool,
    /// The task that started it waits in an `attempt` for its end.
    attempt: bool,
    done: Cell<bool>,
    reading: Cell<bool>,
    input_cancelled: Cell<bool>,
    error: RefCell<Option<RuntimeError>>,
    /// Those that wait for its end.
    awaiting: Queue,
    /// The queue that it is in.
    place: RefCell<Option<Queue>>,
    timer: Cell<Option<Alarm>>,
    /// The timer has ended, and not what it waited for.
    late: Cell<bool>,
    /// It has left a line because it is its turn.
    called: Cell<bool>,
    /// Those that can go on in its thread, while it waits at a port: another thread may send to that.
    home: RefCell<Queue>,
    /// Whose variables it may use, and those that may use its own.
    lender: RefCell<Option<Rc<Task>>>,
    kids: RefCell<Vec<Rc<Task>>>,
    /// It failed, and what it leaves is on its way out.
    ending: Cell<bool>,
    /// Its lender failed.
    doomed: Cell<bool>,
    /// No task can go on, and it is the one to say so.
    stuck: Cell<bool>,
    /// Tasks whose last handle it gave up, before it could wait for them: see `Handle`.
    left: RefCell<VecDeque<Rc<Task>>>,
}

impl Task {
    /// It is out of the queue of a port, and has its turn. Gives where it goes.
    pub fn told(&self) -> Queue {
        self.place.take();
        self.called.set(true);
        self.home.borrow().clone()
    }
}

/// When a timer ends, and a number that no other one has.
type Alarm = (i64, u64);

// Nothing compares or prints tasks. This is for what `Value` derives.
impl PartialEq for Task {
    fn eq(&self, other: &Task) -> bool {
        std::ptr::eq(self, other)
    }
}

impl std::fmt::Debug for Task {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Task")
    }
}

/// A task in a value. All copies of the value have the same one.
#[derive(Debug, PartialEq)]
pub struct Handle {
    task: Rc<Task>,
    /// Where a task goes that has no handle any more, if this is one that keeps it. Whoever had the
    /// last one of a task that uses variables of others waits for its end: see `Walk::settle`.
    left: Option<Queue>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        if let Some(left) = self.left.as_ref().filter(|_| self.task.lends && !self.task.done.get()) {
            left.borrow_mut().push_back(self.task.clone());
        }
    }
}

/// Whether there is something in `v` that others notice when it is gone: a task, which somebody may have
/// to wait for, or an input, whose file is closed.
pub fn holds(v: &Value) -> bool {
    let any = |vs: &[Value]| !matches!(vs.first(), Some(Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Str(_) | Value::OwnedStr(_))) && vs.iter().any(holds);
    match v {
        Value::Task(_) | Value::Input(_) => true,
        Value::Struct(s) => s.fields.iter().any(|(_, v)| holds(v)),
        Value::Enum(e) => any(&e.payload),
        Value::Array(vs) | Value::Tuple(vs) => any(vs),
        Value::Buffer(b) => any(&b.borrow()),
        Value::Closure(c) => c.captured.iter().any(|(_, v)| holds(v)),
        _ => false,
    }
}

/// `v` as somebody sees it to whom it is lent: a handle in it keeps no task.
pub fn seen(v: Value) -> Value {
    if !holds(&v) {
        return v;
    }
    let all = |vs: &[Value]| vs.iter().cloned().map(seen).collect::<Vec<_>>();
    match v {
        Value::Task(t) => Value::Task(Rc::new(Handle { task: t.task.clone(), left: None })),
        Value::Struct(mut s) => {
            Rc::make_mut(&mut s).fields.iter_mut().for_each(|f| f.1 = seen(std::mem::replace(&mut f.1, Value::Unit)));
            Value::Struct(s)
        }
        Value::Enum(e) => Value::Enum(Rc::new(EnumData { name: e.name.clone(), variant: e.variant.clone(), payload: all(&e.payload) })),
        Value::Array(vs) => Value::Array(all(&vs)),
        Value::Tuple(vs) => Value::Tuple(all(&vs)),
        v => v,
    }
}

/// What may have to wait for another task, by the address of the expression, statement, block
/// or function. Everything else surely has not.
#[derive(Default)]
pub struct Waits {
    marks: HashSet<usize, FnvBuild>,
    /// Variables that hand over what they have, by address of the expression. In native code the
    /// last handle of a task or an input is gone with that. Those of closures keep it, as there.
    moves: HashSet<usize, FnvBuild>,
    /// The same for a `match` of a value without a name, which hands its parts to variables.
    parts: HashSet<usize, FnvBuild>,
}

impl Waits {
    pub fn at<T>(&self, node: &T) -> bool {
        self.marks.contains(&address(node))
    }

    /// Whether the variable `e` hands over `v`, and others would notice if it kept that.
    #[inline]
    pub fn moves(&self, e: &Expr, v: &Value) -> bool {
        !self.moves.is_empty() && !matches!(v, Value::Int(_) | Value::Float(_) | Value::Bool(_)) && self.moves.contains(&address(e)) && holds(v)
    }

    /// Whether others would notice if the value that `s` matches kept what it hands to variables.
    #[inline]
    pub fn parts(&self, s: &Stmt) -> bool {
        !self.parts.is_empty() && self.parts.contains(&address(s))
    }

    /// The same for native code, where more than the interpreter has can wait. Of what the runtime does, and C, only calls are
    /// known, so each of them counts.
    pub fn natively(program: &Program, checked: &Checked) -> Waits {
        Waits::find(program, checked, true)
    }

    pub fn of(program: &Program, checked: &Checked) -> Waits {
        Waits::find(program, checked, false)
    }

    fn find(program: &Program, checked: &Checked, native: bool) -> Waits {
        let fns = || program.items.iter().filter_map(|item| if let Item::Fn(f) = item { Some(f) } else { None });
        let is = |f: &FnDecl, what: &dyn Fn(&str) -> bool| f.is_extern && f.c_symbol.as_deref().is_some_and(what);
        let of_tasks = |f: &FnDecl| is(f, &|s| s.starts_with("saanru_task_"));
        let tasks = fns().any(|f| of_tasks(f) || f.name.starts_with(TASK_START)) || program.items.iter().any(|i| matches!(i, Item::Struct(s) if s.name == PORT_END));
        if !tasks && !fns().any(|f| is(f, &|s| s.starts_with("saanru_input_"))) {
            return Waits::default();
        }
        let mut takes = Takes { checked, types: None, keepers: HashSet::new(), kept: HashSet::new(), inside: false, found: Waits::default() };
        fns().for_each(|f| takes.body(f));
        let mut waits = takes.found;
        if !tasks {
            return waits;
        }
        let switches = |f: &FnDecl| of_tasks(f) || is(f, &|s| matches!(s, "saanru_input_line" | "saanru_input_chunk")) || native && f.is_extern;
        let mut finder = Finder {
            checked,
            native,
            fns: fns().map(|f| f.name.as_str()).collect(),
            waiting: HashSet::new(),
            methods: HashSet::new(),
            closures: false,
            hidden: false,
            types: None,
            locals: HashSet::new(),
            keepers: HashSet::new(),
            marks: HashSet::default(),
        };
        finder.hidden = checked.type_traits.iter().any(|(t, _)| finder.keeps(&Type::Named(t.clone())));
        loop {
            let found = (finder.waiting.len(), finder.closures, finder.hidden);
            for f in fns() {
                let waits = finder.body(f);
                if waits || switches(f) || finder.keeps(&f.ret) {
                    finder.add(f);
                }
            }
            if found == (finder.waiting.len(), finder.closures, finder.hidden) {
                break;
            }
        }
        waits.marks = finder.marks;
        waits
    }
}

/// Gives `f` each variable that a pattern binds, and its type if that is known.
fn each_bound<'a>(arm: &'a MatchArm, p: &'a Pattern, types: Option<&LocalTypes>, f: &mut dyn FnMut(&'a str, Option<&Type>)) {
    if let Pattern::Name(name, _) = p {
        f(name, types.and_then(|t| t.arms.get(&(address(arm), name.clone()))));
    }
    p.parts().into_iter().for_each(|p| each_bound(arm, p, types, f));
}

/// Finds the variables that hand over what they have, the same ones as `takes_of` of the C backend. Only
/// those count that can have something in them that `holds` looks for.
struct Takes<'a> {
    checked: &'a Checked,
    /// The types of the variables of the function.
    types: Option<&'a LocalTypes>,
    /// Those that count among the ones that have been declared, or more.
    keepers: HashSet<&'a str>,
    /// Those that an `ensures` reads at the end.
    kept: HashSet<String>,
    /// This is in a closure, whose variables keep what they have.
    inside: bool,
    found: Waits,
}

impl<'a> Takes<'a> {
    /// Says whether `name` counts.
    fn declare(&mut self, name: &'a str, t: Option<&Type>) -> bool {
        let can = |t: &Type| crate::check::type_contains(t, &self.checked.structs, &self.checked.enums, &|t| match t {
            // Their types do not say what is in them.
            Type::Fn(..) | Type::Dyn(_) => true,
            Type::Named(n) => self.checked.opaque.contains_key(n),
            _ => false,
        });
        let counts = t.map_or(true, can);
        if counts {
            self.keepers.insert(name);
        }
        counts
    }

    fn body(&mut self, f: &'a FnDecl) {
        self.types = self.checked.analysis.get(&f.name).map(|known| &known.0);
        self.keepers.clear();
        self.kept = f.ensures.iter().flat_map(crate::range::clause_names).collect();
        for (name, t) in &f.params {
            self.declare(name, Some(t));
        }
        self.block(&f.body);
    }

    fn block(&mut self, b: &'a Block) {
        for s in &b.stmts {
            if let Some(e) = s.taking().filter(|_| !self.inside && !self.keepers.is_empty()) {
                let parts = Parts::of(e);
                // These two only look at the variable.
                let looks = matches!((&s.kind, &e.kind), (StmtKind::Match { .. } | StmtKind::Expr(_), ExprKind::Var(_)));
                let gives = |e: &&&Expr| matches!(&e.kind, ExprKind::Var(n) if self.keepers.contains(n.as_str()) && self.checked.moves.contains(&address(**e)) && !self.kept.contains(n) && parts.once(n));
                self.found.moves.extend(parts.all.iter().filter(gives).filter(|_| !looks).map(|e| address(*e)));
            }
            crate::range::stmt_exprs(s).into_iter().for_each(|e| self.expr(e));
            match &s.kind {
                StmtKind::Let { name, .. } => {
                    self.declare(name, self.types.and_then(|t| t.lets.get(&address(s))));
                }
                StmtKind::If { then_block, else_block, .. } => {
                    self.block(then_block);
                    else_block.iter().for_each(|b| self.block(b));
                }
                StmtKind::While { body: b, .. } | StmtKind::Block(b) => self.block(b),
                StmtKind::Match { scrutinee, arms } => {
                    let mut counts = false;
                    for arm in arms {
                        each_bound(arm, &arm.pattern, self.types, &mut |n, t| counts |= self.declare(n, t));
                        self.block(&arm.body);
                    }
                    if counts && root_name(scrutinee).is_none() {
                        self.found.parts.insert(address(s));
                    }
                }
                _ => {}
            }
        }
    }

    fn expr(&mut self, e: &'a Expr) {
        e.children().into_iter().for_each(|x| self.expr(x));
        match &e.kind {
            ExprKind::Value(b) => self.block(b),
            ExprKind::Closure(cl) => {
                let inside = std::mem::replace(&mut self.inside, true);
                for (name, t) in &cl.params {
                    self.declare(name, Some(t));
                }
                self.block(&cl.body);
                self.inside = inside;
            }
            _ => {}
        }
    }
}

/// Finds what waits, in several rounds over the program: whoever calls what waits does so too,
/// and so does all code that may give up the last handle of a task.
struct Finder<'a> {
    checked: &'a Checked,
    /// See `Waits::natively`.
    native: bool,
    /// All functions, those that may wait, and the names of the methods among them.
    fns: HashSet<&'a str>,
    waiting: HashSet<&'a str>,
    methods: HashSet<&'a str>,
    /// Whether some closure may, so that any may when it is called.
    closures: bool,
    /// Whether some closure or `dyn` value has a handle in it, which their types do not say.
    hidden: bool,
    /// The types of the variables of the function.
    types: Option<&'a LocalTypes>,
    /// Those that have been declared, or more, and those of them that can have a handle.
    locals: HashSet<&'a str>,
    keepers: HashSet<&'a str>,
    marks: HashSet<usize, FnvBuild>,
}

impl<'a> Finder<'a> {
    fn add(&mut self, f: &'a FnDecl) {
        self.marks.insert(address(f));
        self.waiting.insert(&f.name);
        self.methods.extend(f.name.rsplit_once("::").map(|(_, method)| method));
    }

    fn mark<T>(&mut self, node: &T, waits: bool) -> bool {
        if waits {
            self.marks.insert(address(node));
        }
        waits
    }

    /// Whether a value of this type can have a handle in it.
    fn keeps(&self, t: &Type) -> bool {
        crate::check::type_contains(t, &self.checked.structs, &self.checked.enums, &|t| match t {
            Type::Named(n) => n == TASK_HANDLE,
            Type::Fn(..) | Type::Dyn(_) => self.hidden,
            _ => false,
        })
    }

    fn declare(&mut self, name: &'a str, t: Option<&Type>) {
        self.locals.insert(name);
        if t.map_or(true, |t| self.keeps(t)) {
            self.keepers.insert(name);
        }
    }

    fn body(&mut self, f: &'a FnDecl) -> bool {
        self.types = self.checked.analysis.get(&f.name).map(|known| &known.0);
        self.locals.clear();
        self.keepers.clear();
        f.params.iter().for_each(|(n, t)| self.declare(n, Some(t)));
        let given = !self.keepers.is_empty();
        self.block(&f.body) || given
    }

    fn block(&mut self, b: &'a Block) -> bool {
        let mut waits = false;
        for s in &b.stmts {
            waits |= self.stmt(s);
        }
        self.mark(b, waits)
    }

    fn stmt(&mut self, s: &'a Stmt) -> bool {
        let mut waits = false;
        for e in crate::range::stmt_exprs(s) {
            waits |= self.expr(e);
        }
        match &s.kind {
            StmtKind::Let { name, .. } => self.declare(name, self.types.and_then(|t| t.lets.get(&address(s)))),
            StmtKind::If { then_block, else_block, .. } => {
                waits |= self.block(then_block);
                if let Some(b) = else_block {
                    waits |= self.block(b);
                }
            }
            StmtKind::While { body: b, .. } | StmtKind::Block(b) => waits |= self.block(b),
            StmtKind::Match { arms, .. } => {
                for arm in arms {
                    each_bound(arm, &arm.pattern, self.types, &mut |n, t| self.declare(n, t));
                    waits |= self.block(&arm.body);
                }
            }
            _ => {}
        }
        self.mark(s, waits)
    }

    fn expr(&mut self, e: &'a Expr) -> bool {
        // Nobody waits to read a variable, but whoever gets its value may give that up.
        if let ExprKind::Var(n) = &e.kind {
            return self.keepers.contains(n.as_str());
        }
        let mut waits = false;
        for x in e.children() {
            waits |= self.expr(x);
        }
        waits |= match &e.kind {
            ExprKind::Value(b) => self.block(b),
            ExprKind::Closure(cl) => {
                let takes = free_vars(&cl.body, &cl.params).iter().any(|n| self.keepers.contains(n.as_str()));
                self.hidden |= takes;
                cl.params.iter().for_each(|(n, t)| self.declare(n, Some(t)));
                let given = cl.params.iter().any(|(_, t)| self.keeps(t));
                self.closures |= self.block(&cl.body);
                self.closures |= self.mark(&cl.body, given);
                takes
            }
            ExprKind::Call(name, args) => match name.as_str() {
                n if self.locals.contains(n) && self.closures => true,
                n if self.fns.contains(n) => self.waiting.contains(n),
                "sleep_ms" | "task_start" | "read_line" | "stdin_read_all" | "thread_await" => true,
                "task_attempt" | "task_finally" => self.closures,
                "port_send" | "port_take" => !matches!(args.last(), Some(Expr { kind: ExprKind::Bool(false), .. })),
                n => self.native && Lang::of(n).is_some(),
            },
            ExprKind::MethodCall(_, name, _) => self.methods.contains(name.as_str()),
            ExprKind::CallValue(..) => self.closures,
            _ => false,
        };
        self.mark(e, waits)
    }
}

/// What a task does.
pub enum Work<'a> {
    Fn(&'a FnDecl),
    /// Calls a closure, at this place.
    Closure(Value, Span),
}

/// What a thread has read at this place, and whether it was late.
type Piece = (Place, std::io::Result<Vec<u8>>, bool);

/// To read what is there already takes less, and what takes longer was late.
const AT_ONCE: Duration = Duration::from_micros(100);
/// So long nobody else has a turn, once a thread has begun to read.
const MOMENT: Duration = Duration::from_millis(1);
/// How long a task waits before it looks again whether an input has more. That gets longer.
const NAPS: (Duration, Duration) = (Duration::from_micros(5), Duration::from_millis(20));

/// The interpreter is on one thread, and what reads from a pipe stops that. So another one reads
/// for a task, when it is asked for the next piece, and the others go on. Nothing can end that
/// before something comes, so this is only for an input that nobody can ask what is there
/// (`Input::looks`), such as stdin. That one is never closed, natively as here.
///
/// Natively a task that has to stop has read nothing, and who reads next gets all of it, also with
/// another reader of the same pipe. So a piece is for whoever takes it first, and while a thread reads
/// at a place, nobody else does: that would be what comes behind.
pub struct Doors {
    tell: Sender<Piece>,
    heard: Receiver<Piece>,
    /// Where a thread reads now, and what they have read that nobody has taken.
    asked: RefCell<Vec<Place>>,
    came: RefCell<Vec<Piece>>,
}

impl Default for Doors {
    fn default() -> Doors {
        let (tell, heard) = channel();
        Doors { tell, heard, asked: RefCell::default(), came: RefCell::default() }
    }
}

impl Doors {
    /// Has the next piece of `of` read, where no thread is at it.
    fn ask(&self, of: &Shared) {
        let place = of.borrow().place;
        let source = of.borrow_mut().source.take();
        let (ask, begins) = match source {
            Some(Source::Here(mut from)) => {
                let ((ask, asked), (begin, begins)) = (channel(), channel());
                let tell = self.tell.clone();
                std::thread::spawn(move || {
                    while asked.recv().is_ok() && begin.send(()).is_ok() {
                        let since = Instant::now();
                        let piece = piece(&mut from);
                        if tell.send((place, piece, since.elapsed() > AT_ONCE)).is_err() {
                            break;
                        }
                    }
                });
                (ask, begins)
            }
            Some(Source::Away(ask, begins)) => (ask, begins),
            source => return of.borrow_mut().source = source,
        };
        // It ends after an error or the end, and with its input. It may take a while to begin, which
        // says nothing about what is there.
        if ask.send(()).is_ok() {
            let _ = begins.recv();
        }
        of.borrow_mut().source = Some(Source::Away(ask, begins));
        self.asked.borrow_mut().push(place);
    }

    fn reads(&self, place: Place) -> bool {
        self.asked.borrow().contains(&place)
    }

    /// Whether there is a piece for `place` that was late.
    fn late(&self, place: Place) -> bool {
        self.came.borrow().iter().any(|(p, _, late)| *p == place && *late)
    }

    /// Gives `of` the piece that has come for its place, and says whether there is more after that:
    /// `None` if there is none.
    fn take(&self, of: &Shared) -> Option<bool> {
        let mut of = of.borrow_mut();
        let at = self.came.borrow().iter().position(|(p, ..)| *p == of.place)?;
        let (_, piece, _) = self.came.borrow_mut().remove(at);
        Some(of.arrived(piece))
    }

    /// Waits for pieces, for the first one at most `wait`. False if there was none.
    fn listen(&self, wait: Option<Duration>) -> bool {
        let first = match wait {
            Some(wait) => self.heard.recv_timeout(wait).ok(),
            None => self.heard.recv().ok(),
        };
        let came = first.is_some();
        for piece in first.into_iter().chain(self.heard.try_iter()) {
            self.asked.borrow_mut().retain(|p| *p != piece.0);
            self.came.borrow_mut().push(piece);
        }
        came
    }
}

/// The tasks of a thread.
struct Turns<'a> {
    clock: Rc<Clock>,
    doors: Rc<Doors>,
    /// Those that wait for input.
    outside: RefCell<Vec<(Place, Rc<Task>)>>,
    /// Those that can go on.
    ready: Queue,
    timers: RefCell<BTreeMap<Alarm, Rc<Task>>>,
    timer_count: Cell<u64>,
    /// The attempts that run, the last one that has begun at the end.
    attempts: RefCell<Vec<Rc<Task>>>,
    /// A new task, which goes next.
    begins: RefCell<Option<(Rc<Task>, Work<'a>)>>,
    /// See `Handle`.
    left: Queue,
    count: Cell<u32>,
    /// Values out of ports that nobody had to wait for.
    streak: Cell<u32>,
    /// The tasks that wait at a port, and in which queue.
    ears: RefCell<Vec<(Queue, Rc<Task>)>>,
    /// They are of a thread that another one has started, which waits until that is done.
    in_thread: bool,
}

impl Drop for Turns<'_> {
    fn drop(&mut self) {
        // The thread is done, and the tasks that it leaves never go on.
        for (waiting, t) in self.ears.take() {
            waiting.borrow_mut().retain(|x| !Rc::ptr_eq(x, &t));
        }
    }
}

/// Puts `t` at the end of `q`, until `Turns::wake`.
pub fn stand(q: &Queue, t: &Rc<Task>) {
    q.borrow_mut().push_back(t.clone());
    *t.place.borrow_mut() = Some(q.clone());
}

fn first(q: &Queue) -> Option<Rc<Task>> {
    q.borrow().front().cloned()
}

/// What `t` borrows is of `to` from now on.
fn lend(t: &Rc<Task>, to: &Rc<Task>) {
    *t.lender.borrow_mut() = Some(to.clone());
    to.kids.borrow_mut().push(t.clone());
}

/// An error that belongs to no place in the program.
fn placeless(kind: ErrorKind, msg: &str) -> RuntimeError {
    RuntimeError { span: Span::default(), fn_name: "async".to_string(), kind, msg: msg.into(), elsewhere: false }
}

fn all_wait() -> RuntimeError {
    placeless(ErrorKind::Deadlock, "every task waits for another one, so none can go on")
}

impl<'a> Turns<'a> {
    /// `work` is what the first task does.
    fn new(clock: Rc<Clock>, doors: Rc<Doors>, first: Rc<Task>, work: Work<'a>, in_thread: bool) -> Turns<'a> {
        Turns {
            clock,
            doors,
            outside: RefCell::default(),
            ready: Queue::default(),
            timers: RefCell::default(),
            timer_count: Cell::new(0),
            attempts: RefCell::default(),
            begins: RefCell::new(Some((first, work))),
            left: Queue::default(),
            count: Cell::new(0),
            streak: Cell::new(0),
            ears: RefCell::default(),
            in_thread,
        }
    }

    /// `t` need not wait any longer.
    fn wake(&self, t: &Rc<Task>) {
        let place = t.place.take();
        if place.as_ref().is_some_and(|q| Rc::ptr_eq(q, &self.ready)) {
            t.place.replace(place);
            return;
        }
        if let Some(q) = place {
            let mut q = q.borrow_mut();
            if let Some(i) = q.iter().position(|x| Rc::ptr_eq(x, t)) {
                q.remove(i);
            }
        }
        if let Some(alarm) = t.timer.take() {
            self.timers.borrow_mut().remove(&alarm);
        }
        stand(&self.ready, t);
    }

    fn wake_all(&self, q: &Queue) {
        while let Some(t) = first(q) {
            self.wake(&t);
        }
    }

    /// `t` reads nothing more, and neither does what it runs in an `attempt`, which is a task of its own.
    fn cancel_input(&self, t: &Rc<Task>) {
        t.input_cancelled.set(true);
        if t.reading.get() && !t.done.get() {
            self.wake(t);
        }
        let kids = t.kids.borrow().clone();
        kids.iter().filter(|k| k.attempt).for_each(|k| self.cancel_input(k));
    }

    /// Calls the first one in a line.
    fn call(&self, line: &Queue) {
        if let Some(t) = first(line) {
            t.called.set(true);
            self.wake(&t);
        }
    }

    fn set_timer(&self, t: &Rc<Task>, until: i64) {
        let alarm = (until, self.timer_count.get());
        self.timer_count.set(alarm.1 + 1);
        self.timers.borrow_mut().insert(alarm, t.clone());
        t.timer.set(Some(alarm));
    }

    /// Wakes those whose timer has ended.
    fn ring(&self) {
        let now = self.clock.now();
        loop {
            let due = self.timers.borrow().iter().next().filter(|(alarm, _)| alarm.0 <= now).map(|(_, t)| t.clone());
            let Some(t) = due else { break };
            t.late.set(true);
            self.wake(&t);
        }
    }

    /// `Doors::listen`, and wakes those whose input has come.
    fn listen(&self, wait: Option<Duration>) -> bool {
        // What a thread of the program has waited for in between can be there already.
        let there = self.outside.borrow().iter().any(|(place, _)| !self.doors.reads(*place));
        let came = self.doors.listen(if there { Some(Duration::ZERO) } else { wait }) || there;
        let (wait, come): (Vec<_>, Vec<_>) = self.outside.take().into_iter().partition(|(place, _)| self.doors.reads(*place));
        self.outside.replace(wait);
        come.iter().for_each(|(_, t)| self.wake(t));
        came
    }

    /// Who goes on next. `pause` is for what has to be done before a time in which nobody can.
    fn next(&self, pause: impl Fn()) -> Result<Rc<Task>, RuntimeError> {
        loop {
            let outside = !self.outside.borrow().is_empty();
            // Now and then input and timers are asked as well, so that tasks which never wait for
            // them do not keep them out.
            self.count.set(self.count.get() + 1);
            if self.count.get() >= 61 {
                self.count.set(0);
                if first(&self.ready).is_some() {
                    if outside {
                        self.listen(Some(Duration::ZERO));
                    }
                    self.ring();
                }
            }
            let next = self.ready.borrow_mut().pop_front();
            if let Some(t) = next {
                t.place.take();
                return Ok(t);
            }
            let until = self.timers.borrow().keys().next().map(|alarm| alarm.0);
            match until {
                _ if outside => {
                    pause();
                    let wait = until.map(|until| Duration::from_nanos((until - self.clock.now()).max(0) as u64));
                    if !self.listen(wait) {
                        until.iter().for_each(|until| self.clock.rest(*until));
                    }
                    self.ring();
                }
                Some(until) => {
                    pause();
                    self.clock.rest(until);
                    self.ring();
                }
                None if self.in_thread && !self.ears.borrow().is_empty() => {
                    let why = "a thread waits at a port for what another thread would do meanwhile, and the interpreter runs it to its end where it starts";
                    return Err(placeless(ErrorKind::NativeOnly, why));
                }
                None => {
                    // The last attempt gets the error, and those that wait for it may go on.
                    let last = self.attempts.borrow().iter().rev().find(|t| !t.stuck.get() && !t.ending.get()).cloned();
                    let t = last.ok_or_else(all_wait)?;
                    t.stuck.set(true);
                    self.wake(&t);
                }
            }
        }
    }

    /// `t` has come to its end.
    fn end(&self, t: &Rc<Task>) {
        let from = t.lender.take();
        if let Some(from) = &from {
            from.kids.borrow_mut().retain(|k| !Rc::ptr_eq(k, t));
            // What they borrow is older than `t` when they outlive it.
            t.kids.take().iter().rev().for_each(|k| lend(k, from));
            if from.ending.get() {
                self.wake(from);
            }
        }
        t.kids.take().iter().for_each(|k| drop(k.lender.take()));
        self.attempts.borrow_mut().retain(|x| !Rc::ptr_eq(x, t));
        t.done.set(true);
        self.wake_all(&t.awaiting);
    }
}

/// Leaves the turn to the next one, and is ready when this task goes on.
struct GiveWay(bool);

impl Future for GiveWay {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, _: &mut Context) -> Poll<()> {
        if std::mem::replace(&mut self.0, true) { Poll::Ready(()) } else { Poll::Pending }
    }
}

type Later<'f, T> = Pin<Box<dyn Future<Output = Result<T, RuntimeError>> + 'f>>;

/// A task that has not ended.
struct Seat<'f, 'a> {
    work: Later<'f, Value>,
    own: Own<'a>,
}

impl<'a> Interp<'a> {
    /// Does `work`, and lets the tasks that it starts have their turns, until it is done. The
    /// others stay where they are then.
    pub(super) fn take_turns(&mut self, work: Work<'a>) -> Result<Value, RuntimeError> {
        let waits = self.waits.clone();
        let main = Rc::new(Task::default());
        let turns = Turns::new(self.clock.clone(), self.doors.clone(), main.clone(), work, self.threads > 0);
        let it = RefCell::new(self);
        let mut seats: Vec<Option<Seat<'_, 'a>>> = Vec::new();
        let mut free: Vec<usize> = Vec::new();
        let mut context = Context::from_waker(Waker::noop());
        loop {
            let begins = turns.begins.take();
            let now = match begins {
                Some((me, work)) => {
                    let own = Own { attempts: usize::from(me.guarded), ..Own::default() };
                    let walk = Walk { it: &it, turns: &turns, waits: waits.clone(), me: me.clone() };
                    let seat = Some(Seat { work: Box::pin(walk.work(work)), own });
                    match free.pop() {
                        Some(i) => {
                            me.seat.set(i);
                            seats[i] = seat;
                        }
                        None => {
                            me.seat.set(seats.len());
                            seats.push(seat);
                        }
                    }
                    me
                }
                None => turns.next(|| it.borrow_mut().flush())?,
            };
            let at = now.seat.get();
            let seat = seats[at].as_mut().expect("a task that can go on has not ended");
            std::mem::swap(&mut it.borrow_mut().own, &mut seat.own);
            let done = seat.work.as_mut().poll(&mut context);
            std::mem::swap(&mut it.borrow_mut().own, &mut seat.own);
            if let Poll::Ready(result) = done {
                // An error that gets here ends the program.
                let value = result?;
                if Rc::ptr_eq(&now, &main) {
                    return Ok(value);
                }
                seats[at] = None;
                free.push(at);
            }
        }
    }
}

/// Runs the code of a task as `Interp` does, where that may have to wait.
struct Walk<'t, 'i, 'a> {
    it: &'t RefCell<&'i mut Interp<'a>>,
    turns: &'t Turns<'a>,
    waits: Rc<Waits>,
    me: Rc<Task>,
}

impl<'a> Walk<'_, '_, 'a> {
    /// Does something that does not wait.
    fn with<T>(&self, f: impl FnOnce(&mut Interp<'a>) -> T) -> T {
        f(&mut self.it.borrow_mut())
    }

    // ---- Waiting, as in `runtime/task.c`.

    async fn give_way(&self) {
        // Whoever goes on now has nothing to do with these.
        self.me.left.borrow_mut().append(&mut self.turns.left.borrow_mut());
        GiveWay(false).await
    }

    /// Until `Turns::wake`.
    async fn park(&self) {
        // One that has to stop does not wait for anything new.
        if self.me.doomed.get() && !self.me.ending.get() {
            self.turns.wake(&self.me);
        }
        self.give_way().await
    }

    /// Goes no further with a task whose lender failed, or that nothing will ever wake.
    fn mind(&self) -> Result<(), RuntimeError> {
        if self.me.ending.get() {
            return Ok(());
        }
        if self.me.doomed.get() {
            return Err(placeless(ErrorKind::Stopped, "the task whose variables it uses failed"));
        }
        if self.me.stuck.replace(false) { Err(all_wait()) } else { Ok(()) }
    }

    /// Starts a task, which goes first. With `guard` it is an attempt.
    async fn start(&self, f: Value, at: Span, lends: bool, guard: bool) -> Rc<Task> {
        let input_cancelled = Cell::new(guard && self.me.input_cancelled.get());
        let t = Rc::new(Task { lends, guarded: guard || self.me.guarded, attempt: guard, input_cancelled, ..Task::default() });
        if lends {
            lend(&t, &self.me);
        }
        if guard {
            self.turns.attempts.borrow_mut().push(t.clone());
        }
        self.turns.begins.replace(Some((t.clone(), Work::Closure(f, at))));
        // This one is the first to go on.
        self.turns.ready.borrow_mut().push_front(self.me.clone());
        *self.me.place.borrow_mut() = Some(self.turns.ready.clone());
        self.give_way().await;
        t
    }

    /// Waits for the end of `t`, at most `ms` unless that is negative, and says whether it came.
    async fn join(&self, t: &Rc<Task>, ms: i64) -> Result<bool, RuntimeError> {
        let until = if ms < 0 || t.done.get() { None } else { Some(self.turns.clock.after(ms)) };
        while !t.done.get() {
            stand(&t.awaiting, &self.me);
            self.me.late.set(false);
            if let Some(until) = until {
                self.turns.set_timer(&self.me, until);
            }
            self.park().await;
            self.mind()?;
            if self.me.late.get() {
                return Ok(t.done.get());
            }
        }
        Ok(true)
    }

    /// Lets the others go on first, those that are ready or all that are in the time.
    async fn sleep(&self, ms: i64) -> Result<(), RuntimeError> {
        if ms > 0 {
            self.turns.set_timer(&self.me, self.turns.clock.after(ms));
        } else {
            stand(&self.turns.ready, &self.me);
        }
        self.park().await;
        self.mind()
    }

    /// Waits until it is this task's turn. One that has to stop leaves its turn to the next.
    async fn wait_in(&self, line: &Queue) -> Result<(), RuntimeError> {
        self.me.called.set(false);
        stand(line, &self.me);
        self.park().await;
        if self.me.called.get() && self.me.doomed.get() && !self.me.ending.get() {
            self.turns.call(line);
        }
        self.mind()
    }

    /// Until this task has its turn at the port, or has to stop: then this is false.
    async fn listen(&self, port: &Port, side: usize) -> Result<bool, RuntimeError> {
        let waiting = &port.waiting[side];
        self.me.called.set(false);
        self.me.home.replace(self.turns.ready.clone());
        stand(waiting, &self.me);
        self.turns.ears.borrow_mut().push((waiting.clone(), self.me.clone()));
        self.park().await;
        self.turns.ears.borrow_mut().retain(|(_, t)| !Rc::ptr_eq(t, &self.me));
        if self.me.called.get() && self.me.doomed.get() && !self.me.ending.get() {
            port::turn(waiting);
        }
        self.mind()?;
        Ok(self.me.called.get())
    }

    async fn port_put(&self, port: &Port, mut v: Value) -> Result<bool, RuntimeError> {
        loop {
            match port.put(v, self.turns.in_thread) {
                Ok(()) => return Ok(true),
                Err(back) => v = back,
            }
            if port.closed.get() || !self.listen(port, port::ROOM).await? {
                return Ok(false);
            }
        }
    }

    async fn port_get(&self, port: &Port) -> Result<Option<Value>, RuntimeError> {
        if self.turns.streak.get() >= port::STREAK {
            self.turns.streak.set(0);
            self.sleep(0).await?;
        }
        loop {
            if let Some(v) = port.take() {
                self.turns.streak.set(self.turns.streak.get() + 1);
                return Ok(Some(v));
            }
            if port.closed.get() {
                return Ok(None);
            }
            self.turns.streak.set(0);
            if !self.listen(port, port::VALUE).await? {
                return Ok(None);
            }
        }
    }

    /// `Interp::read`, while other tasks go on. One reads at a time, so that each has all of a line.
    async fn read(&self, from: &Shared, ask: Ask) -> Result<Value, RuntimeError> {
        self.me.reading.set(true);
        let value = self.read_registered(from, ask).await;
        self.me.reading.set(false);
        value
    }

    async fn read_registered(&self, from: &Shared, ask: Ask) -> Result<Value, RuntimeError> {
        let stopped = || self.with(|it| { it.went = -2; text(Vec::new()) });
        let line = from.borrow().turns.clone();
        while from.borrow().busy {
            if self.me.input_cancelled.get() { return Ok(stopped()); }
            self.wait_in(&line).await?;
        }
        if self.me.input_cancelled.get() {
            self.turns.call(&line);
            return Ok(stopped());
        }
        from.borrow_mut().busy = true;
        let mut done = Ok(true);
        while matches!(done, Ok(true)) && !from.borrow_mut().take(&ask) {
            done = self.more(from).await;
        }
        from.borrow_mut().busy = false;
        self.turns.call(&line);
        if let Err(e) = done {
            from.borrow_mut().give_back();
            return Err(e);
        }
        if self.me.input_cancelled.get() {
            from.borrow_mut().give_back();
            return Ok(stopped());
        }
        Ok(self.with(|it| it.has_read(from, &ask)))
    }

    /// Has the next piece read, and says whether there was one.
    async fn more(&self, from: &Shared) -> Result<bool, RuntimeError> {
        if !from.borrow().slow {
            return Ok(from.borrow_mut().more());
        }
        let place = from.borrow().place;
        let (mut begins, mut nap) = (true, NAPS.0);
        while !self.me.input_cancelled.get() && from.borrow().source.is_some() {
            if let Some(more) = self.turns.doors.take(from) {
                return Ok(more);
            }
            if !self.turns.doors.reads(place) {
                if from.borrow_mut().looks() {
                    // This file says at once when there is nothing yet. Then this task looks again a little later.
                    // So only the readers have the file, and it is closed with the last of them.
                    let there = from.borrow_mut().there();
                    if let Some(more) = there {
                        return Ok(more);
                    }
                    self.with(|it| it.flush());
                    self.turns.set_timer(&self.me, self.turns.clock.now() + nap.as_nanos() as i64);
                    self.park().await;
                    self.mind()?;
                    nap = (2 * nap).min(NAPS.1);
                    continue;
                }
                self.turns.doors.ask(from);
            }
            if std::mem::take(&mut begins) {
                self.with(|it| it.flush());
                // What is there already comes at once. Then nobody else has a turn, as natively.
                let until = Instant::now() + MOMENT;
                while self.turns.doors.reads(place) && self.turns.listen(Some(until.saturating_duration_since(Instant::now()))) {}
                // This one has waited, if not for long. Without a turn for the others now, input that
                // always comes a little later would keep them out for good.
                if self.turns.doors.late(place) {
                    self.turns.ring();
                    self.sleep(0).await?;
                }
                continue;
            }
            self.turns.outside.borrow_mut().push((place, self.me.clone()));
            self.park().await;
            self.turns.outside.borrow_mut().retain(|(_, t)| !Rc::ptr_eq(t, &self.me));
            self.mind()?;
        }
        Ok(false)
    }

    /// Waits for the tasks whose last handle this one has given up.
    async fn settle(&self) -> Result<(), RuntimeError> {
        loop {
            self.me.left.borrow_mut().append(&mut self.turns.left.borrow_mut());
            let next = self.me.left.borrow_mut().pop_front();
            let Some(t) = next else { return Ok(()) };
            self.join(&t, -1).await?;
        }
    }

    /// The first thing after an error that does not end the program, on the way back to where
    /// `Own::mark` was `here`: the tasks that use variables of this one have to stop, each where
    /// it waits next.
    async fn stop(&self, here: (usize, usize, usize)) {
        self.with(|it| it.own.back_to(here));
        self.me.ending.set(true);
        while !self.me.kids.borrow().is_empty() {
            let kids = self.me.kids.borrow().clone();
            for k in kids.iter().rev().filter(|k| !k.doomed.replace(true)) {
                self.turns.wake(k);
            }
            self.park().await;
        }
        // Nothing stops it while it is `ending`.
        let _ = self.settle().await;
    }

    /// Whether an `attempt` is there for this error.
    fn catches(&self, e: &RuntimeError) -> bool {
        self.me.guarded && !e.ends_program()
    }

    /// All that a task does. An error that this gives ends the program.
    async fn work(self, work: Work<'a>) -> Result<Value, RuntimeError> {
        let here = self.with(|it| it.own.mark());
        let mut result = match &work {
            Work::Fn(f) => self.call_fn(f, Vec::new(), f.span).await,
            Work::Closure(f, at) => self.run(f, *at).await,
        };
        match &result {
            Err(e) if self.catches(e) => self.stop(here).await,
            Err(_) => return result,
            Ok(_) => {}
        }
        // It gives up what it was started with, and may have to stop while it waits for that.
        drop(work);
        if let Err(e) = self.settle().await {
            self.stop(here).await;
            result = result.and(Err(e));
        }
        let value = result.unwrap_or_else(|e| {
            self.me.error.replace(Some(e));
            Value::Unit
        });
        self.turns.end(&self.me);
        Ok(value)
    }

    /// The functions of `std::task` that C has.
    async fn task_fn(&self, decl: &'a FnDecl, args: Vec<Value>, at: Span) -> Result<Value, RuntimeError> {
        let args: Vec<Value> = args.into_iter().map(deref_value).collect();
        Ok(match (decl.c_symbol.as_deref().unwrap_or(&decl.name), args.as_slice()) {
            ("saanru_task_join" | "saanru_task_join_for", [Value::Task(t), Value::Int(ms)]) => {
                if cfg!(target_os = "wasi") && *ms > 0 && !t.task.done.get() {
                    return Err(self.with(|it| it.err(at, ErrorKind::Unsupported, NO_WASI_TIMER)));
                }
                Value::Bool(self.join(&t.task, *ms).await?)
            }
            ("saanru_task_cancel_input", [Value::Task(t)]) => {
                self.turns.cancel_input(&t.task);
                Value::Unit
            }
            ("saanru_task_done", [Value::Task(t)]) => Value::Bool(t.task.done.get()),
            // Whoever wants the value of a task that failed fails in the same way.
            ("saanru_task_check", [Value::Task(t)]) => match &*t.task.error.borrow() {
                Some(e) => return Err(e.clone()),
                None => Value::Unit,
            },
            ("saanru_task_pause", []) => {
                self.sleep(0).await?;
                Value::Unit
            }
            ("saanru_task_line_new", []) => Value::Line(Queue::default()),
            ("saanru_task_line_wait", [Value::Line(line)]) => {
                self.wait_in(line).await?;
                Value::Unit
            }
            ("saanru_task_line_call", [Value::Line(line), Value::Bool(all)]) => {
                if *all { self.turns.wake_all(line) } else { self.turns.call(line) }
                Value::Unit
            }
            ("saanru_input_line", [Value::Input(from)]) => self.read(from, Ask::Line).await?,
            ("saanru_input_chunk", [Value::Input(from), Value::Int(most)]) => self.read(from, Ask::Chunk(usize::try_from((*most).max(1)).unwrap_or(usize::MAX))).await?,
            _ => return self.with(|it| it.call_decl(decl, args, at)),
        })
    }

    /// `Interp::builtin`, with those that let others go on.
    async fn builtin(&self, name: &str, mut args: Vec<Value>, e: &'a Expr) -> Result<Value, RuntimeError> {
        match (name, args.as_slice()) {
            ("sleep_ms", [Value::Int(ms)]) => {
                if cfg!(target_os = "wasi") && *ms > 0 {
                    return Err(self.with(|it| it.err(e.span, ErrorKind::Unsupported, NO_WASI_TIMER)));
                }
                self.sleep(*ms).await?;
                Ok(Value::Unit)
            }
            ("read_line" | "stdin_read_all", []) => {
                let stdin = self.with(|it| it.stdin.clone());
                let read = if name == "read_line" { trim_returns(self.read(&stdin, Ask::Line).await?) } else { self.read(&stdin, Ask::Rest).await? };
                self.with(|it| it.stdin_text(read, e.span))
            }
            // The thread is done since `spawn`. The others have a turn, as natively.
            ("thread_await", [Value::Thread(_)]) => {
                self.sleep(0).await?;
                Ok(Value::Unit)
            }
            ("port_send" | "port_take", [end, _, Value::Bool(true)]) => {
                let Value::Port(port) = deref_value(end.clone()) else { return self.with(|it| it.builtin(name, args, e)) };
                let v = args.swap_remove(1);
                if name == "port_send" { Ok(Value::Bool(self.port_put(&port, v).await?)) } else { Ok(port::maybe(self.port_get(&port).await?, v)) }
            }
            // The task gets the closure, and nobody else keeps what is in it.
            ("task_start", [_, lends]) => {
                let lends = *lends == Value::Bool(true);
                let task = self.start(args.swap_remove(0), e.span, lends, false).await;
                Ok(Value::Task(Rc::new(Handle { task, left: Some(self.turns.left.clone()) })))
            }
            ("task_attempt", [_]) => {
                let t = self.start(args.swap_remove(0), e.span, true, true).await;
                self.join(&t, -1).await?;
                let error = t.error.take();
                Ok(text(error.map_or(Vec::new(), |e| self.with(|it| it.told(&e)))))
            }
            ("task_finally", [work, cleanup]) => {
                let here = self.with(|it| it.own.mark());
                match self.run(work, e.span).await {
                    Ok(_) => self.run(cleanup, e.span).await.map(|_| Value::Unit),
                    Err(error) if self.catches(&error) => {
                        self.stop(here).await;
                        // The first error counts, and one in `cleanup` is forgotten.
                        match self.run(cleanup, e.span).await {
                            Err(again) if !self.catches(&again) => return Err(again),
                            Err(_) => self.stop(here).await,
                            Ok(_) => {}
                        }
                        Err(error)
                    }
                    // One that ends the program runs nothing more.
                    error => error,
                }
            }
            _ => self.with(|it| it.builtin(name, args, e)),
        }
    }

    // ---- Evaluation, as in `Interp`.

    fn block<'f>(&'f self, b: &'a Block, env: &'f mut Env<'a>) -> Later<'f, Flow> {
        Box::pin(async move {
            let open = self.with(|it| it.open(env));
            let mut result = Flow::Normal;
            for s in &b.stmts {
                let temps = self.with(|it| it.own.temps.len());
                let done = if self.waits.at(s) { self.stmt(s, env).await } else { self.with(|it| it.exec_stmt(s, env)) };
                let done = match done {
                    Err(e) if e.kind == ErrorKind::Jump => self.with(|it| it.own.jump.take()).unwrap_or(Flow::Normal),
                    done => done?,
                };
                self.drop_temps(temps).await?;
                if !matches!(done, Flow::Normal) {
                    result = done;
                    break;
                }
            }
            self.let_go(open.mark, env).await?;
            self.with(|it| it.close(open, env))?;
            Ok(result)
        })
    }

    /// `b`, which may not have to wait.
    async fn inner(&self, b: &'a Block, env: &mut Env<'a>) -> Result<Flow, RuntimeError> {
        if self.waits.at(b) { self.block(b, env).await } else { self.with(|it| it.exec_block(b, env)) }
    }

    /// The variables from number `from` on give up the tasks and inputs that they have, the last one first.
    /// That is before anything goes back to what a `&mut` is of: a task may still change it.
    async fn let_go(&self, from: usize, env: &mut Env<'a>) -> Result<(), RuntimeError> {
        for i in (from..env.slots.len()).rev() {
            if holds(&env.slots[i].1) {
                env.slots[i].1 = Value::Unit;
                self.settle().await?;
            }
        }
        Ok(())
    }

    /// The same for the values of the statement that no variable has.
    async fn drop_temps(&self, from: usize) -> Result<(), RuntimeError> {
        while self.with(|it| it.own.temps.len() > from && it.own.temps.pop().is_some()) {
            self.settle().await?;
        }
        self.settle().await
    }

    /// `v` has no name, and only a part of it is used, or it is lent. It is there until the
    /// statement ends.
    fn keep(&self, v: &Value) {
        if holds(v) {
            self.with(|it| it.own.temps.push(v.clone()));
        }
    }

    async fn stmt(&self, s: &'a Stmt, env: &mut Env<'a>) -> Result<Flow, RuntimeError> {
        match &s.kind {
            StmtKind::Let { name, ty, init, .. } => {
                let v = match (&init.kind, ty) {
                    (ExprKind::Borrow(place, m), _) => self.lent(place, *m, env).await?,
                    (_, Some(t)) => {
                        let v = self.value(init, env).await?;
                        self.with(|it| it.coerce(v, t, init.span))?
                    }
                    _ => self.value(init, env).await?,
                };
                env.insert(name.as_str(), v);
            }
            StmtKind::Assign { target, value } => {
                if let Some(more) = self.with(|it| it.grows(target, value, env)) {
                    let more = self.value(more, env).await?;
                    self.with(|it| it.grow(target, &more, value.span, env))?;
                    return Ok(Flow::Normal);
                }
                let v = self.value(value, env).await?;
                let frozen = self.with(|it| it.own.frozen.len());
                self.freeze(target, false, env).await?;
                self.with(|it| {
                    it.set(target, v, env)?;
                    it.own.frozen.truncate(frozen);
                    Ok(())
                })?;
            }
            StmtKind::Expr(e) => drop(self.value(e, env).await?),
            StmtKind::Give(e) => return Ok(Flow::Give(self.value(e, env).await?)),
            StmtKind::Return(Some(Expr { kind: ExprKind::Borrow(place, false), .. })) => {
                return Ok(Flow::Return(Value::Ref(Rc::new(RefCell::new(self.value(place, env).await?)))));
            }
            StmtKind::Return(Some(e)) => return Ok(Flow::Return(self.value(e, env).await?)),
            StmtKind::If { cond, then_block, else_block } => {
                if self.value(cond, env).await? == Value::Bool(true) {
                    return self.inner(then_block, env).await;
                }
                if let Some(b) = else_block {
                    return self.inner(b, env).await;
                }
            }
            StmtKind::While { cond, body, .. } => loop {
                let temps = self.with(|it| it.own.temps.len());
                let more = self.value(cond, env).await? == Value::Bool(true);
                self.drop_temps(temps).await?;
                if !more {
                    break;
                }
                match self.inner(body, env).await? {
                    Flow::Normal | Flow::Continue => {}
                    Flow::Break => break,
                    flow => return Ok(flow),
                }
            },
            StmtKind::Block(b) => return self.inner(b, env).await,
            StmtKind::Match { scrutinee, arms } => {
                let mut value = self.value(scrutinee, env).await?;
                let mark = env.mark();
                for arm in arms {
                    for p in patterns::Ways::of(arm) {
                        if !patterns::declare(&p, &value, env) {
                            continue;
                        }
                        if let Some(guard) = arm.guard() {
                            let temps = self.with(|it| it.own.temps.len());
                            let holds = self.value(guard, env).await? == Value::Bool(true);
                            self.drop_temps(temps).await?;
                            if !holds {
                                env.rewind(mark);
                                continue;
                            }
                        }
                        if self.waits.parts(s) {
                            patterns::take_bound(&mut value, &p);
                        }
                        let flow = self.inner(&arm.body, env).await?;
                        self.let_go(mark, env).await?;
                        env.rewind(mark);
                        return Ok(flow);
                    }
                }
                return Err(self.with(|it| it.no_arm(scrutinee)));
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue | StmtKind::Guard(_) => return self.with(|it| it.exec_stmt(s, env)),
        }
        Ok(Flow::Normal)
    }

    /// The value of `e`, which may not have to wait.
    async fn value(&self, e: &'a Expr, env: &mut Env<'a>) -> Result<Value, RuntimeError> {
        if self.waits.at(e) { self.expr(e, env).await } else { self.with(|it| it.eval(e, env)) }
    }

    async fn values(&self, es: &'a [Expr], env: &mut Env<'a>) -> Result<Vec<Value>, RuntimeError> {
        let mut out = Vec::with_capacity(es.len());
        for e in es {
            out.push(self.value(e, env).await?);
        }
        Ok(out)
    }

    fn expr<'f>(&'f self, e: &'a Expr, env: &'f mut Env<'a>) -> Later<'f, Value> {
        Box::pin(async move {
            match &e.kind {
                ExprKind::Value(b) => {
                    let flow = self.block(b, env).await?;
                    self.with(|it| it.given(flow, e))
                }
                ExprKind::Unary(op, x) => {
                    let v = self.value(x, env).await?;
                    self.with(|it| it.unary(*op, v, e))
                }
                // The left side decides, or the right one. That may not run, so what it has without
                // a name does not stay until the statement ends.
                ExprKind::Binary(op @ (BinOp::And | BinOp::Or), l, r) => {
                    let a = self.value(l, env).await?;
                    if a == Value::Bool(*op == BinOp::Or) {
                        return Ok(a);
                    }
                    let temps = self.with(|it| it.own.temps.len());
                    let b = self.value(r, env).await?;
                    self.drop_temps(temps).await?;
                    Ok(b)
                }
                ExprKind::Binary(op, l, r) => {
                    let a = self.value(l, env).await?;
                    let b = self.value(r, env).await?;
                    self.with(|it| it.binary(*op, a, b, e))
                }
                ExprKind::Cast(x, ty) => {
                    let v = self.value(x, env).await?;
                    self.with(|it| it.cast(v, ty, e.span))
                }
                ExprKind::Check(inner, ty) => match (&inner.kind, ty) {
                    (ExprKind::Binary(op, l, r), Type::U64) => {
                        let a = self.value(l, env).await?;
                        let b = self.value(r, env).await?;
                        self.with(|it| it.unsigned(*op, a, b, inner, e))
                    }
                    (ExprKind::Unary(UnOp::Neg, x), Type::U64) => {
                        let v = self.value(x, env).await?;
                        self.with(|it| it.unsigned(BinOp::Sub, Value::Int(0), v, inner, e))
                    }
                    _ => {
                        let v = self.value(inner, env).await?;
                        self.with(|it| it.fits(v, ty, e))
                    }
                },
                ExprKind::ArrayLit(es) => Ok(Value::Array(self.values(es, env).await?)),
                ExprKind::TupleLit(es) => Ok(Value::Tuple(self.values(es, env).await?)),
                ExprKind::ArrayRepeat(x, n) => Ok(Value::Array(vec![self.value(x, env).await?; *n])),
                ExprKind::StructLit(name, _, fields) => {
                    let decl = self.with(|it| it.fields_of(name, e))?;
                    let mut vals = vacant_fields(&decl);
                    for (i, (field, init)) in fields.iter().enumerate() {
                        let at = self.with(|it| it.field_at(&decl, i, field, e))?;
                        let ty = &decl[at].1;
                        let v = match (&init.kind, ty) {
                            (ExprKind::Borrow(place, m), Type::Ref(..)) => self.lent(place, *m, env).await?,
                            _ => self.value(init, env).await?,
                        };
                        vals[at].1 = self.with(|it| it.coerce(v, ty, e.span))?;
                    }
                    Ok(Value::Struct(Rc::new(StructData { name: name.as_str().into(), fields: vals })))
                }
                // Where a variable is read, only the indexes on the way can wait.
                ExprKind::Index(..) | ExprKind::Field(..) if root_name(e).is_some() => {
                    let frozen = self.with(|it| it.own.frozen.len());
                    self.freeze(e, false, env).await?;
                    self.with(|it| {
                        let v = it.eval(e, env)?;
                        it.own.frozen.truncate(frozen);
                        Ok(v)
                    })
                }
                ExprKind::Index(base, idx) => {
                    let b = self.value(base, env).await?;
                    self.keep(&b);
                    let i = self.value(idx, env).await?;
                    self.with(|it| {
                        let i = it.index_int(&i, idx, e)?;
                        it.element(b, i, e)
                    })
                }
                ExprKind::Field(base, field) => {
                    let b = self.value(base, env).await?;
                    self.keep(&b);
                    self.with(|it| it.part(b, field, e))
                }
                ExprKind::Call(name, args) => self.call(name, args, e, env).await,
                ExprKind::MethodCall(base, name, args) => self.method(base, name, args, e, env).await,
                ExprKind::CallValue(f, args) => {
                    let f = self.value(f, env).await?;
                    self.invoke(f, args, e.span, env).await
                }
                // The rest has no parts that are evaluated here.
                _ => self.with(|it| it.eval(e, env)),
            }
        })
    }

    fn freeze<'f>(&'f self, place: &'a Expr, all: bool, env: &'f mut Env<'a>) -> Later<'f, ()> {
        Box::pin(async move {
            if !self.waits.at(place) || root_name(place).is_none() {
                return self.with(|it| it.freeze(place, all, env));
            }
            let all = all || order_shows(place);
            match &place.kind {
                ExprKind::Field(base, _) => self.freeze(base, all, env).await,
                ExprKind::Index(base, idx) => {
                    self.freeze(base, all, env).await?;
                    if self.with(|it| it.freezes(idx, all)) {
                        let v = self.value(idx, env).await?;
                        self.with(|it| it.own.frozen.push((address(&**idx), v)));
                    }
                    Ok(())
                }
                _ => Ok(()),
            }
        })
    }

    /// `&place` or `&mut place` for a variable or a field.
    async fn lent(&self, place: &'a Expr, m: bool, env: &mut Env<'a>) -> Result<Value, RuntimeError> {
        let frozen = self.with(|it| it.own.frozen.len());
        self.freeze(place, m, env).await?;
        let v = self.value(place, env).await?;
        Ok(self.with(|it| it.lent(place, m, v, frozen, env)))
    }

    async fn args(&self, args: &'a [Expr], refs: Option<&[bool]>, env: &mut Env<'a>, given: &mut Given<'a>) -> Result<(), RuntimeError> {
        for (i, a) in args.iter().enumerate() {
            match &a.kind {
                ExprKind::Borrow(place, m) if self.waits.at(a) => {
                    self.freeze(place, *m, env).await?;
                    let v = self.value(place, env).await?;
                    if root_name(place).is_none() {
                        self.keep(&v);
                    }
                    given.lend(place, *m, v);
                }
                _ if self.waits.at(a) => given.vals.push(self.expr(a, env).await?),
                _ => self.with(|it| it.eval_arg(a, refs.is_some_and(|r| r.get(i) == Some(&true)), env, given))?,
            }
        }
        Ok(())
    }

    async fn call(&self, name: &'a str, args: &'a [Expr], e: &'a Expr, env: &mut Env<'a>) -> Result<Value, RuntimeError> {
        if let Some(f @ Value::Closure(_)) = env.get(name) {
            let f = f.clone();
            return self.invoke(f, args, e.span, env).await;
        }
        let decl = self.with(|it| it.fns.get(name).copied());
        let frozen = self.with(|it| it.own.frozen.len());
        let result = match (decl, name, args) {
            (None, "spawn", [work]) => {
                let f = self.value(work, env).await?;
                self.with(|it| it.spawn(f, work, e.span))?
            }
            (None, "assert", [ok, message]) => {
                let ok = self.value(ok, env).await?;
                let message = if ok == Value::Bool(true) { Value::Unit } else { self.value(message, env).await? };
                self.builtin(name, vec![ok, message], e).await?
            }
            (None, "buffer_grow", [b, n, x]) => {
                let b = self.value(b, env).await?;
                let n = self.value(n, env).await?;
                let vacant = self.with(|it| it.vacant.get(&address(e)).cloned());
                let x = if let Some(x) = vacant { x } else { self.value(x, env).await? };
                self.builtin(name, vec![b, n, x], e).await?
            }
            _ => {
                let refs = self.with(|it| it.ref_params.get(name).cloned());
                let mut given = Given::default();
                self.args(args, refs.as_ref().map(|r| r.as_slice()), env, &mut given).await?;
                let result = match decl {
                    Some(decl) => self.call_fn(decl, given.vals, e.span).await?,
                    None => self.builtin(name, given.vals, e).await?,
                };
                self.with(|it| it.write_back(given.back, env))?;
                result
            }
        };
        self.with(|it| it.own.frozen.truncate(frozen));
        Ok(result)
    }

    async fn method(&self, base: &'a Expr, name: &str, args: &'a [Expr], e: &'a Expr, env: &mut Env<'a>) -> Result<Value, RuntimeError> {
        let frozen = self.with(|it| it.own.frozen.len());
        self.freeze(base, true, env).await?;
        let v = self.value(base, env).await?;
        let decl = self.with(|it| it.method_of(&v, name, e))?;
        let refs = self.with(|it| it.ref_params.get(&decl.name).cloned());
        let mut given = Given::default();
        match decl.params.first() {
            // One without a name goes away with the call.
            Some((_, Type::Ref(_, m))) => given.lend(base, *m, v),
            _ => given.vals.push(v),
        }
        self.args(args, refs.as_ref().and_then(|r| r.get(1..)), env, &mut given).await?;
        let result = self.call_fn(decl, given.vals, e.span).await?;
        self.with(|it| {
            it.write_back(given.back, env)?;
            it.own.frozen.truncate(frozen);
            Ok(result)
        })
    }

    fn call_fn<'f>(&'f self, decl: &'a FnDecl, args: Vec<Value>, at: Span) -> Later<'f, Value> {
        Box::pin(async move {
            if !self.waits.at(decl) {
                return self.with(|it| it.call_decl(decl, args, at));
            }
            if decl.is_extern {
                return self.task_fn(decl, args, at).await;
            }
            let mut env = self.with(|it| it.enter(decl, args, at))?;
            let frozen = self.with(|it| std::mem::take(&mut it.own.frozen));
            let flow = self.inner(&decl.body, &mut env).await?;
            let result = self.with(|it| {
                it.own.frozen = frozen;
                it.leave(decl, flow, &mut env, at)
            })?;
            self.let_go(0, &mut env).await?;
            // What it was lent may be gone with it.
            self.with(|it| it.recycle(env));
            self.settle().await?;
            Ok(result)
        })
    }

    async fn invoke(&self, f: Value, args: &'a [Expr], at: Span, env: &mut Env<'a>) -> Result<Value, RuntimeError> {
        let (data, code) = self.with(|it| it.closure(&f, at))?;
        let frozen = self.with(|it| it.own.frozen.len());
        let mut given = Given::default();
        self.args(args, Some(&code.refs), env, &mut given).await?;
        let result = self.run_closure(&data, &code, given.vals, at).await?;
        self.with(|it| {
            it.write_back(given.back, env)?;
            it.own.frozen.truncate(frozen);
            Ok(result)
        })
    }

    /// Calls a closure that takes nothing.
    async fn run(&self, f: &Value, at: Span) -> Result<Value, RuntimeError> {
        let (data, code) = self.with(|it| it.closure(f, at))?;
        self.run_closure(&data, &code, Vec::new(), at).await
    }

    async fn run_closure(&self, data: &ClosureData, code: &Code<'a>, args: Vec<Value>, at: Span) -> Result<Value, RuntimeError> {
        if !code.waits {
            return self.with(|it| it.run_closure(data, code, args, at));
        }
        let mut env = self.with(|it| it.enter_closure(data, code, args, at))?;
        let frozen = self.with(|it| std::mem::take(&mut it.own.frozen));
        let flow = self.block(&code.cl.body, &mut env).await;
        let result = self.with(|it| {
            it.own.frozen = frozen;
            it.leave_closure(flow)
        })?;
        self.let_go(0, &mut env).await?;
        drop(env);
        self.settle().await?;
        Ok(result)
    }
}
