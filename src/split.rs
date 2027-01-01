//! A closed recursive subset shared by native and device lowering.
//! For n > cutoff, both children strictly decrease. By strong induction,
//! each returns at most its argument. The join is bounded by their sum,
//! which is <= n since each divisor is >= 2. No aliases or effects exist.
use crate::ast::{BinOp, Expr, ExprKind as E, FnDecl, StmtKind as S, Type};

#[derive(Clone, Copy)]
pub(crate) struct Split {
    pub cutoff: u32,
    pub mask: u32,
    pub a: u32,
    pub b: u32,
    pub join: &'static str,
}

fn raw(e: &Expr) -> &E {
    match &e.kind {
        E::Check(x, Type::U32) => raw(x),
        other => other,
    }
}
fn literal(e: &Expr) -> Option<u32> {
    let E::Int(n) = raw(e) else { return None };
    u32::try_from(*n).ok()
}

impl Split {
    pub fn detect(f: &FnDecl) -> Option<Self> {
        let [(param, Type::U32)] = f.params.as_slice() else {
            return None;
        };
        if f.ret != Type::U32
            || f.is_extern
            || !f.requires.is_empty()
            || param == "result"
            || !f.ensures.iter().all(|e| {
                matches!(&e.kind,
                E::Binary(BinOp::Le,l,r) if matches!(&l.kind,E::Var(n) if n=="result")
                    && matches!(&r.kind,E::Var(n) if n==param))
            })
            || !f.type_params.is_empty()
        {
            return None;
        }
        let [guard, tail] = f.body.stmts.as_slice() else {
            return None;
        };
        let S::If {
            cond,
            then_block,
            else_block: None,
        } = &guard.kind
        else {
            return None;
        };
        let E::Binary(BinOp::Le, x, limit) = raw(cond) else {
            return None;
        };
        let var = |arg: &Expr| matches!(raw(arg), E::Var(v) if v == param);
        if !var(x) {
            return None;
        }
        let cutoff = literal(limit)?;
        let [base] = then_block.stmts.as_slice() else {
            return None;
        };
        let S::Return(Some(result)) = &base.kind else {
            return None;
        };
        let mask = match raw(result) {
            E::Binary(BinOp::BitAnd, v, m) if var(v) => literal(m)?,
            _ if var(result) => u32::MAX,
            _ => return None,
        };
        let S::Return(Some(expr)) = &tail.kind else {
            return None;
        };
        let E::Binary(op, left, right) = raw(expr) else {
            return None;
        };
        let join = match op {
            BinOp::Add => "+",
            BinOp::BitXor => "^",
            BinOp::BitAnd => "&",
            BinOp::BitOr => "|",
            _ => return None,
        };
        let divisor = |e: &Expr| {
            let E::Call(name, args) = raw(e) else {
                return None;
            };
            let [arg] = args.as_slice() else { return None };
            let E::Binary(BinOp::Div, v, d) = raw(arg) else {
                return None;
            };
            let k = literal(d)?;
            (name == &f.name && var(v) && k >= 2).then_some(k)
        };
        Some(Self {
            cutoff,
            mask,
            a: divisor(left)?,
            b: divisor(right)?,
            join,
        })
    }

    pub fn eval(self, x: u32) -> u32 {
        fn visit(s: Split, n: u32, cache: &mut std::collections::HashMap<u32, u32>) -> u32 {
            if n <= s.cutoff {
                return n & s.mask;
            }
            if let Some(&v) = cache.get(&n) {
                return v;
            }
            let l = visit(s, n / s.a, cache);
            let r = visit(s, n / s.b, cache);
            let v = match s.join {
                "+" => l + r,
                "^" => l ^ r,
                "|" => l | r,
                _ => l & r,
            };
            cache.insert(n, v);
            v
        }
        visit(self, x, &mut Default::default())
    }

    // floor(floor(n/a)/b) == floor(floor(n/b)/a). Collapse identical
    // subtrees to a grid and retain only the preceding row, with at most
    // 32 divisions before zero. All arithmetic stays within u32.
    pub fn emit(self, input: &str, output: &str) -> String {
        let Self {
            cutoff,
            mask,
            a,
            b,
            join,
        } = self;
        format!(
            r#"    unsigned int {output};
    {{
        unsigned int rows[33], cols[33], prior[33];
        unsigned int i = 0;
        rows[0] = {input};
        while (rows[i] > {cutoff}u) {{ rows[i+1] = rows[i] / {a}u; ++i; }}
        do {{
            unsigned int j = 0;
            cols[0] = rows[i];
            while (cols[j] > {cutoff}u) {{ cols[j+1] = cols[j] / {b}u; ++j; }}
            prior[j] = cols[j] & {mask}u;
            while (j > 0) {{
                --j;
                // The prior row stops at its first base case. Compute
                // any terminal left child directly instead of reading past it.
                unsigned int left = cols[j] / {a}u;
                unsigned int value = left <= {cutoff}u ? (left & {mask}u) : prior[j];
                prior[j] = value {join} prior[j+1];
            }}
            if (i == 0) break;
            --i;
        }} while (1);
        {output} = prior[0];
    }}
"#
        )
    }
}

// Use internal linkage so a linked compute library retains its own pool.
pub fn runtime() -> String {
    let mut code = String::from(include_str!("../runtime/cpu/pool.c"));
    code.push_str(include_str!("../runtime/cpu/fork.h"));
    code.push_str(include_str!("../runtime/cpu/fork.c"));
    for signature in [
        "int saanru_cpu_parallel(",
        "void saanru_cpu_shutdown(",
        "int saanru_cpu_fork_join(",
        "void saanru_cpu_fork(",
        "void saanru_cpu_settle(",
    ] {
        code = code.replace(signature, &format!("static {signature}"));
    }
    code
}

impl Split {
    pub fn native(self, name: &str, param: &str) -> String {
        let Self {
            cutoff, a, b, join, ..
        } = self;
        let leaf = self.emit("x", "answer");
        format!(
            r#"
typedef struct {{ unsigned int x, lanes, result; }} saanru_cpu_node_{name};
static unsigned int saanru_cpu_leaf_{name}(unsigned int x) {{
{leaf}
    return answer;
}}
static void saanru_cpu_task_{name}(saanru_cpu_scope *s, void *arg) {{
    saanru_cpu_node_{name} *node = arg;
    unsigned int x = node->x, lanes = node->lanes;
    if (lanes <= 1 || x <= {cutoff}u || x < 65536u) {{
        node->result = saanru_cpu_leaf_{name}(x);
        return;
    }}
    saanru_cpu_node_{name} left = {{ x / {a}u, lanes / 2, 0 }};
    saanru_cpu_node_{name} right = {{ x / {b}u, lanes - lanes / 2, 0 }};
    saanru_cpu_fork(s, saanru_cpu_task_{name}, &left, saanru_cpu_task_{name}, &right);
    node->result = left.result {join} right.result;
}}
static int64_t {name}(int64_t v_{param}) {{
    unsigned int x = (unsigned int)v_{param};
    if (x < 65536u || x <= {cutoff}u) return saanru_cpu_leaf_{name}(x);
    unsigned int lanes = (unsigned int)saanru_thread_count();
    saanru_cpu_node_{name} root = {{ x, lanes, 0 }};
    if (lanes < 2 || saanru_cpu_fork_join(lanes, saanru_cpu_task_{name}, &root)) return saanru_cpu_leaf_{name}(x);
    return root.result;
}}
"#
        )
    }
}

impl Split {
    // A cell (i,j) represents f(floor(n / (a^i b^j))). At depth 32
    // every cell is f(0)=0. A group works back toward the root one
    // diagonal at a time. A zero power entry represents a divisor > u32.
    pub fn metal(self) -> String {
        fn powers(d: u32) -> String {
            (0..32)
                .map(|i| format!("{}u", d.checked_pow(i).unwrap_or(0)))
                .collect::<Vec<_>>()
                .join(",")
        }
        let Self {
            cutoff,
            mask,
            a,
            b,
            join,
        } = self;
        let left = powers(a);
        let right = powers(b);
        format!(
            r#"#include <metal_stdlib>
using namespace metal;
constant uint ka[32] = {{{left}}};
constant uint kb[32] = {{{right}}};
kernel void saanru_compute_map(device const uint *src [[buffer(0)]],
                   device uint *dst [[buffer(1)]],
                   constant uint &count [[buffer(2)]],
                   uint group [[threadgroup_position_in_grid]],
                   uint i [[thread_index_in_threadgroup]]) {{
    if (group >= count) return;
    const uint root = src[group];
    if (root <= {cutoff}u) {{
        if (i == 0) dst[group] = root & {mask}u;
        return;
    }}
    threadgroup uint next[33];
    next[i] = 0u;
    if (i == 0) next[32] = 0u;
    uint row = ka[i] ? root / ka[i] : 0u;
    threadgroup_barrier(mem_flags::mem_threadgroup);
    for (int depth = 31; depth >= 0; --depth) {{
        uint value = 0u;
        if (i <= uint(depth)) {{
            uint d = kb[uint(depth) - i];
            uint n = d ? row / d : 0u;
            value = n <= {cutoff}u ? (n & {mask}u) : (next[i+1] {join} next[i]);
        }}
        threadgroup_barrier(mem_flags::mem_threadgroup);
        next[i] = value;
        threadgroup_barrier(mem_flags::mem_threadgroup);
    }}
    if (i == 0) dst[group] = next[0];
}}
"#
        )
    }
}
