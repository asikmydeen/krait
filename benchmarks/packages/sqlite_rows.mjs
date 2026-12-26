import { DatabaseSync } from "node:sqlite";

const rows = parseInt(process.argv[2], 10);
const db = new DatabaseSync(":memory:");
db.exec("create table items(id integer primary key, name text, price integer, weight real)");
db.exec("begin");
const add = db.prepare("insert into items(name, price, weight) values (?, ?, ?)");
for (let i = 0; i < rows; i++) add.run(`item ${i}`, (i * 7) % 10000, i * 0.25);
db.exec("commit");
let sum = 0n;
let letters = 0;
let weight = 0;
for (const r of db.prepare("select id, name, price, weight from items where price >= ?").iterate(100)) {
  sum += BigInt(r.id * r.price);
  letters += r.name.length;
  weight += r.weight;
}
console.log(`${sum} ${letters} ${Math.trunc(weight)}`);
