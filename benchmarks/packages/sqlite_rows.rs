// The crate rusqlite, with the SQLite of the system.
use rusqlite::{params, Connection};

fn main() -> rusqlite::Result<()> {
    let rows: i64 = std::env::args().nth(1).unwrap().parse().unwrap();
    let mut db = Connection::open_in_memory()?;
    db.execute_batch("create table items(id integer primary key, name text, price integer, weight real)")?;
    let t = db.transaction()?;
    {
        let mut add = t.prepare("insert into items(name, price, weight) values (?, ?, ?)")?;
        for i in 0..rows {
            add.execute(params![format!("item {i}"), i * 7 % 10000, i as f64 * 0.25])?;
        }
    }
    t.commit()?;
    let mut q = db.prepare("select id, name, price, weight from items where price >= ?")?;
    let mut found = q.query([100])?;
    let (mut sum, mut letters, mut weight) = (0, 0, 0.0);
    while let Some(r) = found.next()? {
        sum += r.get::<_, i64>("id")? * r.get::<_, i64>("price")?;
        letters += r.get::<_, String>("name")?.len();
        weight += r.get::<_, f64>("weight")?;
    }
    println!("{} {} {}", sum, letters, weight as i64);
    Ok(())
}
