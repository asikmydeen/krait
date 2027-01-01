// The API of server.snru as one writes it for Node.js or Bun: with the server and the
// SQLite that they bring. `node server.mjs PORT WORKERS DATABASE`.
import cluster from "node:cluster";
import http from "node:http";

const [port, workers, path] = [Number(process.argv[2]), Number(process.argv[3]), process.argv[4]];
const Database = process.versions.bun ? (await import("bun:sqlite")).Database : (await import("node:sqlite")).DatabaseSync;

function open() {
    const db = new Database(path);
    db.exec("PRAGMA busy_timeout = 5000; PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL");
    return db;
}

/** What is wrong with a new item, or nothing. */
function fault(item) {
    if (item === null || typeof item !== "object" || Array.isArray(item)) return "the body is not a JSON object";
    if (Object.keys(item).some((key) => key !== "name" && key !== "price")) return "unknown key; an item has a name and a price";
    if (typeof item.name !== "string") return "name is not a text";
    const size = Buffer.byteLength(item.name);
    if (size < 1 || size > 200) return "name has to be 1 to 200 bytes long";
    if (!Number.isSafeInteger(item.price) || item.price < 0) return "price is not a whole number from 0 up";
}

function serve() {
    const db = open();
    const one = db.prepare("SELECT id, name, price FROM items WHERE id = ?");
    const many = db.prepare("SELECT id, name, price FROM items WHERE id >= ? ORDER BY id LIMIT ?");
    const insert = db.prepare("INSERT INTO items (name, price) VALUES (?, ?)");

    function respond(res, status, value) {
        const body = JSON.stringify(value);
        res.writeHead(status, { "Content-Type": "application/json", "Content-Length": Buffer.byteLength(body) });
        res.end(body);
    }

    function add(res, body) {
        let item;
        try {
            item = JSON.parse(body);
        } catch {
            return respond(res, 400, { error: "bad JSON" });
        }
        const why = fault(item);
        if (why) return respond(res, 400, { error: why });
        respond(res, 201, one.get(Number(insert.run(item.name, item.price).lastInsertRowid)));
    }

    const server = http.createServer((req, res) => {
        const [where, query] = req.url.split("?", 2);
        if (where === "/health") return respond(res, req.method === "GET" ? 200 : 405, req.method === "GET" ? { ok: true } : { error: "use GET" });
        if (where === "/items" && req.method === "POST") {
            const parts = [];
            req.on("data", (part) => parts.push(part));
            return req.on("end", () => add(res, Buffer.concat(parts).toString()));
        }
        if (where === "/items" && req.method === "GET") {
            const options = new URLSearchParams(query);
            const [from, limit] = [Number(options.get("from") ?? 0), Number(options.get("limit") ?? 20)];
            if (!(from >= 0 && limit >= 1 && limit <= 100)) return respond(res, 400, { error: "from is a number, and limit one from 1 to 100" });
            return respond(res, 200, { items: many.all(from, limit) });
        }
        if (where === "/items") return respond(res, 405, { error: "use GET or POST" });
        if (/^\/items\/\d{1,15}$/.test(where)) {
            if (req.method !== "GET") return respond(res, 405, { error: "use GET" });
            const item = one.get(Number(where.slice(7)));
            return respond(res, item ? 200 : 404, item ?? { error: "no such item" });
        }
        respond(res, 404, { error: "no such path" });
    });
    server.listen(port, "127.0.0.1");
}

if (cluster.isPrimary) {
    open().exec("CREATE TABLE IF NOT EXISTS items (id INTEGER PRIMARY KEY, name TEXT NOT NULL, price INTEGER NOT NULL)");
    if (workers === 1) {
        serve();
    } else {
        for (let i = 0; i < workers; i++) cluster.fork();
        cluster.on("exit", () => cluster.fork());
    }
} else {
    serve();
}
