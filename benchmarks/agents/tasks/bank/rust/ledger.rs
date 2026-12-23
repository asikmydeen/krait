use std::collections::HashMap;

pub struct Ledger { balances: HashMap<String, i64> }

impl Ledger {
    pub fn open() -> Ledger { Ledger { balances: HashMap::new() } }

    pub fn balance(&self, name: &str) -> i64 { self.balances.get(name).copied().unwrap_or(0) }

    pub fn deposit(&mut self, name: &str, amount: i64) {
        let now = self.balance(name);
        self.balances.insert(name.to_string(), now + amount);
    }

    /// False, and no change, when the balance is too small.
    pub fn withdraw(&mut self, name: &str, amount: i64) -> bool {
        let now = self.balance(name);
        if now < amount { return false; }
        self.balances.insert(name.to_string(), now - amount);
        true
    }
}
