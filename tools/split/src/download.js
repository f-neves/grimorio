
// Daqui para baixo, o que o tools/split acrescenta: o pedaço vem com prazo e com a soma
// conferida. O `integrity` do `fetch` só entrega a resposta com o arquivo inteiro, e não
// deixa ver se ele está andando. Nada é compilado antes de a soma bater.

// Sem receber nada por este tempo, o pedido é abandonado. Rede lenta que anda não é cortada.
const STALL = 15000;
// O que já falhou é pedido à rede: o navegador pode ter guardado o arquivo errado.
const failed = new Set();

async function download(url, integrity, size) {
    // Só há em página segura. Sem ele não se confere, e sem conferir não se usa.
    if (!globalThis.crypto?.subtle) throw new Error(`${url}: sem crypto.subtle`);
    const control = new AbortController();
    let timer;
    const restart = () => {
        clearTimeout(timer);
        timer = setTimeout(() => control.abort(), STALL);
    };
    try {
        restart();
        const cache = failed.has(url.href) ? "reload" : "default";
        const reply = await fetch(url, { signal: control.signal, cache });
        if (!reply.ok) throw new Error(`${url}: ${reply.status}`);
        const reader = reply.body.getReader();
        const parts = [];
        let received = 0;
        for (;;) {
            restart();
            const { done, value } = await reader.read();
            if (done) break;
            received += value.length;
            if (received > size) throw new Error(`${url}: passou de ${size} bytes`);
            parts.push(value);
        }
        const bytes = await new Blob(parts).arrayBuffer();
        const sum = new Uint8Array(await crypto.subtle.digest("SHA-384", bytes));
        if (`sha384-${btoa(String.fromCharCode(...sum))}` !== integrity) {
            throw new Error(`${url}: integrity não confere`);
        }
        return new Response(bytes, { headers: { "content-type": "application/wasm" } });
    } catch (error) {
        failed.add(url.href);
        throw error;
    } finally {
        clearTimeout(timer);
        // A resposta que passou do tamanho ainda pode estar chegando.
        control.abort();
    }
}
