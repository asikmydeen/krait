//! Ports of `std::task`: `runtime/port.c` for the interpreter, which has to do the same where one thread uses
//! a port. A thread runs to its end where it starts here. So nobody can take what it sends meanwhile, and that
//! always has room: natively somebody could have made some.

use super::tasks::{stand, Queue, Task};
use super::*;
use std::cell::Cell;
use std::collections::VecDeque;

/// So many values one after the other are there at once before the other tasks have a turn.
pub const STREAK: u32 = 61;

/// What tasks wait for.
pub const VALUE: usize = 0;
pub const ROOM: usize = 1;

pub struct Port {
    room: usize,
    pub closed: Cell<bool>,
    values: RefCell<VecDeque<Value>>,
    pub waiting: [Queue; 2],
}

// Nothing compares or prints them. This is for what `Value` derives.
impl PartialEq for Port {
    fn eq(&self, other: &Port) -> bool {
        std::ptr::eq(self, other)
    }
}

impl std::fmt::Debug for Port {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Port")
    }
}

/// The first task that waits there has its turn, also if it is of the thread around this one.
pub fn turn(waiting: &Queue) -> bool {
    let first: Option<Rc<Task>> = waiting.borrow_mut().pop_front();
    let Some(t) = first else { return false };
    let ready = t.told();
    stand(&ready, &t);
    true
}

impl Port {
    /// Puts `v` at the end if there is room, or `always`, and gives it back otherwise.
    pub fn put(&self, v: Value, always: bool) -> Result<(), Value> {
        if self.closed.get() || !always && self.values.borrow().len() >= self.room {
            return Err(v);
        }
        // The other thread gets all of it, and nobody else has a part.
        self.values.borrow_mut().push_back(v.with_own_storage());
        turn(&self.waiting[VALUE]);
        Ok(())
    }

    pub fn take(&self) -> Option<Value> {
        let v = self.values.borrow_mut().pop_front()?;
        if self.values.borrow().len() < self.room {
            turn(&self.waiting[ROOM]);
        }
        Some(v)
    }

    fn close(&self) {
        if !self.closed.replace(true) {
            for waiting in self.waiting.iter().rev() {
                while turn(waiting) {}
            }
        }
    }
}

/// The value that `port_take` gives: `v`, where `none` is the `Maybe::No` of its type.
pub fn maybe(v: Option<Value>, none: Value) -> Value {
    match (v, &none) {
        (Some(v), Value::Enum(e)) => Value::Enum(Rc::new(EnumData { name: e.name.clone(), variant: "Yes".to_string(), payload: vec![v] })),
        _ => none,
    }
}

/// The functions of C that `std::task` has for them.
pub fn call(symbol: &str, args: &[Value]) -> Option<Value> {
    let Value::Port(port) = deref_value(args.first()?.clone()) else { return None };
    Some(match symbol {
        "saanru_port_len" => Value::Int(port.values.borrow().len() as i64),
        "saanru_port_is_shut" => Value::Bool(port.closed.get()),
        "saanru_port_shut" => {
            port.close();
            Value::Unit
        }
        _ => return None,
    })
}

/// A builtin of ports that does not wait.
pub fn builtin(name: &str, args: &[Value], in_thread: bool) -> Option<Value> {
    if let ("port_new", [Value::Int(room), _]) = (name, args) {
        return Some(Value::Port(Rc::new(Port { room: *room as usize, closed: Cell::new(false), values: RefCell::default(), waiting: Default::default() })));
    }
    let [end, v, Value::Bool(_)] = args else { return None };
    let Value::Port(port) = deref_value(end.clone()) else { return None };
    match name {
        "port_send" => Some(Value::Bool(port.put(v.clone(), in_thread).is_ok())),
        "port_take" => Some(maybe(port.take(), v.clone())),
        _ => None,
    }
}
