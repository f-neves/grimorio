// Worker dedicado: carrega o WebAssembly e repassa cada pedido à função exportada.
import init, * as store from './pkg/prova_banco_web.js';

const started = performance.now();
const loaded = init().then(() => performance.now() - started);

self.onmessage = async ({ data: { id, method, args } }) => {
  try {
    const loadMs = await loaded;
    const result = method === 'load_ms' ? loadMs : await store[method](...args);
    self.postMessage({ id, result });
  } catch (error) {
    self.postMessage({ id, error: String(error?.message ?? error) });
  }
};
