// Só recebe o que não é arquivo do site. Endereço de arquivo é o que tem ponto no
// último trecho (CONTRACTS.md): 404. O resto é tela: index.html.
//
// O `_headers` não vale para resposta feita aqui, então estes se repetem.
const HEADERS = {
  'X-Robots-Tag': 'noindex',
  'X-Content-Type-Options': 'nosniff',
  'Referrer-Policy': 'no-referrer',
};

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname.split('/').pop().includes('.')) {
      const headers = { ...HEADERS, 'Cache-Control': 'no-store' };
      return new Response('Arquivo ausente', { status: 404, headers });
    }
    const page = await env.ASSETS.fetch(new URL('/', url));
    const headers = new Headers(page.headers);
    for (const [name, value] of Object.entries(HEADERS)) headers.set(name, value);
    headers.set('Cache-Control', 'no-cache');
    return new Response(page.body, { status: page.status, headers });
  },
};
