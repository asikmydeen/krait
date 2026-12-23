pub struct Item { pub id: i64, pub count: i64, pub price: i64 }

pub fn describe(item: &Item) -> String { format!("{} x{} @{}", item.id, item.count, item.price) }
