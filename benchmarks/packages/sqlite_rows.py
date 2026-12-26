import sqlite3
import sys

rows = int(sys.argv[1])
db = sqlite3.connect(":memory:")
db.execute("create table items(id integer primary key, name text, price integer, weight real)")
with db:
    for i in range(rows):
        db.execute("insert into items(name, price, weight) values (?, ?, ?)", (f"item {i}", i * 7 % 10000, i * 0.25))
sum = letters = 0
weight = 0.0
for id, name, price, w in db.execute("select id, name, price, weight from items where price >= ?", (100,)):
    sum += id * price
    letters += len(name)
    weight += w
print(sum, letters, int(weight))
