import { readFileSync } from "node:fs";

const orders = JSON.parse(readFileSync(process.argv[2], "utf8"));
let all = 0;
const out = [];
for (const order of orders) {
  let total = 0;
  for (const item of order.items) total += item.count * item.price;
  all += total;
  if (total > 50000) {
    order.total = total;
    out.push(order);
  }
}
process.stdout.write(JSON.stringify(out) + "\n" + all + "\n");
