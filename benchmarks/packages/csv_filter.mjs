// The package papaparse.
import { readFileSync } from "node:fs";
import Papa from "papaparse";

const { data } = Papa.parse(readFileSync(process.argv[2], "utf8"), { skipEmptyLines: true, delimiter: "," });
const names = data[0];
const [id, name, price] = ["id", "name", "price"].map((n) => names.indexOf(n));
const out = [];
for (let i = 1; i < data.length; i++) {
  const row = data[i];
  if (parseInt(row[price], 10) >= 5000) out.push([row[price], row[id], row[name]]);
}
process.stdout.write(Papa.unparse(out, { newline: "\n" }) + "\n" + out.length + "\n");
