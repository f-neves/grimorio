// Cabeçalhos de segurança da prévia. A CSP é a do aplicativo (tauri.conf.json), mais a
// soma do script embutido no index.html, que muda a cada montagem.
//
//   node tools/preview/security.mjs <pasta do site>
//
// Copia o `_headers` para dentro do site, com eles no lugar de `{security}`.
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

/** Os cabeçalhos, por nome, para a página dada. */
export function securityHeaders(html) {
  const inline = [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/g)]
    .filter(([, attributes]) => !/\ssrc=/.test(attributes))
    .map(([, , code]) => `'sha256-${createHash('sha256').update(code).digest('base64')}'`);
  // Sem o script que abre a página, ou com outro formato de página, a soma não serviria.
  if (inline.length !== 1) throw new Error(`esperava um script embutido no index.html, há ${inline.length}`);
  const policy = {
    'default-src': "'self'",
    'script-src': `'self' 'wasm-unsafe-eval' ${inline[0]}`,
    'style-src': "'self' 'unsafe-inline'",
    'img-src': "'self' https://cards.scryfall.io",
    'connect-src': "'self' https://api.scryfall.com",
    'worker-src': "'self'",
    'object-src': "'none'",
    'base-uri': "'self'",
    'form-action': "'self'",
    'frame-ancestors': "'none'",
  };
  return {
    'Content-Security-Policy': Object.entries(policy).map((rule) => rule.join(' ')).join('; '),
    // O scanner é do aplicativo Android. Se um dia houver um no site, `camera=()` o barra.
    'Permissions-Policy': 'camera=(), microphone=(), geolocation=(), payment=(), usb=()',
    'X-Content-Type-Options': 'nosniff',
    'Referrer-Policy': 'no-referrer',
  };
}

if (import.meta.main) {
  const site = process.argv[2];
  const headers = securityHeaders(readFileSync(join(site, 'index.html'), 'utf8'));
  const lines = Object.entries(headers).map(([name, value]) => `  ${name}: ${value}`).join('\n');
  const template = readFileSync(join(import.meta.dirname, '_headers'), 'utf8');
  if (template.split('{security}').length !== 2) throw new Error('o _headers não tem um lugar, e um só, para {security}');
  writeFileSync(join(site, '_headers'), template.replace('{security}', () => lines));
}
