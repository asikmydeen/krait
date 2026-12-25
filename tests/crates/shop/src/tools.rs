//! A module in the crate.

/// `x`, but not more than `high`.
pub fn limit(x: i64, high: i64) -> i64 {
    x.min(high)
}

/// Has the name of a type of the crate itself.
#[derive(Clone, Copy, Debug)]
pub struct Item(pub i32, pub bool);

pub fn flip(i: Item) -> Item {
    Item(-i.0, !i.1)
}
