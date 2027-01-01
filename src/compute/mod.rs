//! Explicit compilation of independent, statically total u32 maps.
mod core;
mod locals;
mod wasm;
use crate::ast::Item;
use core::Core;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

const HELP: &str = "saanru compute FILE --map NAME[,NAME...] [-o FILE] [--lib]
  --backend serial|cpu|metal|auto|mixed|cuda   default cpu
  --emit-wasm -o FILE [--wasm-buffer]    WebAssembly scalar export, optional in-place batch
  --gpu-percent N                        mixed backend, 1..99 (default 50)
  --op map|sum|scan|zip                      native u32 input, u64 reductions
  --workers N --grain N [--adaptive | --fork-join]       up to 64 workers
  --max-elements N                       default 16777216
  --metal-min N                          auto threshold on macOS
  --cpu-min N                            auto worker pool threshold
  --explain | --eval U32 [--right U32] | --emit-metal   inspect the fused scalar map";

struct Opt {
    file: String,
    names: String,
    backend: String,
    op: String,
    output: Option<PathBuf>,
    workers: u32,
    grain: u32,
    limit: u32,
    metal_min: Option<u32>,
    cpu_min: Option<u32>,
    gpu_percent: Option<u32>,
    lib: bool,
    adaptive: bool,
    fork_join: bool,
    explain: bool,
    emit: bool,
    wasm: bool,
    wasm_buffer: bool,
    eval: Option<u32>,
    right: Option<u32>,
}
impl Opt {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut args = args.iter();
        let mut o = Self {
            file: args.next().ok_or(HELP)?.clone(),
            names: String::new(),
            backend: "cpu".into(),
            op: "map".into(),
            output: None,
            workers: std::thread::available_parallelism().map_or(1, |v| v.get().min(64) as u32),
            grain: 16384,
            limit: 1 << 24,
            metal_min: None,
            cpu_min: None,
            gpu_percent: None,
            lib: false,
            adaptive: false,
            fork_join: false,
            explain: false,
            emit: false,
            wasm: false,
            wasm_buffer: false,
            eval: None,
            right: None,
        };
        let mut seen = std::collections::HashSet::new();
        while let Some(flag) = args.next() {
            if !seen.insert(flag) {
                return Err(format!("duplicate {flag}"));
            }
            let mut value = || {
                args.next()
                    .filter(|v| !v.starts_with('-'))
                    .ok_or_else(|| format!("`{flag}` needs a value; see saanru compute --help"))
            };
            let mut number = || {
                let text = value()?;
                let hex = text.strip_prefix("0x").map(|digits| u32::from_str_radix(digits, 16));
                hex.unwrap_or_else(|| text.parse())
                    .map_err(|_| format!("`{flag}` needs a number in 0..=4294967295, such as `255` or `0xFF`, not `{text}`"))
            };
            match flag.as_str() {
                "--map" => o.names = value()?.clone(),
                "--backend" => o.backend = value()?.clone(),
                "--op" => o.op = value()?.clone(),
                "-o" => o.output = Some(value()?.into()),
                "--workers" => o.workers = number()?,
                "--grain" => o.grain = number()?,
                "--max-elements" => o.limit = number()?,
                "--metal-min" => o.metal_min = Some(number()?),
                "--cpu-min" => o.cpu_min = Some(number()?),
                "--gpu-percent" => o.gpu_percent = Some(number()?),
                "--right" => o.right = Some(number()?),
                "--eval" => o.eval = Some(number()?),
                "--lib" => o.lib = true,
                "--fork-join" => o.fork_join = true,
                "--adaptive" => o.adaptive = true,
                "--explain" => o.explain = true,
                "--emit-metal" => o.emit = true,
                "--emit-wasm" => o.wasm = true,
                "--wasm-buffer" => o.wasm_buffer = true,
                _ if flag.starts_with('-') => return Err(crate::flags::unknown_in(HELP, flag)),
                _ => return Err(format!("`saanru compute` takes one file, and `{flag}` is another; run it once for each")),
            }
        }
        if o.wasm_buffer && !o.wasm { return Err("`--wasm-buffer` requires `--emit-wasm`".into()); }
        if o.wasm && (o.output.is_none() || !matches!(o.op.as_str(), "map" | "zip")
            || seen.iter().any(|flag| !matches!(flag.as_str(), "--map" | "--emit-wasm" | "--wasm-buffer" | "--op" | "-o")))
        {
            return Err("`--emit-wasm` takes `--map`, `-o FILE` and optionally `--op map|zip` and `--wasm-buffer`".into());
        }
        if o.names.is_empty()
            || !matches!(
                o.backend.as_str(),
                "serial" | "cpu" | "metal" | "auto" | "mixed" | "cuda"
            )
            || !matches!(o.op.as_str(), "map" | "sum" | "scan" | "zip")
            || !(1..=64).contains(&o.workers)
            || (o.fork_join && (o.adaptive || !matches!(o.backend.as_str(), "cpu" | "auto")))
            || o.grain == 0
            || o.right.is_some() != (o.op == "zip" && o.eval.is_some())
            || o.limit == 0
            || o.metal_min.is_some() && o.backend != "auto"
            || o.cpu_min.is_some() && o.backend != "auto"
            || o.gpu_percent
                .is_some_and(|p| o.backend != "mixed" || !(1..100).contains(&p))
            || (o.backend == "mixed" && (o.workers < 2 || o.adaptive))
            || [o.explain, o.eval.is_some(), o.emit, o.output.is_some()]
                .into_iter()
                .filter(|b| *b)
                .count()
                != 1
        {
            return Err(HELP.into());
        }
        Ok(o)
    }
}

fn invoke(cmd: &mut Command) -> Result<(), String> {
    let status = cmd
        .status()
        .map_err(|e| format!("cannot start {:?}: {e}", cmd.get_program()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{:?} returned {status}", cmd.get_program()))
    }
}

fn params(zip: bool) -> &'static str {
    if zip {
        "unsigned int v0, unsigned int v1"
    } else {
        "unsigned int v0"
    }
}

fn metal(core: &Core, zip: bool) -> String {
    if let Some(tree) = core.single_split() {
        return tree.metal();
    }
    let body = core.body();
    let params = params(zip);
    let input = if zip {
        "src[size_t(i)*2], src[size_t(i)*2+1]"
    } else {
        "src[i]"
    };
    format!("#include <metal_stdlib>\nusing namespace metal;\ninline uint saanru_compute_scalar({params}) {{\n{body}}}\nkernel void saanru_compute_map(device const uint *src [[buffer(0)]], device uint *dst [[buffer(1)]], constant uint &count [[buffer(2)]], uint i [[thread_position_in_grid]]) {{ if (i < count) dst[i] = saanru_compute_scalar({input}); }}\n")
}

fn build(o: &Opt, core: &Core, out: &Path) -> Result<(), String> {
    if out.extension().is_some_and(|v| v == "snru")
        || out
            .canonicalize()
            .ok()
            .is_some_and(|p| Some(p) == Path::new(&o.file).canonicalize().ok())
    {
        return Err("refusing to overwrite Saanru source".into());
    }
    let scratch = crate::Scratch::beside(out, "compute")?;
    let dir = &scratch.0;
    let zip = o.op == "zip";
    if o.wasm {
        wasm::build(core, zip, o.wasm_buffer, dir)?;
        return fs::rename(dir.join("product"), out).map_err(|e| e.to_string());
    }
    let body = core.body();
    let metal_enabled = matches!(o.backend.as_str(), "metal" | "mixed")
        || (o.backend == "auto" && o.metal_min.is_some() && cfg!(target_os = "macos"));
    if metal_enabled && !cfg!(target_os = "macos") {
        return Err("Metal requires macOS".into());
    }
    if !cfg!(unix) || cfg!(target_pointer_width = "32") {
        return Err("compute requires a 64-bit POSIX host".into());
    }

    let resident = o.lib && o.backend == "metal" && o.op == "map" && core.single_split().is_none();
    let params = params(zip);
    let stride = if zip { 2 } else { 1 };
    let mut src = String::from(include_str!("../../runtime/compute.h"));
    for (name, v) in [
        ("LIBRARY", o.lib),
        ("RESIDENT", resident),
        ("SERIAL", o.backend == "serial"),
        ("AUTO", o.backend == "auto"),
        ("METAL", metal_enabled),
        ("MIXED", o.backend == "mixed"),
        ("CUDA", o.backend == "cuda"),
        ("SCAN", o.op == "scan"),
        ("SUM", o.op == "sum"),
        ("ADAPTIVE", o.adaptive),
        ("FORK_JOIN", o.fork_join),
    ] {
        if name != "LIBRARY" || v {
            src.push_str(&format!("#define SAANRU_COMPUTE_{name} {}\n", u8::from(v)));
        }
    }
    for (name, v) in [
        ("STRIDE", stride),
        ("LIMIT", o.limit),
        ("GRAIN", o.grain),
        ("WORKERS", o.workers),
        ("METAL_MIN", o.metal_min.unwrap_or(u32::MAX)),
        ("CPU_MIN", o.cpu_min.unwrap_or(1)),
        ("GPU_PERCENT", o.gpu_percent.unwrap_or(50)),
    ] {
        src.push_str(&format!("#define SAANRU_COMPUTE_{name} {v}u\n"));
    }
    src.push_str(&format!(
        "static inline unsigned int saanru_compute_scalar({params}) {{\n{body}}}\n"
    ));
    if metal_enabled {
        src.push_str(&format!(
            "static const char *saanru_compute_source = {:?};\n",
            metal(core, zip)
        ));
    }
    src.push_str(include_str!("../../runtime/cpu/pool.c"));
    if o.fork_join {
        src.push_str(include_str!("../../runtime/cpu/fork.h"));
        src.push_str(include_str!("../../runtime/cpu/fork.c"));
    }
    src.push_str(include_str!("../../runtime/compute.c"));
    let write = |name: &str, text: &str| fs::write(dir.join(name), text).map_err(|e| e.to_string());
    if resident {
        write(
            "compute_resident.h",
            include_str!("../../runtime/compute_resident.h"),
        )?;
    }
    write("host.c", &src)?;
    let cc = crate::cc::compiler()?;
    let mut host = Command::new(&cc);
    host.current_dir(dir).args([
        "-std=c11", "-O3", "-pthread", "-fPIC", "-c", "host.c", "-o", "host.o",
    ]);
    invoke(&mut host)?;
    let mut link = if o.backend == "cuda" {
        let gpu = format!(
            "#define SAANRU_COMPUTE_STRIDE {stride}\n__device__ inline unsigned int saanru_compute_scalar({params}) {{\n{body}}}\n{}",
            include_str!("../../runtime/cuda/map.cu")
        );
        write("map.cu", &gpu)?;
        let mut c = Command::new("nvcc");
        c.args(["-O3", "-Xcompiler", "-pthread,-fPIC", "map.cu"]);
        c
    } else {
        let mut c = Command::new(&cc);
        c.arg("-pthread");
        if metal_enabled {
            fs::create_dir(dir.join("metal")).map_err(|e| e.to_string())?;
            write("compute.h", include_str!("../../runtime/compute.h"))?;
            if resident {
                c.arg(format!("-DSAANRU_COMPUTE_RESIDENT_LIMIT={}u", o.limit));
            }
            write(
                "metal/map.m",
                include_str!("../../runtime/metal/saanru_metal.m"),
            )?;
            if o.backend != "mixed" && matches!(o.op.as_str(), "sum" | "scan") {
                let shader = include_str!("../../runtime/metal/reduce.metal");
                write("metal/reduce.h", &format!("#define SAANRU_COMPUTE_SHADER {shader:?}\n"))?;
                c.arg(format!("-DSAANRU_COMPUTE_PREFIX={}", u8::from(o.op == "scan")));
            }
            if core.single_split().is_some() {
                c.arg("-DSAANRU_COMPUTE_TREE_GROUP=32");
            }
            c.arg(format!("-DSAANRU_COMPUTE_STRIDE={stride}"));
            c.args([
                "-O3",
                "-fobjc-arc",
                "metal/map.m",
                "-framework",
                "Metal",
                "-framework",
                "Foundation",
            ]);
        }
        c
    };
    if o.lib {
        if cfg!(target_os = "macos") {
            let name = out
                .file_name()
                .ok_or("missing library name")?
                .to_string_lossy();
            link.args(["-dynamiclib", "-install_name", &format!("@rpath/{name}")]);
        } else {
            link.arg("-shared");
        }
    }
    link.current_dir(dir).args(["host.o", "-o", "product"]);
    invoke(&mut link)?;
    fs::rename(dir.join("product"), out).map_err(|e| e.to_string())
}

fn execute(args: &[String]) -> Result<(), String> {
    let o = Opt::parse(args)?;
    let c = crate::analyze_inner(&o.file, None, false).map_err(|ds| {
        ds.into_iter()
            .map(|d| format!("{}:{}:{}: {}", d.file, d.line, d.col, d.msg))
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    let mut core = Core::new(&c.program);
    for (index, name) in o.names.split(',').enumerate() {
        let f = c
            .program
            .items
            .iter()
            .find_map(|item| match item {
                // The program's own `min` goes by `self::min`.
                Item::Fn(f) if f.name.strip_prefix("self::").unwrap_or(&f.name) == name => Some(f),
                _ => None,
            })
            .ok_or_else(|| format!("unknown map {name}"))?;
        core.append(f, index == 0 && o.op == "zip")
            .map_err(|e| format!("{name}: {e}"))?;
    }
    if o.explain {
        println!(
            r#"{{"schema":1,"type":"u32","backend":"{}","op":"{}","effects":[],"workers":{},"grain":{},"max_elements":{},"result":{},"values":[{}]}}"#,
            o.backend,
            o.op,
            o.workers,
            o.grain,
            o.limit,
            core.result(),
            core.describe()
        );
    } else if let Some(n) = o.eval {
        println!("{}", core.evaluate(n, o.right.unwrap_or(0)));
    } else if o.emit {
        print!("{}", metal(&core, o.op == "zip"));
    } else if let Some(out) = &o.output {
        build(&o, &core, out)?;
    }
    Ok(())
}

pub fn run(args: &[String]) -> ExitCode {
    if args.iter().any(|s| matches!(s.as_str(), "-h" | "--help")) {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    match execute(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("compute: {e}");
            ExitCode::from(1)
        }
    }
}
