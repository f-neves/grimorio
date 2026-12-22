// Carrega o worker do banco. Os outros dois arquivos saem da montagem.
importScripts('/store-worker.js');
// Falha ao baixar ou ao iniciar não chega sozinha à página. O texto é um `Notice`.
wasm_bindgen({ module_or_path: '/store-worker_bg.wasm' }).catch((error) => {
  postMessage(JSON.stringify({ Broken: String(error) }));
});
