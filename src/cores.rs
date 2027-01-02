//! Work of the compiler on all cores: the same question about each of many functions, whose
//! answers do not depend on each other. They come back in the order of the functions, so
//! nothing that is printed shows how many threads there were.

use std::sync::atomic::{AtomicUsize, Ordering};

/// Fewer functions than this for each thread are looked at sooner than the thread starts.
const WORTH_A_THREAD: usize = 12;

/// A function may be nested as deeply as the parser allows, on any of the threads.
const STACK: usize = 64 << 20;

/// How many threads there may be. `SAANRU_THREADS=1` keeps all on one.
pub(crate) fn most() -> usize {
    if cfg!(target_os = "wasi") { return 1; }
    let asked = std::env::var("SAANRU_THREADS").ok().and_then(|n| n.parse::<usize>().ok()).filter(|n| *n > 0);
    asked.unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get())).min(64)
}

/// `answer` of each item. It must not use what belongs to a thread.
pub fn each<T: Sync, R: Send>(items: &[T], answer: impl Fn(&T) -> R + Sync) -> Vec<R> {
    on(most().min(items.len() / WORTH_A_THREAD), items, answer)
}

/// The same where each answer waits for another process. Half of the cores are left to others:
/// a process that gets no core in time gives no answer.
pub fn each_waiting<T: Sync, R: Send>(items: &[T], answer: impl Fn(&T) -> R + Sync) -> Vec<R> {
    on((most() / 2).min(items.len()), items, answer)
}

fn on<T: Sync, R: Send>(threads: usize, items: &[T], answer: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if threads < 2 {
        return items.iter().map(answer).collect();
    }
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::with_capacity(items.len() / threads);
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(i) else { return done };
            done.push((i, answer(item)));
        }
    };
    let mut all: Vec<Option<R>> = Vec::with_capacity(items.len());
    all.resize_with(items.len(), || None);
    std::thread::scope(|scope| {
        // A thread that the system refuses leaves its part to the others.
        let others: Vec<_> = (1..threads)
            .filter_map(|_| std::thread::Builder::new().stack_size(STACK).spawn_scoped(scope, work).ok())
            .collect();
        let mine = work();
        let theirs = others.into_iter().flat_map(|t| t.join().unwrap_or_else(|p| std::panic::resume_unwind(p)));
        mine.into_iter().chain(theirs).for_each(|(i, r)| all[i] = Some(r));
    });
    all.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn answers_keep_the_order_of_the_questions() {
        for n in [0usize, 1, 2, 23, 24, 48, 5000] {
            let items: Vec<usize> = (0..n).collect();
            // The first ones take longest, so that later ones are done before them.
            let slow = |i: &usize| (0..(n - i) * 20).fold(*i, |a, b| std::hint::black_box(a ^ b ^ b));
            assert_eq!(super::each(&items, slow), items);
            assert_eq!(super::each_waiting(&items, slow), items);
        }
    }
}
