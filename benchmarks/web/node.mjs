// The same answers with Node.js: `node node.mjs PORT WORKERS [CERT KEY]`.
import http from 'node:http';
import https from 'node:https';
import cluster from 'node:cluster';
import { readFileSync } from 'node:fs';

const [port, workers, cert, key] = process.argv.slice(2);

function answer(request, response) {
  let status = 200, type = 'text/plain; charset=utf-8', body = 'Hello, World!';
  if (request.url === '/json') {
    type = 'application/json';
    body = JSON.stringify({ message: 'Hello, World!', id: 42 });
  } else if (request.url !== '/plaintext') {
    status = 404;
    body = 'not found';
  }
  response.writeHead(status, { 'Content-Type': type, 'Content-Length': Buffer.byteLength(body) });
  response.end(body);
}

if (Number(workers) > 1 && cluster.isPrimary) {
  for (let i = 0; i < Number(workers); i++) cluster.fork();
} else if (cert) {
  https.createServer({ cert: readFileSync(cert), key: readFileSync(key), ALPNProtocols: ['http/1.1'] }, answer).listen(Number(port), '127.0.0.1');
} else {
  http.createServer(answer).listen(Number(port), '127.0.0.1');
}
