// Carrega o worker do banco. Os outros dois arquivos saem da montagem. Os textos que
// ele manda são os de `Notice`.

// Sinal de vida: refazer uma gravação interrompida pode levar minutos sem o SQLite
// devolver a vez, e só as leituras e gravações dele no arquivo mostram que anda.
const files = self.FileSystemSyncAccessHandle?.prototype;
let told = performance.now();
for (const name of files ? ['read', 'write', 'flush'] : []) {
  const work = files[name];
  files[name] = function (...args) {
    const now = performance.now();
    if (now - told >= 10_000) {
      told = now;
      postMessage('"Busy"');
    }
    return work.apply(this, args);
  };
}

importScripts('/store-worker.js');
// Falha ao baixar ou ao iniciar não chega sozinha à página.
wasm_bindgen({ module_or_path: '/store-worker_bg.wasm' }).catch((error) => {
  const mismatched = error instanceof WebAssembly.LinkError;
  postMessage(JSON.stringify(mismatched ? 'Mismatched' : { Broken: String(error) }));
});
