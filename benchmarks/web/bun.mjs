// The same answers with Bun: `bun bun.mjs PORT WORKERS [CERT KEY]`. With several workers it
// starts itself again, since only Linux deals connections out between listeners on one port;
// elsewhere one of them gets nearly all.
const [port, workers, cert, key] = process.argv.slice(2);

if (Number(workers) > 1 && !process.env.WORKER) {
  const all = [];
  for (let i = 0; i < Number(workers); i++) {
    all.push(Bun.spawn(['bun', import.meta.path, port, workers, ...(cert ? [cert, key] : [])], { env: { ...process.env, WORKER: '1' } }));
  }
  await Promise.all(all.map((p) => p.exited));
} else {
  Bun.serve({
    hostname: '127.0.0.1',
    port: Number(port),
    reusePort: Number(workers) > 1,
    ...(cert ? { tls: { cert: Bun.file(cert), key: Bun.file(key) } } : {}),
    fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/plaintext') return new Response('Hello, World!');
      if (path === '/json') return Response.json({ message: 'Hello, World!', id: 42 });
      return new Response('not found', { status: 404 });
    },
  });
}
