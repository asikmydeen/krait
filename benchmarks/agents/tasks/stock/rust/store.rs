use crate::item::Item;

pub struct Store { pub items: Vec<Item> }

impl Store {
    pub fn empty() -> Store { Store { items: Vec::new() } }

    fn position(&self, id: i64) -> Option<usize> { self.items.iter().position(|i| i.id == id) }

    pub fn add(&mut self, id: i64, count: i64, price: i64) {
        match self.position(id) {
            None => self.items.push(Item { id, count, price }),
            Some(at) => {
                self.items[at].count += count;
                self.items[at].price = price;
            }
        }
    }

    pub fn value(&self) -> i64 { self.items.iter().map(|i| i.count * i.price).sum() }
}
