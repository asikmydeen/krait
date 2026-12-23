mod command;
mod ledger;
use command::Command;
use std::io::Read;

fn main() {
    let mut book = ledger::Ledger::open();
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).unwrap();
    for line in text.lines() {
        if line.is_empty() { continue; }
        match command::parse(line) {
            Command::Deposit(name, amount) => { book.deposit(&name, amount); println!("ok"); }
            Command::Withdraw(name, amount) => println!("{}", if book.withdraw(&name, amount) { "ok" } else { "refused" }),
            Command::Balance(name) => println!("{}", book.balance(&name)),
            Command::Unknown => println!("unknown"),
        }
    }
}
