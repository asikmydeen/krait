// The crate serde_json, with values of any shape.
use serde_json::Value;
use std::io::Write;

fn main() {
    let text = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    let orders: Vec<Value> = serde_json::from_str(&text).unwrap();
    let mut all = 0;
    let mut out = Vec::new();
    for mut order in orders {
        let mut total = 0;
        for item in order["items"].as_array().unwrap() {
            total += item["count"].as_i64().unwrap() * item["price"].as_i64().unwrap();
        }
        all += total;
        if total > 50000 {
            order["total"] = total.into();
            out.push(order);
        }
    }
    writeln!(std::io::stdout(), "{}\n{}", serde_json::to_string(&out).unwrap(), all).unwrap();
}
