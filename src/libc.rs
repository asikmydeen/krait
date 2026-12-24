//! Functions of the C library. Native code calls them through the headers of the
//! system: a declaration in Krait cannot say that `size_t` is an `unsigned long`,
//! which made it conflict with the header, or that `open` takes a variable number
//! of arguments, which some systems pass in another way.

use crate::ast::{FnDecl, Type};

/// The headers, and what POSIX says is in them: the parameters, `>` and the result.
/// `i` is an integer of 32 bits, `l` of 64 and `h` of 16, `d` a `double`, `f` a
/// `float`, `p` a pointer and `v` nothing. More arguments may follow at a `.`.
const HEADERS: &[(&str, &str)] = &[
    (
        "stdio.h",
        "clearerr p>v fclose p>i fdopen ip>p feof p>i ferror p>i fflush p>i fgetc p>i fgets pip>p fileno p>i fopen pp>p \
         fprintf pp.>i fputc ip>i fputs pp>i fread pllp>l freopen ppp>p fscanf pp.>i fseek pli>i fseeko pli>i ftell p>l \
         ftello p>l fwrite pllp>l getc p>i getchar >i getdelim ppip>l getline ppp>l pclose p>i perror p>v popen pp>p \
         printf p.>i putc ip>i putchar i>i puts p>i remove p>i rename pp>i rewind p>v scanf p.>i setvbuf ppil>i \
         snprintf plp.>i sprintf pp.>i sscanf pp.>i tmpfile >p ungetc ip>i",
    ),
    (
        "stdlib.h",
        "_Exit i>v abort >v abs i>i atexit p>i atof p>d atoi p>i atol p>l atoll p>l bsearch ppllp>p calloc ll>p exit i>v \
         free p>v getenv p>p labs l>l llabs l>l malloc l>p mkdtemp p>p mkstemp p>i posix_memalign pll>i qsort pllp>v \
         rand >i random >l realloc pl>p realpath pp>p setenv ppi>i srand i>v srandom i>v strtod pp>d strtof pp>f \
         strtol ppi>l strtoll ppi>l strtoul ppi>l strtoull ppi>l system p>i unsetenv p>i",
    ),
    (
        "string.h",
        "memchr pil>p memcmp ppl>i memcpy ppl>p memmove ppl>p memset pil>p strcat pp>p strchr pi>p strcmp pp>i \
         strcoll pp>i strcpy pp>p strcspn pp>l strdup p>p strerror i>p strlen p>l strncat ppl>p strncmp ppl>i \
         strncpy ppl>p strndup pl>p strnlen pl>l strpbrk pp>p strrchr pi>p strsignal i>p strspn pp>l strstr pp>p \
         strtok pp>p strtok_r ppp>p",
    ),
    (
        "math.h",
        "acos d>d acosh d>d asin d>d asinh d>d atan d>d atanh d>d cbrt d>d ceil d>d cos d>d cosh d>d erf d>d erfc d>d \
         exp d>d exp2 d>d expm1 d>d fabs d>d floor d>d lgamma d>d log d>d log10 d>d log1p d>d log2 d>d logb d>d \
         nearbyint d>d rint d>d round d>d sin d>d sinh d>d sqrt d>d tan d>d tanh d>d tgamma d>d trunc d>d atan2 dd>d \
         copysign dd>d fdim dd>d fmax dd>d fmin dd>d fmod dd>d hypot dd>d nextafter dd>d pow dd>d remainder dd>d \
         fma ddd>d frexp dp>d ldexp di>d modf dp>d scalbn di>d ilogb d>i llrint d>l llround d>l lrint d>l lround d>l \
         acosf f>f asinf f>f atanf f>f cbrtf f>f ceilf f>f cosf f>f coshf f>f exp2f f>f expf f>f fabsf f>f floorf f>f \
         log10f f>f log2f f>f logf f>f roundf f>f sinf f>f sinhf f>f sqrtf f>f tanf f>f tanhf f>f truncf f>f \
         atan2f ff>f copysignf ff>f fmaxf ff>f fminf ff>f fmodf ff>f hypotf ff>f powf ff>f fmaf fff>f",
    ),
    (
        "unistd.h",
        "_exit i>v access pi>i alarm i>i chdir p>i chown pii>i close i>i dup i>i dup2 ii>i execv pp>i execve ppp>i \
         execvp pp>i fchdir i>i fork >i fsync i>i ftruncate il>i getcwd pl>p getegid >i geteuid >i getgid >i \
         gethostname pl>i getpgid i>i getpid >i getppid >i getuid >i isatty i>i link pp>i lseek ili>l pause >i pipe p>i \
         pread ipll>l pwrite ipll>l read ipl>l readlink ppl>l rmdir p>i setgid i>i setpgid ii>i setsid >i setuid i>i \
         sleep i>i symlink pp>i sysconf i>l truncate pl>i unlink p>i usleep i>i write ipl>l",
    ),
    ("fcntl.h", "creat pi>i fcntl ii.>i open pi.>i openat ipi.>i"),
    ("sys/wait.h", "wait p>i waitpid ipi>i"),
    ("sys/stat.h", "chmod pi>i fchmod ii>i fstat ip>i lstat pp>i mkdir pi>i mkfifo pi>i stat pp>i umask i>i"),
    ("dirent.h", "closedir p>i opendir p>p readdir p>p rewinddir p>v"),
    (
        "signal.h",
        "kill ii>i raise i>i sigaction ipp>i sigaddset pi>i sigdelset pi>i sigemptyset p>i sigfillset p>i \
         sigismember pi>i signal ip>p sigpending p>i sigprocmask ipp>i sigsuspend p>i sigwait pp>i",
    ),
    ("sys/resource.h", "getpriority ii>i getrlimit ip>i getrusage ip>i setpriority iii>i setrlimit ip>i"),
    ("sys/ioctl.h", "ioctl il.>i"),
    (
        "sys/mman.h",
        "mlock pl>i mmap pliiil>p mprotect pli>i msync pli>i munlock pl>i munmap pl>i shm_open pii>i shm_unlink p>i",
    ),
    ("sys/uio.h", "readv ipi>l writev ipi>l"),
    (
        "sys/socket.h",
        "accept ipp>i bind ipi>i connect ipi>i getpeername ipp>i getsockname ipp>i getsockopt iiipp>i listen ii>i \
         recv ipli>l recvfrom iplipp>l recvmsg ipi>l send ipli>l sendmsg ipi>l sendto iplipi>l setsockopt iiipi>i \
         shutdown ii>i socket iii>i socketpair iiip>i",
    ),
    ("arpa/inet.h", "htonl i>i htons h>h inet_addr p>i inet_ntop ippi>p inet_pton ipp>i ntohl i>i ntohs h>h"),
    ("netdb.h", "freeaddrinfo p>v gai_strerror i>p getaddrinfo pppp>i getnameinfo pipipii>i"),
    ("poll.h", "poll pli>i"),
    ("sys/select.h", "select ipppp>i"),
    (
        "time.h",
        "asctime p>p clock >l clock_getres ip>i clock_gettime ip>i ctime p>p difftime ll>d gmtime p>p gmtime_r pp>p \
         localtime p>p localtime_r pp>p mktime p>l nanosleep pp>i strftime plpp>l time p>l",
    ),
];

/// The header that declares `symbol`, and its types, when it is in the C library.
fn find(symbol: &str) -> Option<(&'static str, &'static str)> {
    HEADERS.iter().find_map(|(header, all)| {
        let mut words = all.split_whitespace();
        while let (Some(name), Some(types)) = (words.next(), words.next()) {
            if name == symbol {
                return Some((*header, types));
            }
        }
        None
    })
}

pub fn header(symbol: &str) -> Option<&'static str> {
    find(symbol).map(|(header, _)| header)
}

fn is_pointer(t: &Type) -> bool {
    matches!(t, Type::Ptr | Type::CStr | Type::Ref(..) | Type::Fn(..))
}

/// Bits of an integer, or of a floating-point number.
fn bits(t: &Type) -> Option<(bool, u32)> {
    Some(match t {
        Type::Bool => (true, 1),
        Type::I8 | Type::U8 => (true, 8),
        Type::I16 | Type::U16 => (true, 16),
        Type::I32 | Type::U32 => (true, 32),
        Type::I64 | Type::U64 => (true, 64),
        Type::F32 => (false, 32),
        Type::F64 => (false, 64),
        _ => return None,
    })
}

fn wanted(c: u8) -> Type {
    match c {
        b'h' => Type::U16,
        b'i' => Type::I32,
        b'l' => Type::I64,
        b'f' => Type::F32,
        b'd' => Type::F64,
        b'p' => Type::Ptr,
        _ => Type::Unit,
    }
}

/// How to declare a function of the C library, when `f` does it another way. C
/// converts numbers to and from its own types, so what loses nothing is fine.
pub fn correction(f: &FnDecl) -> Option<String> {
    let (_, types) = find(f.c_symbol.as_ref().unwrap_or(&f.name))?;
    let (params, result) = types.split_once('>')?;
    let more = params.ends_with('.');
    let params = params.trim_end_matches('.').as_bytes();
    let takes = |c: u8, t: &Type| match (bits(t), bits(&wanted(c))) {
        (Some((whole, given)), Some((integer, room))) => whole == integer && given <= room,
        _ => c == b'p' && is_pointer(t),
    };
    let gives = |c: u8, t: &Type| match (bits(t), bits(&wanted(c))) {
        (Some((whole, room)), Some((integer, given))) => whole == integer && (room >= given || *t == Type::Bool),
        _ => *t == Type::Unit || *t == wanted(c),
    };
    let result = result.as_bytes()[0];
    let fits = f.params.len() >= params.len()
        && (more || f.params.len() == params.len())
        && params.iter().zip(&f.params).all(|(c, (_, t))| takes(*c, t))
        && gives(result, &f.ret);
    if fits {
        return None;
    }
    let mut list: Vec<String> = params
        .iter()
        .enumerate()
        .map(|(i, c)| match f.params.get(i) {
            Some((name, t)) if takes(*c, t) => format!("{}: {}", name, t),
            Some((name, _)) => format!("{}: {}", name, wanted(*c)),
            None => format!("p{}: {}", i + 1, wanted(*c)),
        })
        .collect();
    if more {
        list.extend(f.params.iter().skip(params.len()).map(|(name, t)| format!("{}: {}", name, t)));
    }
    let ret = if gives(result, &f.ret) { f.ret.clone() } else { wanted(result) };
    let ret = if ret == Type::Unit { String::new() } else { format!(" -> {}", ret) };
    Some(format!("extern fn {}({}){};", f.name, list.join(", "), ret))
}

/// A function that calls `symbol` through its header, with the types of `f`. `name`,
/// `ret` and `params` are how it is declared in C.
pub fn wrapper(f: &FnDecl, symbol: &str, name: &str, ret: &str, params: &str) -> Option<String> {
    let header = header(symbol)?;
    let args: Vec<String> = f
        .params
        .iter()
        .map(|(n, t)| if is_pointer(t) { format!("(void*)v_{}", n) } else { format!("v_{}", n) })
        .collect();
    // A macro may take a pointer apart, and `(f)(x)` is never one. What only takes
    // numbers can be nothing but a macro, like `htons`.
    let callee = if f.params.iter().any(|(_, t)| is_pointer(t)) { format!("({})", symbol) } else { symbol.to_string() };
    let call = format!("{}({})", callee, args.join(", "));
    let body = match f.ret {
        Type::Unit => format!("(void){};", call),
        Type::Ptr => format!("return (void*){};", call),
        _ => format!("return {};", call),
    };
    Some(format!("#include <{header}>\nstatic inline {ret} {name}({params}) {{ {body} }}"))
}
