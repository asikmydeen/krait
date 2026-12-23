pub enum Command { Deposit(String, i64), Withdraw(String, i64), Balance(String), Unknown }

pub fn parse(line: &str) -> Command {
    let words: Vec<&str> = line.split(' ').collect();
    match words[..] {
        ["deposit", name, amount] => Command::Deposit(name.to_string(), amount.parse().unwrap()),
        ["withdraw", name, amount] => Command::Withdraw(name.to_string(), amount.parse().unwrap()),
        ["balance", name] => Command::Balance(name.to_string()),
        _ => Command::Unknown,
    }
}
