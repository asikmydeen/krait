import { parseArgs } from "node:util";

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    width: { type: "string", short: "w", default: "800" },
    out: { type: "string", short: "o", default: "." },
    verbose: { type: "boolean", short: "v", default: false },
  },
});
const [file, ...more] = positionals;
console.log(parseInt(values.width, 10), values.out, values.verbose, file, more.join(","));
