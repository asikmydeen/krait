// The package dayjs.
import { readFileSync } from "node:fs";
import dayjs from "dayjs";
import utc from "dayjs/plugin/utc.js";

dayjs.extend(utc);
let sundays = 0;
const out = [];
for (const line of readFileSync(process.argv[2], "utf8").split("\n")) {
  if (line === "") continue;
  const t = dayjs.utc(line).add(90, "minute");
  if (t.day() === 0) sundays++;
  out.push(t.format("DD.MM.YYYY HH:mm:ss"));
}
process.stdout.write(out.join("\n") + "\n" + sundays + "\n");
