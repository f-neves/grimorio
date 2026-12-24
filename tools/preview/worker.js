// Só recebe o que não é arquivo do site. Endereço de arquivo é o que tem ponto no
// último trecho (CONTRACTS.md): 404. O resto é tela: index.html, com os cabeçalhos que
// o `_headers` dá a ele.
//
// O `_headers` não vale para resposta feita aqui: o 404 leva os seus.
const ABSENT = {
  'Cache-Control': 'no-store',
  'Content-Security-Policy': "default-src 'none'; frame-ancestors 'none'",
  'Referrer-Policy': 'no-referrer',
  'Strict-Transport-Security': 'max-age=31536000',
  'X-Content-Type-Options': 'nosniff',
  'X-Robots-Tag': 'noindex',
};

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname.split('/').pop().includes('.')) {
      return new Response('Arquivo ausente', { status: 404, headers: ABSENT });
    }
    return env.ASSETS.fetch(new URL('/', url));
  },
};
