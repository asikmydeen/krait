// What Saanru and Rust hand each other: the module `saanru` of what `src/glue.rs` writes.
//
// A value of Saanru has a type here with the same layout in memory, such as `Text` for a
// `String`. `Take` makes a value of Rust from one, and `Give` one of whatever a function
// returns, so that rustc finds the way from the one to the other.
use std::any::Any;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::ffi::c_void;
use std::fmt::Display;
use std::hash::{BuildHasher, Hash};
use std::marker::PhantomData;
use std::mem::{align_of, size_of, ManuallyDrop, MaybeUninit};
use std::panic::{catch_unwind, set_hook, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::atomic::{AtomicU8, Ordering::{AcqRel, Acquire}};
use std::sync::Arc;
use std::time::Duration;

extern "C" {
    fn saanru_rust_alloc(bytes: i64) -> *mut c_void;
    fn saanru_rust_keep(env: *mut c_void);
    fn saanru_rust_let_go(env: *mut c_void, drop: *const c_void);
    fn saanru_rust_own(owners: *mut c_void);
    fn saanru_rust_print(text: *const u8, len: usize);
    fn saanru_rust_disown(owners: *mut c_void, value: *mut c_void, drop: unsafe fn(*mut c_void));
    fn saanru_rust_failed(name: *const u8, text: *const u8, len: i64);
    fn saanru_rust_stop(name: *const u8, text: *const u8, len: i64) -> !;
    fn saanru_rust_here(task: *mut *mut c_void) -> bool;
    fn saanru_rust_ring(task: *const *mut c_void);
    fn saanru_rust_rest(state: *mut u8) -> bool;
    fn saanru_rust_stopped();
    fn saanru_rust_visit(run: unsafe extern "C-unwind" fn(*mut c_void), frame: *mut c_void) -> bool;
}

pub trait Take<K>: Sized {
    /// # Safety
    /// `k` is a value of Saanru, which keeps it.
    unsafe fn take(k: &K) -> Self;
}
pub trait Give<K> {
    fn give(self) -> K;
}

/// An error with any text. `?` makes one of every other.
pub struct Error(pub String);
impl<E: Display> From<E> for Error {
    fn from(e: E) -> Error {
        Error(format!("{e:#}"))
    }
}

// ---- Calls. A panic says what it was here, and is a run-time error of Saanru once the function
// has returned: an error of Saanru must not jump over what Rust has on the stack.
thread_local!(static LAST: RefCell<String> = const { RefCell::new(String::new()) });

#[no_mangle]
pub extern "C" fn saanru_rust_begin() {
    set_hook(Box::new(|info| {
        let what = info.payload();
        let text = what.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| what.downcast_ref::<String>().cloned());
        // What is wrong in this file is wrong with a value that it was given.
        let at = info.location().filter(|l| !l.file().ends_with("bindings.rs"));
        let at = at.map_or(String::new(), |l| format!(" ({}:{})", l.file(), l.line()));
        LAST.with(|last| *last.borrow_mut() = text.unwrap_or_else(|| "a panic".to_string()) + &at);
    }));
}

/// # Safety
/// `name` ends with a zero, and zeros are a `K`: it is that after a panic, but nobody looks at it.
pub unsafe fn value<K>(name: &'static [u8], f: impl FnOnce() -> K) -> K {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(k) => k,
        Err(what) => {
            wrong(name, what, false);
            MaybeUninit::zeroed().assume_init()
        }
    }
}
/// # Safety
/// As `value`, and there is room for the result at `out`.
pub unsafe fn run<K>(name: &'static [u8], out: *mut K, f: impl FnOnce() -> K) {
    if let Err(what) = catch_unwind(AssertUnwindSafe(|| out.write(f()))) {
        wrong(name, what, false);
    }
}
/// # Safety
/// As `run`.
pub unsafe fn try_run<K>(name: &'static [u8], out: *mut Outcome<K>, f: impl FnOnce() -> Outcome<K>) {
    if let Err(what) = catch_unwind(AssertUnwindSafe(|| out.write(f()))) {
        if let Some(text) = wrong(name, what, true) {
            out.write(Outcome { tag: 1, value: Either { bad: ManuallyDrop::new(text.give()) } })
        }
    }
}
/// Tells C why a function has no result. Where the result can say so, that is the text of an
/// error that has escaped, and C hears nothing of it.
#[cold]
unsafe fn wrong(name: &'static [u8], what: Box<dyn Any + Send>, says: bool) -> Option<String> {
    if what.is::<Failed>() {
        return None;
    }
    if what.is::<Stopped>() {
        saanru_rust_stopped();
        return None;
    }
    let text = match what.downcast::<Escaped>() {
        Ok(e) if says => return Some(e.0),
        Ok(e) => e.0,
        Err(_) => LAST.with(|last| std::mem::take(&mut *last.borrow_mut())),
    };
    // This need not come back, and then nothing is dropped.
    let text = ManuallyDrop::new(text);
    saanru_rust_failed(name.as_ptr(), text.as_ptr(), text.len() as i64);
    drop(ManuallyDrop::into_inner(text));
    None
}

/// A function of Saanru that Rust called has failed, and C knows how.
struct Failed;

/// Calls a function of Saanru in a program that catches run-time errors. One of those is a panic
/// for the crate that called, and the error again when Rust has left the stack.
///
/// # Safety
/// `call` is a call of C and nothing else: it can end without a return, and nothing is dropped then.
pub unsafe fn called<R, F: FnOnce() -> R + Copy>(call: F) -> R {
    struct Frame<R, F> {
        call: F,
        result: MaybeUninit<R>,
    }
    unsafe extern "C-unwind" fn run<R, F: FnOnce() -> R + Copy>(frame: *mut c_void) {
        let frame = frame as *mut Frame<R, F>;
        (*frame).result.write(((*frame).call)());
    }
    let mut frame = Frame { call, result: MaybeUninit::uninit() };
    if !saanru_rust_visit(run::<R, F>, &mut frame as *mut Frame<R, F> as *mut c_void) {
        std::panic::resume_unwind(Box::new(Failed))
    }
    frame.result.assume_init()
}

/// Where `print!` and `println!` in the program go, so that what Saanru prints is in order.
pub fn print(text: std::fmt::Arguments) {
    struct Out;
    impl std::fmt::Write for Out {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            unsafe { saanru_rust_print(s.as_ptr(), s.len()) };
            Ok(())
        }
    }
    let _ = std::fmt::Write::write_fmt(&mut Out, text);
}

// ---- Futures. The task that calls a function which gives one polls it on its own stack, and
// the other tasks go on while it is not done. What it waits for is up to its crate: tokio has
// a thread of its own for that.
const POLLED: u8 = 0;
const CALLED: u8 = 1;
const WAITS: u8 = 2;

/// What a waker calls. It can do so from any thread, at any time, and long after the end.
struct Bell {
    state: AtomicU8,
    to: Sleeper,
}
enum Sleeper {
    /// The loop and the task in it.
    Task([*mut c_void; 2]),
    /// A program without tasks has nothing else to do.
    Thread(std::thread::Thread),
}
unsafe impl Send for Bell {}
unsafe impl Sync for Bell {}
impl std::task::Wake for Bell {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref()
    }
    fn wake_by_ref(self: &Arc<Self>) {
        if self.state.swap(CALLED, AcqRel) == WAITS {
            match &self.to {
                Sleeper::Task(to) => unsafe { saanru_rust_ring(to.as_ptr()) },
                Sleeper::Thread(thread) => thread.unpark(),
            }
        }
    }
}

/// The task has to stop: the one whose variables it uses has failed.
struct Stopped;

/// What `future` gives in the end.
pub fn wait<F: std::future::Future>(future: F) -> F::Output {
    inside();
    let mut future = std::pin::pin!(future);
    let mut task = [std::ptr::null_mut(); 2];
    let to = if unsafe { saanru_rust_here(task.as_mut_ptr()) } { Sleeper::Task(task) } else { Sleeper::Thread(std::thread::current()) };
    let bell = Arc::new(Bell { state: AtomicU8::new(POLLED), to });
    let waker = bell.clone().into();
    let mut context = std::task::Context::from_waker(&waker);
    loop {
        if let std::task::Poll::Ready(x) = future.as_mut().poll(&mut context) {
            return x;
        }
        match &bell.to {
            Sleeper::Task(_) => {
                if !unsafe { saanru_rust_rest(bell.state.as_ptr()) } {
                    std::panic::resume_unwind(Box::new(Stopped))
                }
            }
            Sleeper::Thread(_) => {
                if bell.state.compare_exchange(POLLED, WAITS, AcqRel, Acquire).is_ok() {
                    while bell.state.load(Acquire) == WAITS {
                        std::thread::park();
                    }
                }
            }
        }
        bell.state.swap(POLLED, AcqRel);
    }
}

/// `saanru_settled!(e)` is what `e` gives in the end if it is a future, and `e` otherwise.
pub struct Given<T>(pub Cell<Option<T>>);
pub trait AsFuture {
    type Out;
    fn settled(&self) -> Self::Out;
}
impl<F: std::future::Future> AsFuture for Given<F> {
    type Out = F::Output;
    fn settled(&self) -> F::Output {
        wait(self.0.take().unwrap())
    }
}
pub trait AsItIs {
    type Out;
    fn settled(&self) -> Self::Out;
}
impl<T> AsItIs for &Given<T> {
    type Out = T;
    fn settled(&self) -> T {
        self.0.take().unwrap()
    }
}

#[cfg(not(saanru_tokio))]
pub fn inside() {}
/// From now on, what uses tokio finds a runtime of it on this thread.
#[cfg(saanru_tokio)]
pub fn inside() {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    // The threads of a runtime are not there after a `fork`, so each process has its own.
    static PROCESS: AtomicU32 = AtomicU32::new(1);
    static MADE: std::sync::Mutex<(u32, Option<tokio::runtime::Handle>)> = std::sync::Mutex::new((0, None));
    thread_local!(static ENTERED: Cell<u32> = const { Cell::new(0) });
    let process = PROCESS.load(Relaxed);
    if ENTERED.replace(process) == process {
        return;
    }
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if made.0 != process {
        #[cfg(unix)]
        if made.0 == 0 {
            extern "C" {
                fn pthread_atfork(before: Option<extern "C" fn()>, after: Option<extern "C" fn()>, child: Option<extern "C" fn()>) -> std::ffi::c_int;
            }
            extern "C" fn forked() {
                PROCESS.fetch_add(1, Relaxed);
            }
            unsafe { pthread_atfork(None, None, Some(forked)) };
        }
        *made = (process, Some(started()));
    }
    std::mem::forget(made.1.as_ref().unwrap().enter());
}
/// With `rt-multi-thread` there are threads for what is spawned.
#[cfg(saanru_tokio_threads)]
fn started() -> tokio::runtime::Handle {
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let handle = runtime.handle().clone();
    std::mem::forget(runtime);
    handle
}
#[cfg(all(saanru_tokio, not(saanru_tokio_threads)))]
fn started() -> tokio::runtime::Handle {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let handle = runtime.handle().clone();
    std::thread::Builder::new().name("tokio".into()).spawn(move || runtime.block_on(std::future::pending::<()>())).unwrap();
    handle
}

// ---- Numbers. A narrow one takes 64 bits unless it is in a `Vec`.
#[repr(transparent)]
pub struct Narrow<T>(i64, PhantomData<T>);
#[repr(transparent)]
pub struct Unit(i64);
impl Give<Unit> for () {
    fn give(self) -> Unit {
        Unit(0)
    }
}
impl Take<Unit> for () {
    unsafe fn take(_: &Unit) {}
}
fn fits<T>(x: Option<T>, from: impl Display) -> T {
    x.unwrap_or_else(|| panic!("{from} does not fit in `{}`", std::any::type_name::<T>()))
}
macro_rules! from_every_integer { ($($t:ty)*) => { $(
    impl Give<i64> for $t { fn give(self) -> i64 { fits(i64::try_from(self).ok(), self) } }
    impl Give<u64> for $t { fn give(self) -> u64 { fits(u64::try_from(self).ok(), self) } }
    impl<T: TryFrom<$t> + Into<i64>> Give<Narrow<T>> for $t {
        fn give(self) -> Narrow<T> { Narrow(fits(T::try_from(self).ok(), self).into(), PhantomData) }
    }
)* } }
from_every_integer!(i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize);
macro_rules! as_they_are { ($($t:ty)*) => { $(
    impl Give<$t> for $t { fn give(self) -> $t { self } }
    impl Take<$t> for $t { unsafe fn take(k: &$t) -> $t { *k } }
)* } }
as_they_are!(i8 i16 i32 u8 u16 u32 f32 f64 bool);
macro_rules! narrow { ($($t:ty)*) => { $(
    impl Take<Narrow<$t>> for $t { unsafe fn take(k: &Narrow<$t>) -> $t { k.0 as $t } }
)* } }
narrow!(i8 i16 i32 u8 u16 u32);
impl Take<i64> for i64 { unsafe fn take(k: &i64) -> i64 { *k } }
impl Take<u64> for u64 { unsafe fn take(k: &u64) -> u64 { *k } }
impl Give<f64> for f32 { fn give(self) -> f64 { self.into() } }
macro_rules! from_i64 { ($($t:ty)*) => { $(
    impl Take<i64> for $t { unsafe fn take(k: &i64) -> $t { fit(*k) } }
)* } }
from_i64!(isize usize i128 u128);
/// Seconds.
impl Take<f64> for Duration { unsafe fn take(k: &f64) -> Duration { seconds(*k) } }
impl Give<f64> for Duration { fn give(self) -> f64 { self.as_secs_f64() } }
/// -1, 0 or 1.
impl Give<i64> for Ordering { fn give(self) -> i64 { self as i64 } }

// What the modules for crates convert with: see `src/packages/crates.rs`.
pub fn fit<T: TryFrom<i64>>(x: i64) -> T {
    fits(T::try_from(x).ok(), x)
}
pub fn count<T: TryInto<i64> + Display + Copy>(x: T) -> i64 {
    fits(x.try_into().ok(), x)
}
pub fn seconds(x: f64) -> Duration {
    Duration::try_from_secs_f64(x).unwrap_or_else(|_| panic!("{x} seconds are no duration"))
}
pub fn letter(s: &str) -> char {
    let mut all = s.chars();
    match (all.next(), all.next()) {
        (Some(c), None) => c,
        _ => panic!("expected one character, found `{s}`"),
    }
}
pub fn sized<T: Copy, const N: usize>(x: &[T]) -> [T; N] {
    x.try_into().unwrap_or_else(|_| panic!("expected {N} values, found {}", x.len()))
}
/// The array that a list is.
pub fn exactly<'a, T, A: ?Sized>(x: &'a [T]) -> &'a A
where
    &'a A: TryFrom<&'a [T]>,
{
    let n = x.len();
    x.try_into().unwrap_or_else(|_| panic!("a list of {n} values has the wrong length for `{}`", std::any::type_name::<A>()))
}
pub fn copied<'a, T, A: Clone + 'a>(x: &'a [T]) -> A
where
    &'a A: TryFrom<&'a [T]>,
{
    exactly::<T, A>(x).clone()
}
/// The same to be changed there.
pub fn exact<'a, T, A: ?Sized>(x: &'a mut [T]) -> &'a mut A
where
    &'a mut A: TryFrom<&'a mut [T]>,
{
    let n = x.len();
    x.try_into().unwrap_or_else(|_| panic!("a list of {n} values has the wrong length for `{}`", std::any::type_name::<A>()))
}
/// The error of a function of Saanru, which leaves the crate that called it like a panic.
struct Escaped(String);
pub fn escape(text: String) -> ! {
    std::panic::resume_unwind(Box::new(Escaped(text)))
}
pub fn parsed<T: std::str::FromStr>(s: &str) -> T {
    s.parse().unwrap_or_else(|_| panic!("`{s}` is no `{}`", std::any::type_name::<T>()))
}
/// `saanru_said!(e)` is the text of an error, which may only have one for its programmer.
pub struct Said<'a, E>(pub &'a E);
pub trait ByDisplay {
    fn said(&self) -> Error;
}
impl<E: Display> ByDisplay for &Said<'_, E> {
    fn said(&self) -> Error {
        Error(format!("{:#}", self.0))
    }
}
/// With what led to it, as far as its own text leaves that out.
pub trait BySource {
    fn said(&self) -> Error;
}
impl<E: std::error::Error> BySource for &&Said<'_, E> {
    fn said(&self) -> Error {
        let mut text = self.0.to_string();
        let mut next = self.0.source();
        while let Some(e) = next {
            let more = e.to_string();
            if !text.contains(&more) {
                text = format!("{text}: {more}");
            }
            next = e.source();
        }
        Error(text)
    }
}
impl Said<'_, Error> {
    pub fn said(&self) -> Error {
        Error(self.0 .0.clone())
    }
}
pub trait ByDebug {
    fn said(&self) -> Error;
}
impl<E: std::fmt::Debug> ByDebug for Said<'_, E> {
    fn said(&self) -> Error {
        Error(format!("{:?}", self.0))
    }
}

// ---- Text.
unsafe fn read<'a>(ptr: *const u8, len: i64) -> &'a str {
    if len == 0 {
        return "";
    }
    std::str::from_utf8(std::slice::from_raw_parts(ptr, len as usize)).unwrap_or_else(|_| panic!("a text that is no UTF-8; take it as `&Vec<u8>`"))
}
/// `str`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Str {
    ptr: *const u8,
    len: i64,
}
impl Str {
    pub fn of(s: &str) -> Str {
        Str { ptr: s.as_ptr(), len: s.len() as i64 }
    }
    pub unsafe fn read<'a>(&self) -> &'a str {
        read(self.ptr, self.len)
    }
}
/// `String`
#[repr(C)]
pub struct Text {
    ptr: *mut u8,
    len: i64,
}
impl Text {
    pub unsafe fn read<'a>(&self) -> &'a str {
        read(self.ptr, self.len)
    }
}
impl Take<Text> for String {
    unsafe fn take(k: &Text) -> String {
        k.read().to_owned()
    }
}
impl Give<Text> for &str {
    fn give(self) -> Text {
        let n = self.len();
        unsafe {
            let ptr = saanru_rust_alloc(n.max(1) as i64) as *mut u8;
            ptr.copy_from_nonoverlapping(self.as_ptr(), n);
            Text { ptr, len: n as i64 }
        }
    }
}
macro_rules! as_text { ($([$($p:tt)*] $t:ty)*) => { $(
    impl<$($p)*> Give<Text> for $t { fn give(self) -> Text { let s: &str = &self; s.give() } }
)* } }
as_text!([] String ['a] &'a String ['a] Cow<'a, str> [] Box<str> [] std::rc::Rc<str> [] std::sync::Arc<str> ['a] &'a &'a str);
impl Give<Text> for char {
    fn give(self) -> Text {
        let mut bytes = [0; 4];
        let s: &str = self.encode_utf8(&mut bytes);
        s.give()
    }
}
macro_rules! lossy { ($($t:ty)*) => { $(
    impl Give<Text> for $t { fn give(self) -> Text { self.to_string_lossy().give() } }
)* } }
lossy!(std::path::PathBuf &std::path::Path std::ffi::OsString &std::ffi::OsStr);
macro_rules! from_text { ($($t:ty)*) => { $(
    impl Take<Text> for $t { unsafe fn take(k: &Text) -> $t { k.read().into() } }
)* } }
from_text!(Box<str> Rc<str> std::sync::Arc<str> std::path::PathBuf std::ffi::OsString);
impl Take<Text> for char {
    unsafe fn take(k: &Text) -> char {
        letter(k.read())
    }
}
impl Take<Text> for Cow<'static, str> {
    unsafe fn take(k: &Text) -> Self {
        Cow::Owned(k.read().to_owned())
    }
}

// ---- Lists.
/// `Vec`
#[repr(C)]
pub struct List<T> {
    data: *mut T,
    room: i64,
    len: i64,
    cap: i64,
}
impl<T> List<T> {
    pub unsafe fn slice<'a>(&self) -> &'a [T] {
        if self.len == 0 { &[] } else { std::slice::from_raw_parts(self.data, self.len as usize) }
    }
    pub unsafe fn slice_mut<'a>(&self) -> &'a mut [T] {
        if self.len == 0 { &mut [] } else { std::slice::from_raw_parts_mut(self.data, self.len as usize) }
    }
}
fn list<K, T: Give<K>>(items: impl ExactSizeIterator<Item = T>) -> List<K> {
    let n = items.len();
    if n == 0 {
        return List { data: std::ptr::null_mut(), room: 0, len: 0, cap: 0 };
    }
    unsafe {
        let data = saanru_rust_alloc((n * size_of::<K>()) as i64) as *mut K;
        for (i, x) in items.enumerate() {
            data.add(i).write(x.give());
        }
        List { data, room: n as i64, len: n as i64, cap: n as i64 }
    }
}
impl<K, T: Take<K>> Take<List<K>> for Vec<T> {
    unsafe fn take(k: &List<K>) -> Self {
        k.slice().iter().map(|x| T::take(x)).collect()
    }
}
impl<K, T: Give<K>> Give<List<K>> for Vec<T> {
    fn give(self) -> List<K> {
        list(self.into_iter())
    }
}
impl<K, T: Take<K>> Take<List<K>> for VecDeque<T> {
    unsafe fn take(k: &List<K>) -> Self {
        k.slice().iter().map(|x| T::take(x)).collect()
    }
}
impl<K, T: Give<K>> Give<List<K>> for VecDeque<T> {
    fn give(self) -> List<K> {
        list(self.into_iter())
    }
}
impl<K, T: Give<K>, const N: usize> Give<List<K>> for [T; N] {
    fn give(self) -> List<K> {
        list(self.into_iter())
    }
}
impl<K, T: Give<K> + Clone> Give<List<K>> for &[T] {
    fn give(self) -> List<K> {
        list(self.iter().cloned())
    }
}
impl<K, T: Give<K> + Clone> Give<List<K>> for &Vec<T> {
    fn give(self) -> List<K> {
        list(self.iter().cloned())
    }
}
impl<K, T: Give<K>> Give<List<K>> for Box<[T]> {
    fn give(self) -> List<K> {
        list(self.into_vec().into_iter())
    }
}
impl<K, T: Take<K>, const N: usize> Take<[K; N]> for [T; N] {
    unsafe fn take(k: &[K; N]) -> Self {
        std::array::from_fn(|i| T::take(&k[i]))
    }
}
impl<K, T: Give<K>, const N: usize> Give<[K; N]> for [T; N] {
    fn give(self) -> [K; N] {
        self.map(Give::give)
    }
}

/// `Map`. Saanru makes the table when it has the value.
#[repr(C)]
pub struct Dict<K, V> {
    keys: List<K>,
    values: List<V>,
    table: List<i64>,
}
/// `Set`
#[repr(C)]
pub struct Items<K>(Dict<K, bool>);
fn dict<K, V, A: Give<K>, B: Give<V>>(items: impl Iterator<Item = (A, B)>) -> Dict<K, V> {
    let (keys, values): (Vec<A>, Vec<B>) = items.unzip();
    Dict { keys: keys.give(), values: values.give(), table: list::<i64, i64>(std::iter::empty()) }
}
impl<K, V, A: Take<K> + Eq + Hash, B: Take<V>> Take<Dict<K, V>> for HashMap<A, B> {
    unsafe fn take(k: &Dict<K, V>) -> Self {
        k.keys.slice().iter().zip(k.values.slice()).map(|(a, b)| (A::take(a), B::take(b))).collect()
    }
}
impl<K, V, A: Give<K>, B: Give<V>, S: BuildHasher> Give<Dict<K, V>> for HashMap<A, B, S> {
    fn give(self) -> Dict<K, V> {
        dict(self.into_iter())
    }
}
impl<K, V, A: Take<K> + Ord, B: Take<V>> Take<Dict<K, V>> for BTreeMap<A, B> {
    unsafe fn take(k: &Dict<K, V>) -> Self {
        k.keys.slice().iter().zip(k.values.slice()).map(|(a, b)| (A::take(a), B::take(b))).collect()
    }
}
impl<K, V, A: Give<K>, B: Give<V>> Give<Dict<K, V>> for BTreeMap<A, B> {
    fn give(self) -> Dict<K, V> {
        dict(self.into_iter())
    }
}
impl<K, A: Take<K> + Eq + Hash> Take<Items<K>> for HashSet<A> {
    unsafe fn take(k: &Items<K>) -> Self {
        k.0.keys.slice().iter().map(|a| A::take(a)).collect()
    }
}
impl<K, A: Give<K>, S: BuildHasher> Give<Items<K>> for HashSet<A, S> {
    fn give(self) -> Items<K> {
        Items(dict(self.into_iter().map(|a| (a, true))))
    }
}
impl<K, A: Take<K> + Ord> Take<Items<K>> for BTreeSet<A> {
    unsafe fn take(k: &Items<K>) -> Self {
        k.0.keys.slice().iter().map(|a| A::take(a)).collect()
    }
}
impl<K, A: Give<K>> Give<Items<K>> for BTreeSet<A> {
    fn give(self) -> Items<K> {
        Items(dict(self.into_iter().map(|a| (a, true))))
    }
}

macro_rules! tuples { ($($name:ident: $($k:ident $t:ident $i:tt),*;)*) => { $(
    #[repr(C)] pub struct $name<$($k),*>($($k),*);
    impl<$($k, $t: Take<$k>),*> Take<$name<$($k),*>> for ($($t,)*) { unsafe fn take(k: &$name<$($k),*>) -> Self { ($($t::take(&k.$i),)*) } }
    impl<$($k, $t: Give<$k>),*> Give<$name<$($k),*>> for ($($t,)*) { fn give(self) -> $name<$($k),*> { $name($(self.$i.give()),*) } }
)* } }
tuples! {
    Tuple1: A Ra 0;
    Tuple2: A Ra 0, B Rb 1;
    Tuple3: A Ra 0, B Rb 1, C Rc 2;
    Tuple4: A Ra 0, B Rb 1, C Rc 2, D Rd 3;
    Tuple5: A Ra 0, B Rb 1, C Rc 2, D Rd 3, E Re 4;
    Tuple6: A Ra 0, B Rb 1, C Rc 2, D Rd 3, E Re 4, F Rf 5;
}

// ---- `Maybe` and `Result`.
#[repr(C)]
pub struct Maybe<T> {
    tag: u32,
    value: MaybeUninit<T>,
}
impl<K, T: Take<K>> Take<Maybe<K>> for Option<T> {
    unsafe fn take(k: &Maybe<K>) -> Self {
        if k.tag == 0 { Some(T::take(k.value.assume_init_ref())) } else { None }
    }
}
impl<K, T: Give<K>> Give<Maybe<K>> for Option<T> {
    fn give(self) -> Maybe<K> {
        match self {
            Some(x) => Maybe { tag: 0, value: MaybeUninit::new(x.give()) },
            None => Maybe { tag: 1, value: MaybeUninit::zeroed() },
        }
    }
}
#[repr(C)]
pub union Either<T> {
    good: ManuallyDrop<T>,
    bad: ManuallyDrop<Text>,
}
#[repr(C)]
pub struct Outcome<T> {
    tag: u32,
    value: Either<T>,
}
impl<K, T: Take<K>> Take<Outcome<K>> for Result<T, String> {
    unsafe fn take(k: &Outcome<K>) -> Self {
        if k.tag == 0 { Ok(T::take(&k.value.good)) } else { Err(String::take(&*k.value.bad)) }
    }
}
impl<K, T: Give<K>, E: Into<Error>> Give<Outcome<K>> for Result<T, E> {
    fn give(self) -> Outcome<K> {
        match self {
            Ok(x) => Outcome { tag: 0, value: Either { good: ManuallyDrop::new(x.give()) } },
            Err(e) => Outcome { tag: 1, value: Either { bad: ManuallyDrop::new(e.into().0.give()) } },
        }
    }
}

// ---- Values that only Rust knows.
/// Saanru counts the owners. The value is behind that count, in the same piece of memory.
#[repr(C)]
pub struct Handle<T> {
    value: *mut Guarded<T>,
    owners: *mut c_void,
}
/// The compiler of Rust cannot see how long Saanru keeps a value, so the rule that nobody
/// uses what somebody else can change is checked at each call.
#[repr(C)]
pub struct Guarded<T> {
    /// Where the value is: `own`, or a place of Rust that a function of Saanru is shown.
    at: *mut T,
    /// How many others look at this one, -1 if one can change it, or `GONE`.
    lent: Cell<i64>,
    /// What this one looks at.
    keep: RefCell<Option<Rc<Keep>>>,
    own: MaybeUninit<T>,
}
/// The value was given away. Saanru may still have copies of the handle, as in a `Vec` that
/// it was taken from, which say so when they are used.
const GONE: i64 = i64::MIN;
const IS_GONE: &str = "the value is gone, because it was given to another function before; lend it with `&` there, or give a copy";
impl<T> Handle<T> {
    unsafe fn guard<'a>(&self) -> &'a Guarded<T> {
        &*self.value
    }
    /// How many look at the value, which is there.
    unsafe fn lent(&self) -> i64 {
        match self.guard().lent.get() {
            GONE => panic!("{IS_GONE}"),
            n => n,
        }
    }
    pub unsafe fn get<'a>(&self) -> &'a T {
        if self.lent() < 0 {
            panic!("the value is in use by what can change it: another value that was made from it, or a function that has not returned");
        }
        &*self.guard().at
    }
    pub unsafe fn get_mut<'a>(&self) -> &'a mut T {
        if self.lent() != 0 {
            panic!("the value cannot change while it is in use: another value that was made from it is still there, or a function that has it has not returned");
        }
        &mut *self.guard().at
    }
    fn new(own: MaybeUninit<T>, keep: Option<Rc<Keep>>) -> Handle<T> {
        let (size, align) = (size_of::<Guarded<T>>(), align_of::<Guarded<T>>());
        // Memory of Saanru begins at a multiple of 16.
        let owners = unsafe { saanru_rust_alloc((size + align.saturating_sub(16)) as i64) };
        let value = (owners as usize).next_multiple_of(align) as *mut Guarded<T>;
        unsafe {
            value.write(Guarded { at: std::ptr::null_mut(), lent: Cell::new(0), keep: RefCell::new(keep), own });
            (*value).at = (*value).own.as_mut_ptr();
        }
        Handle { value, owners }
    }
}
/// # Safety
/// `x` is the value of a `Handle<T>`, and nobody uses it afterwards.
pub unsafe fn drop_value<T>(x: *mut c_void) {
    let x = x as *mut Guarded<T>;
    if (*x).lent.get() != GONE {
        std::ptr::drop_in_place((*x).at);
    }
    // After the value, which looks at it.
    std::ptr::drop_in_place(&mut (*x).keep);
}
impl<T> Take<Handle<T>> for T {
    unsafe fn take(k: &Handle<T>) -> T {
        if k.lent() != 0 {
            panic!("the value cannot be given away while it is in use: another value that was made from it is still there, or a function that has it has not returned");
        }
        let of = k.guard();
        if of.at as *const T != of.own.as_ptr() {
            panic!("the value cannot be given away, because it is only lent to this function; give a copy of it");
        }
        of.lent.set(GONE);
        let keep = of.keep.take();
        if keep.is_some() {
            HELD.with(|held| held.borrow_mut().extend(keep));
        }
        of.at.read()
    }
}
impl<T> Give<Handle<T>> for T {
    fn give(self) -> Handle<T> {
        Handle::new(MaybeUninit::new(self), KEEP.with(|keep| keep.borrow().clone()))
    }
}

/// What a function gives that may return the value it was called on, as `&mut Self`.
pub trait Back<T> {
    fn back(self, of: &Handle<T>) -> Handle<T>;
}
impl<T> Back<T> for T {
    fn back(self, _: &Handle<T>) -> Handle<T> {
        self.give()
    }
}
impl<T> Handle<T> {
    fn again(&self, x: *const T) -> Handle<T> {
        if x != unsafe { self.guard().at } as *const T {
            panic!("the function gives a part of another value; return a copy of it");
        }
        unsafe { saanru_rust_own(self.owners) };
        Handle { ..*self }
    }
}
impl<T> Back<T> for &mut T {
    fn back(self, of: &Handle<T>) -> Handle<T> {
        of.again(self)
    }
}
impl<T> Back<T> for &T {
    fn back(self, of: &Handle<T>) -> Handle<T> {
        of.again(self)
    }
}

/// What a value with a lifetime refers to, which stays for as long as that is there.
#[derive(Default)]
pub struct Keep {
    // The loans end first: what looks at a value goes before the value.
    loans: RefCell<Vec<Loan>>,
    values: RefCell<Vec<Box<dyn Any>>>,
    more: RefCell<Vec<Rc<Keep>>>,
}
thread_local! {
    /// The values that `give` makes now refer to this.
    static KEEP: RefCell<Option<Rc<Keep>>> = const { RefCell::new(None) };
    /// What the values refer to that Rust has taken in this call.
    static HELD: RefCell<Vec<Rc<Keep>>> = const { RefCell::new(Vec::new()) };
}
/// Ends what `HELD` has when the call does.
pub struct Held;
impl Drop for Held {
    fn drop(&mut self) {
        drop(HELD.with(|held| std::mem::take(&mut *held.borrow_mut())));
    }
}
impl Keep {
    /// Keeps `x`, and shows it.
    pub fn hold<T: Any>(&self, x: T) -> &'static mut T {
        let mut x = Box::new(x);
        let shown: *mut T = &mut *x;
        self.values.borrow_mut().push(x);
        // The value does not move with its box.
        unsafe { &mut *shown }
    }
    /// Has the value of `h` lent for as long as this is there.
    pub fn lend<T>(&self, h: &Handle<T>, mutable: bool) {
        unsafe {
            let lent = &h.guard().lent;
            lent.set(if mutable { -1 } else { lent.get() + 1 });
            saanru_rust_own(h.owners);
            self.loans.borrow_mut().push(Loan { lent, mutable, owners: h.owners, value: h.value as *mut c_void, drop: drop_value::<T> });
        }
    }
    /// Keeps what the value of `h` refers to.
    pub fn join<T>(&self, h: &Handle<T>) {
        self.more.borrow_mut().extend(unsafe { h.guard().keep.borrow().clone() });
    }
    /// Calls `give`, which makes values that refer to this.
    pub fn during<K>(self: Rc<Self>, give: impl FnOnce() -> K) -> K {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                KEEP.with(|keep| *keep.borrow_mut() = None);
            }
        }
        self.more.borrow_mut().extend(HELD.with(|held| std::mem::take(&mut *held.borrow_mut())));
        KEEP.with(|keep| *keep.borrow_mut() = Some(self));
        let _reset = Reset;
        give()
    }
}
/// `x`, which is there as long as the call. So rustc refuses a result that refers to it.
pub fn lent<'a, T: ?Sized>(_: &'a (), x: &'a T) -> &'a T {
    x
}
pub fn lent_mut<'a, T: ?Sized>(_: &'a (), x: &'a mut T) -> &'a mut T {
    x
}
/// A value that a function works with while it calls Saanru, which may have the same one.
pub struct Busy(*const Cell<i64>, i64);
impl Busy {
    pub unsafe fn new<T>(h: &Handle<T>, mutable: bool) -> Busy {
        let lent = &h.guard().lent;
        let before = lent.replace(if mutable { -1 } else { lent.get() + 1 });
        Busy(lent, before)
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        unsafe { (*self.0).set(self.1) }
    }
}
/// A value of Rust that a function of Saanru can use until it returns.
pub struct Shown<T> {
    name: &'static [u8],
    handle: Handle<T>,
    keep: Rc<Keep>,
    lent: i64,
}
impl<T> Shown<T> {
    /// # Safety
    /// `at` is a `T` that nobody else uses, or changes if it is not `mutable`, until this ends.
    pub unsafe fn new(name: &'static [u8], at: *mut c_void, mutable: bool) -> Shown<T> {
        let keep = Rc::<Keep>::default();
        let handle = Handle::new(MaybeUninit::<T>::uninit(), Some(keep.clone()));
        (*handle.value).at = at as *mut T;
        let lent = if mutable { 0 } else { 1 };
        handle.guard().lent.set(lent);
        Shown { name, handle, keep, lent }
    }
    pub fn handle(&self) -> *const Handle<T> {
        &self.handle
    }
}
impl<T> Drop for Shown<T> {
    fn drop(&mut self) {
        unsafe {
            let used = self.handle.guard().lent.replace(GONE) != self.lent || Rc::strong_count(&self.keep) > 2;
            if used {
                let text = "a value that was made from a parameter is still there when the function returns, but what it looks at is not; return a copy of what you need, such as a `String`";
                saanru_rust_stop(self.name.as_ptr(), text.as_ptr(), text.len() as i64);
            }
            saanru_rust_disown(self.handle.owners, self.handle.value as *mut c_void, drop_value::<T>);
        }
    }
}
/// A copy for a function of Saanru, which can look at it until it returns.
pub struct Copied<K> {
    value: K,
    end: unsafe extern "C" fn(*mut c_void),
}
impl<K> Copied<K> {
    /// # Safety
    /// `end` gives back what a `K` has.
    pub unsafe fn new(value: K, end: unsafe extern "C" fn(*mut c_void)) -> Copied<K> {
        Copied { value, end }
    }
    pub fn at(&self) -> *const K {
        &self.value
    }
}
impl<K> Drop for Copied<K> {
    fn drop(&mut self) {
        unsafe { (self.end)(&mut self.value as *mut K as *mut c_void) }
    }
}
struct Loan {
    lent: *const Cell<i64>,
    mutable: bool,
    owners: *mut c_void,
    value: *mut c_void,
    drop: unsafe fn(*mut c_void),
}
impl Drop for Loan {
    fn drop(&mut self) {
        unsafe {
            let lent = &*self.lent;
            lent.set(if self.mutable { 0 } else { lent.get() - 1 });
            saanru_rust_disown(self.owners, self.value, self.drop);
        }
    }
}

// ---- Functions of Saanru.
#[repr(C)]
pub struct Function {
    code: *const c_void,
    env: *mut c_void,
    drop: *const c_void,
}
impl Function {
    /// Stays usable for as long as Rust has it.
    pub unsafe fn keep(&self) -> Kept {
        saanru_rust_keep(self.env);
        Kept(Function { ..*self })
    }
}
pub struct Kept(Function);
impl Kept {
    pub fn code(&self) -> *const c_void {
        self.0.code
    }
    pub fn env(&self) -> *mut c_void {
        self.0.env
    }
}
impl Drop for Kept {
    fn drop(&mut self) {
        unsafe { saanru_rust_let_go(self.0.env, self.0.drop) }
    }
}
