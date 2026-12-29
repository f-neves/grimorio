// Um servidor de mentira para as provas da rede da conta e do índice de impressões, que rodam no Chrome. Responde às
// páginas de outro endereço como o Supabase: qualquer origem, e o `Content-Range` à vista.
// Fica de pé enquanto o comando roda, e sai com o resultado dele.
//
//   node tools/ci/account.mjs cargo test --package grimorio-supabase --target wasm32-unknown-unknown --locked -- --include-ignored
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';

const CORS = {
  'access-control-allow-origin': '*',
  'access-control-allow-methods': 'GET,HEAD,PUT,PATCH,POST,DELETE,OPTIONS',
};
const EXPOSED = { 'access-control-expose-headers': 'Content-Range' };
const JSON_TYPE = { 'content-type': 'application/json' };
const SESSION = {
  access_token: 'acesso',
  refresh_token: 'renova',
  expires_in: 3600,
  user: { id: 'ana', email: 'ana@exemplo.invalid' },
};

/** O que chegou à outra porta: nada pode chegar por um desvio. */
let strays = [];

// O que o navegador manda sozinho em todo pedido a outra origem. O `origin` é o que o CORS exige.
const USUAL = /^(host|connection|pragma|cache-control|user-agent|accept|accept-encoding|accept-language|origin|sec-fetch-.*|sec-ch-ua.*)$/;

const ROUTES = {
  // O índice de impressões: diz o que mais veio no pedido, que é nada.
  '/impressoes-3.json': (res, req) => {
    const more = Object.keys(req.headers).filter((name) => !USUAL.test(name));
    res.writeHead(200, JSON_TYPE).end(`${req.method} ${req.url} ${more.length ? `com ${more}` : 'sem mais nada'}`);
  },
  '/auth/v1/token': (res) => res.writeHead(200, JSON_TYPE).end(JSON.stringify(SESSION)),
  '/auth/v1/logout': (res) => res.writeHead(204).end(),
  '/rest/v1/coisas': (res) =>
    res.writeHead(206, { ...JSON_TYPE, ...EXPOSED, 'content-range': '0-0/7' }).end('[{"id":1}]'),
  '/sem-expor': (res) => res.writeHead(206, { ...JSON_TYPE, 'content-range': '0-0/7' }).end('[]'),
  '/desvio': (res) => res.writeHead(307, { location: `${address(other)}/desviado` }).end(),
  '/desviados': (res) => {
    res.writeHead(200, JSON_TYPE).end(JSON.stringify(strays));
    strays = [];
  },
  '/calado': () => {},
  '/para-no-meio': (res) => res.writeHead(200, JSON_TYPE).write('[1,'),
  // Mais demorado, no todo, do que o prazo do teste.
  '/devagar': (res) => {
    res.writeHead(200, JSON_TYPE);
    let left = 8;
    const timer = setInterval(() => {
      res.write('1');
      left -= 1;
      if (left) return;
      clearInterval(timer);
      res.end();
    }, 100);
  },
};

const server = createServer((req, res) => {
  for (const [name, value] of Object.entries(CORS)) res.setHeader(name, value);
  if (req.method === 'OPTIONS') {
    const asked = req.headers['access-control-request-headers'] ?? '';
    res.writeHead(204, { 'access-control-allow-headers': asked }).end();
    return;
  }
  const route = ROUTES[new URL(req.url, 'http://x').pathname];
  if (route) route(res, req);
  else res.writeHead(404).end();
});
// Aceita tudo, para o desvio só não chegar aqui se o navegador não o seguir.
const other = createServer((req, res) => {
  let body = '';
  req.on('data', (part) => (body += part));
  req.on('end', () => {
    strays.push(`${req.method} ${req.url} ${body}`);
    res.writeHead(200, { ...CORS, 'access-control-allow-headers': '*', ...JSON_TYPE }).end('[]');
  });
});

// Porta livre, dada pelo sistema.
const listen = (one) => new Promise((ok, fail) => one.once('error', fail).listen(0, '127.0.0.1', ok));
const address = (one) => `http://127.0.0.1:${one.address().port}`;
await Promise.all([listen(server), listen(other)]);

const [command, ...args] = process.argv.slice(2);
if (!command) {
  console.error('uso: account.mjs <comando>');
  process.exit(2);
}
const child = spawn(command, args, {
  stdio: 'inherit',
  // Os que `grimorio-supabase/src/fetch.rs` e `grimorio-scryfall/src/fetch.rs` leem.
  env: { ...process.env, GRIMORIO_FAKE_ACCOUNT: address(server), GRIMORIO_FAKE_OTHER: address(other) },
});
child.on('error', (error) => {
  console.error(error.message);
  process.exit(1);
});
child.on('exit', (code) => process.exit(code ?? 1));
