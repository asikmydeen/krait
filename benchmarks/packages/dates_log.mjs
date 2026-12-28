// The package dayjs.
import { once } from "node:events";
import { createReadStream } from "node:fs";
import { createInterface } from "node:readline";
import dayjs from "dayjs";
import utc from "dayjs/plugin/utc.js";

dayjs.extend(utc);
let sundays = 0;
let out = "";
for await (const line of createInterface({ input: createReadStream(process.argv[2]) })) {
  const t = dayjs.utc(line).add(90, "minute");
  if (t.day() === 0) sundays++;
  out += t.format("DD.MM.YYYY HH:mm:ss") + "\n";
  if (out.length > 65536) {
    if (!process.stdout.write(out)) await once(process.stdout, "drain");
    out = "";
  }
}
process.stdout.write(out + sundays + "\n");
