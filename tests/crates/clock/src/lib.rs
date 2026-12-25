//! A crate that needs a runtime of tokio, as those for networks do.

pub struct Clock {
    pub ticks: u32,
}
impl Clock {
    /// Needs the runtime without waiting for anything.
    pub fn new() -> Clock {
        assert!(tokio::runtime::Handle::is_here(), "no runtime");
        Clock { ticks: 0 }
    }
    pub async fn tick(&mut self, ms: u64) -> u32 {
        tokio::sleep(ms).await;
        self.ticks += 1;
        self.ticks
    }
}
pub async fn after(ms: u64) -> String {
    tokio::sleep(ms).await;
    format!("after {ms}")
}
