# Recursion on the Apple GPU

```saanru
enum Tree { Leaf(u64), Branch(Tree, Tree) }

fn build(depth: u32, x: u64) -> Tree {
    if depth == 0 { return Tree::Leaf(x); }
    Tree::Branch(build(depth - 1, 2 * x), build(depth - 1, 2 * x + 1))
}
fn sum(t: &Tree) -> u64 {
    match t {
        Tree::Leaf(x) => x,
        Tree::Branch(a, b) => sum(&a) + sum(&b),
    }
}
fn trees(depth: u32) -> u64 { let t = build(depth, 1); sum(&t) }

fn main() { println(trees(20)); }
```

    saanru build f.snru --gpu trees -o f        name the functions that `main` calls
    SAANRU_GPU_REPORT=1 ./f                   says on stderr where each call ran

They stay ordinary functions with the same results and the same errors: a call that fails
on the GPU, or does not fit, runs again on the CPU. On Linux it always does.

A named function and all that it calls can use integers, `f32`, `bool`, structs, tuples,
arrays, enums, `match` and loops, and call each other in any way. They cannot use:

- `f64`, text, a `Vec` that changes, or effects such as `println`;
- `&mut` parameters in functions that call themselves;
- arithmetic between a `u64` and a signed number.

A named function takes and gives integers, `f32`, `bool`, and structs and tuples of them. It
can also take a `&Buffer<u32>` or a `&Vec<u32>` that nothing changes.

It pays for many independent calls with a lot of work in all: `f(n - 1) + f(n - 2)`, a tree,
or `total = total + f(i)` in a loop. A chain of calls is faster on the CPU. Try also
`saanru build --parallel`, which uses the CPU's cores and needs no names. Compare whole runs,
and check that the output is the same.

`SAANRU_GPU=off` uses the CPU, `SAANRU_GPU=host` runs the GPU's code there, for tests.
For one function over an array of numbers see `saanru guide compute`.
