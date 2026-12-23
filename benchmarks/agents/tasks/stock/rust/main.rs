mod item;
mod store;
use std::io::Read;

fn main() {
    let mut s = store::Store::empty();
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).unwrap();
    for line in text.lines() {
        if line.is_empty() { continue; }
        let w: Vec<&str> = line.split(' ').collect();
        match w[0] {
            "add" => s.add(w[1].parse().unwrap(), w[2].parse().unwrap(), w[3].parse().unwrap()),
            "list" => for i in &s.items { println!("{}", item::describe(i)); },
            "value" => println!("{}", s.value()),
            _ => {}
        }
    }
}
