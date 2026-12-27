//! Wall-clock time in the stages of one `check`. Stages can recur during inference
//! and when a failed check is retried with the whole library.

use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub enum Stage { LoadResolve, DesugarMono, CheckDraft, CheckProve, Audit }

const NAMES: [&str; 5] = ["load_resolve", "desugar_mono", "check_draft", "check_prove", "audit"];

struct Record {
    started: Instant,
    since: Instant,
    active: Option<Stage>,
    elapsed: [Option<Duration>; NAMES.len()],
}

impl Record {
    fn mark(&mut self, now: Instant, next: Option<Stage>) {
        if let Some(stage) = self.active {
            *self.elapsed[stage as usize].get_or_insert(Duration::ZERO) += now - self.since;
        }
        self.since = now;
        self.active = next;
    }
}

#[derive(Default)]
pub struct Timings(Option<Box<Record>>);

impl Timings {
    pub fn new(enabled: bool) -> Self {
        Self(enabled.then(|| {
            let now = Instant::now();
            Box::new(Record {
                started: now, since: now, active: Some(Stage::LoadResolve), elapsed: [None; NAMES.len()],
            })
        }))
    }

    pub fn stage(&mut self, next: Option<Stage>) {
        if let Some(r) = &mut self.0 { r.mark(Instant::now(), next); }
    }
}

impl Drop for Timings {
    fn drop(&mut self) {
        let Some(r) = &mut self.0 else { return };
        let now = Instant::now();
        r.mark(now, None);
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let stages: Vec<_> = NAMES.iter().zip(r.elapsed).filter_map(|(name, elapsed)| {
            elapsed.map(|d| format!(r#""{}":{:.6}"#, name, ms(d)))
        }).collect();
        eprintln!(r#"{{"event":"timings","unit":"ms","stages":{{{}}},"total":{:.6}}}"#,
                  stages.join(","), ms(now - r.started));
    }
}
