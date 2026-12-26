// The crate serde_json, with a struct for each object. Then it does not keep the names.
use serde::{Deserialize, Serialize};
use std::io::Write;

#[derive(Serialize, Deserialize)]
struct Order {
    by: Person,
    id: i64,
    items: Vec<Item>,
    mass: f64,
    note: Option<String>,
    paid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    total: Option<i64>,
}

#[derive(Serialize, Deserialize)]
struct Person {
    city: String,
    name: String,
}

#[derive(Serialize, Deserialize)]
struct Item {
    count: i64,
    name: String,
    price: i64,
}

fn main() {
    let text = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    let orders: Vec<Order> = serde_json::from_str(&text).unwrap();
    let mut all = 0;
    let mut out = Vec::new();
    for mut order in orders {
        let total: i64 = order.items.iter().map(|i| i.count * i.price).sum();
        all += total;
        if total > 50000 {
            order.total = Some(total);
            out.push(order);
        }
    }
    writeln!(std::io::stdout(), "{}\n{}", serde_json::to_string(&out).unwrap(), all).unwrap();
}
