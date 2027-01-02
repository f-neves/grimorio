// O envio das imagens guardadas ao computador, com o leitor de mentira da montagem de desenvolvimento
// (crates/grimorio-web/src/memory/scan.rs). Nenhuma câmera, nenhuma rede e nenhuma imagem de verdade.
//
//   tools/ci/dev-page.sh <pasta>
//   node tools/ci/scan-send.mjs <pasta> [pedaços do nome de um caso]
//
// Com `CAPTURES=<pasta>`, guarda ali uma imagem de cada tela.
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { closingTabs, errorIn, sleep, withChrome } from './chrome.mjs';
import { SETTLED, doubt, same, screen } from './scan-page.mjs';

const [dist = 'dist', ...wanted] = process.argv.slice(2);
const captures = process.env.CAPTURES;

const VIEW = `document.querySelector('.scan-view')`;
const TITLE = '.scan-title';
const ENTER = 'Enviar ao computador';
const FAULTS = {
  NotFound: 'Não achei o computador. Confira se o programa está aberto e na mesma rede.',
  NotTheOne: 'Quem respondeu não é o computador do código. Nada foi enviado.',
  Refused: 'O computador recusou o envio. Use o código novo que aparece nele.',
  ComputerFull: 'O computador não conseguiu guardar as imagens. Veja se há espaço nele. Nenhuma imagem foi apagada.',
  Dropped: 'O envio parou. Nenhuma imagem foi apagada.',
  Stopped: 'O envio parou. Nenhuma imagem foi apagada.',
  Unsure: 'Não deu para confirmar se chegou. Veja no computador. Nenhuma imagem foi apagada.',
  NoCode: 'Aponte para o código de novo.',
  Unreadable: 'Não consegui ler as imagens deste celular. Nada foi enviado.',
};
const GATES = {
  Denied: 'Sem essa permissão o envio não funciona. Ela fica nos ajustes do Android, em Dispositivos por perto.',
  NoWifi: 'Ligue o Wi-Fi na mesma rede do computador. As imagens não vão pelos dados móveis.',
  Vpn: 'Há uma VPN ligada. Desligue-a para enviar.',
  TooOld: 'O envio precisa do Android 10 ou mais novo.',
  Nothing: 'Não há imagem para enviar.',
};

async function shoot(t, name) {
  if (!captures) return;
  await sleep(200);
  const { data } = await t.send('Page.captureScreenshot', { format: 'png' });
  mkdirSync(captures, { recursive: true });
  writeFileSync(join(captures, `${name}.png`), Buffer.from(data, 'base64'));
}

/** Os botões à vista no pé. */
const buttons = (t) => t.run(`[...document.querySelectorAll('.scan-foot button:not(.away)')].map((one) => one.textContent.trim()).join(' | ')`);
const shows = (t, text) => t.until(`"${text}"`, `document.querySelector('.scan-page').innerText.includes(${JSON.stringify(text)})`);
const count = async (t, what) => (await t.asked()).filter((one) => one === what).length;
/** Os pedidos desde o último que se olhou. */
const since = async (t, at) => (await t.asked()).slice(at).filter((one) => one !== 'kept_images');

/** Duas imagens guardadas, e a câmera parada. */
async function kept(open, options) {
  const t = await open(options);
  await t.title('Pronto para ler');
  await t.start();
  for (const reading of [1, 2]) await t.read({ leu: reading, decisao: doubt(`Carta ${reading}`, '10', '11') }, { saiu: reading });
  await t.waits(2);
  return t;
}
async function terms(t) {
  await sleep(SETTLED);
  await t.quick(`document.querySelector('.scan-strip')`);
  await t.says('Esta leva', 'h1');
  await t.until('as imagens', `botao('${ENTER}')`);
}
/** Da câmera até a pergunta do envio. */
async function offer(t) {
  await t.tap('Pausar');
  await terms(t);
  await t.tap(ENTER);
  await t.title('Enviar ao computador?');
}
async function seek(t) {
  await t.tap('Continuar');
  await t.title('Aponte para o código');
  await shows(t, 'Chegue perto');
}
async function sends(t) {
  await t.read({ codigo: 'achou' });
  await t.title('Enviando as imagens');
}

const CASES = {
  async 'do toque em Enviar até as imagens no computador, e de volta à leva'(open) {
    const t = await kept(open);
    const view = await t.place(VIEW);
    await t.tap('Pausar');
    await terms(t);
    // O que se mudou nos padrões, e ainda não se gravou, espera.
    const proxies = `[...document.querySelectorAll('.scan-terms input[type=checkbox]')].at(-1)`;
    await t.run(`${proxies}.click()`);
    const at = (await t.asked()).length;
    await sleep(SETTLED);
    await t.quick(`botao('${ENTER}')`);
    // O dedo que sobra não continua por ninguém.
    await t.again(`document.querySelectorAll('.scan-foot button')[1] ?? document.body`);
    await t.title('Enviar ao computador?');
    await shows(t, 'São 2 imagens, 0,9 MB. As imagens vão direto para o computador, pelo Wi-Fi de casa. Nada passa pela internet.');
    same('sem pergunta do Android', await t.run(`document.body.innerText.includes('dispositivos por perto')`), false);
    same('nada ainda', await since(t, at), ['send_gate']);
    await shoot(t, 'pergunta');
    await seek(t);
    same('a câmera no lugar dela', await t.place(VIEW), view);
    same('a página se abre', await t.run(`document.documentElement.hasAttribute('data-camera')`), true);
    await t.read({ codigo: 'NotOurs' });
    await shows(t, 'Este não é o código do programa que recebe as imagens.');
    await t.read({ codigo: 'NotHome' });
    await shows(t, 'O endereço deste código não é de rede de casa. Nada foi enviado.');
    // A lanterna é a de sempre, e o resto é das cartas.
    await t.read({ lanterna: false });
    await t.until('a lanterna', `document.querySelector('[aria-label="Lanterna"]')`);
    same('só ela', await t.run(`[...document.querySelectorAll('.scan-frame button')].map((one) => one.ariaLabel).join()`), 'Lanterna');
    await t.quick(VIEW);
    await t.until('o foco', `sessionStorage.getItem('leitor-pedidos').includes('focus')`);
    await sends(t);
    await t.read({ codigo: 'achou' });
    same('a página se fecha', await t.run(`document.documentElement.hasAttribute('data-camera')`), false);
    await shows(t, 'Ligando ao computador…');
    same('sem barra ainda', await t.run(`document.querySelector('.scan-progress progress').checkVisibility()`), false);
    await t.read({ envio: { Progress: [400_000, 900_000] } });
    await shows(t, '0,4 de 0,9 MB');
    same('a barra', await t.run(`(({ value, max }) => value + ' de ' + max)(document.querySelector('.scan-progress progress'))`), '400000 de 900000');
    await shoot(t, 'enviando');
    await t.read({ envio: { Progress: [900_000, 900_000] } });
    await t.title('Conferindo…');
    await t.read({ envio: { Done: 2 } });
    await shows(t, '2 imagens chegaram ao computador. Elas continuam neste celular.');
    same('um envio só', await count(t, 'send_images'), 1);
    await shoot(t, 'chegaram');
    await t.tap('Voltar');
    await t.says('Esta leva', 'h1');
    await shows(t, '2 imagens chegaram ao computador.');
    await shows(t, 'Em dúvida: 2.');
    await t.until('à vista', `(() => { const { top, bottom } = document.querySelector('.scan-sent').getBoundingClientRect(); return top > 0 && bottom < innerHeight; })()`);
    await t.until('o foco', `document.activeElement.textContent.trim() === 'Imagens das cartas'`);
    same('o que se mudou', await t.run(`${proxies}.checked`), true);
    await shoot(t, 'de-volta');
    await t.run('history.back()');
    await t.hint('Parei enquanto você enviava as imagens.');
    const before = (await t.asked()).length;
    await t.start();
    const after = await since(t, before);
    same('volta a ler sem abrir', [after.includes('start'), after.includes('open')], [true, false]);
    same('nem fechou', await count(t, 'close'), 0);
    same('a câmera, de volta', await t.place(VIEW), view);
  },

  async 'cada motivo para não dar tem a sua frase, e o que fazer'(open) {
    const t = await kept(open);
    await t.tap('Pausar');
    await terms(t);
    const offers = { Denied: 'Tentar de novo | Abrir as configurações do Android', TooOld: 'Voltar', Nothing: 'Voltar' };
    for (const [gate, text] of Object.entries(GATES)) {
      await t.set('leitor-envio', gate);
      await t.tap(ENTER);
      await shows(t, text);
      same(gate, await buttons(t), offers[gate] ?? 'Voltar | Tentar de novo');
      await shoot(t, `sem-${gate}`);
      if (!offers[gate] || gate === 'Denied') {
        await t.set('leitor-envio', 'Ready');
        await t.tap('Tentar de novo');
        await t.title('Enviar ao computador?');
      }
      await t.tap('Voltar');
      await t.says('Esta leva', 'h1');
    }
    same('nada saiu', [await count(t, 'find_computer'), await count(t, 'send_images')], [0, 0]);
  },

  async 'a pergunta do Android só vem depois da frase, e a recusa se diz'(open) {
    const t = await kept(open, { storage: { 'leitor-envio': 'Ask', 'leitor-permissao': 'Denied' } });
    await offer(t);
    await shows(t, 'O Android vai pedir para achar dispositivos por perto. É para falar com o computador.');
    same('ainda não perguntou', await count(t, 'ask_network'), 0);
    await shoot(t, 'pergunta-android');
    await t.tap('Continuar');
    await shows(t, GATES.Denied);
    same('uma pergunta', await count(t, 'ask_network'), 1);
    await t.tap('Abrir as configurações do Android');
    same('as configurações', await count(t, 'open_settings'), 1);
    // Quem volta de lá com a permissão dada não toca em nada.
    await t.set('leitor-envio', 'Ask');
    await t.set('leitor-permissao', 'Ready');
    await t.run(`document.dispatchEvent(new Event('visibilitychange', { bubbles: true }))`);
    await t.title('Enviar ao computador?');
    await seek(t);
    same('duas perguntas', await count(t, 'ask_network'), 2);
  },

  async 'cada fim do envio tem a sua frase, e o seguinte pede outro código'(open) {
    const t = await kept(open);
    await offer(t);
    await seek(t);
    for (const [fault, text] of Object.entries(FAULTS)) {
      await sends(t);
      await t.read({ envio: { Progress: [1, 40] } }, { envio: { Failed: fault } });
      await shows(t, text);
      const title = { Unsure: 'Não sei se chegou' }[fault] ?? 'O envio não terminou';
      await t.title(title);
      await shoot(t, `fim-${fault}`);
      const next = fault === 'Unreadable' ? 'Voltar' : 'Voltar | Apontar de novo';
      same(fault, await buttons(t), next);
      if (fault === 'Unreadable') break;
      await t.tap('Apontar de novo');
      // Para onde elas vão já se disse.
      await shows(t, 'Chegue perto');
    }
    same('um código por envio', await count(t, 'find_computer'), await count(t, 'send_images'));
  },

  async 'a rede que muda depois do código se diz, e nada foi enviado'(open) {
    const t = await kept(open);
    await offer(t);
    await seek(t);
    for (const gate of ['NoWifi', 'Vpn', 'Denied']) {
      await sends(t);
      await t.read({ envio: { Blocked: gate } });
      await shows(t, `Nada foi enviado. ${GATES[gate]}`);
      await t.tap('Tentar de novo');
      await t.title('Enviar ao computador?');
      await seek(t);
    }
    await sends(t);
    await t.read({ envio: { Blocked: 'Ready' } });
    await shows(t, FAULTS.NoCode);
    await t.tap('Apontar de novo');
    await shows(t, 'Chegue perto');
    await sends(t);
    await t.set('leitor-envio', 'Ask');
    await t.read({ envio: { Blocked: 'Ask' } });
    await shows(t, 'Nada foi enviado. São 2 imagens');
    await shows(t, 'O Android vai pedir');
    await seek(t);
  },

  async 'a câmera que falta ou para, e a pessoa que sai do aplicativo'(open) {
    const t = await kept(open);
    await offer(t);
    for (const [state, text, next] of [
      ['pergunta', 'O Grimório precisa da câmera para ler o código.', 'Voltar | Permitir a câmera'],
      ['negada', 'O Grimório precisa da câmera para ler o código.', 'Apontar de novo | Abrir as configurações do Android'],
      ['ocupada', 'Outro aplicativo está usando a câmera.', 'Voltar | Apontar de novo'],
    ]) {
      await t.set('leitor-estado', state);
      await t.tap(await t.run(`!!botao('Continuar')`) ? 'Continuar' : 'Apontar de novo');
      await shows(t, text);
      await t.until(next, `[...document.querySelectorAll('.scan-foot button:not(.away)')].map((one) => one.textContent.trim()).join(' | ') === ${JSON.stringify(next)}`);
      same(`${state}: opaca`, await t.run(`document.documentElement.hasAttribute('data-camera')`), false);
      if (state === 'pergunta') {
        await t.set('leitor-estado', '');
        await t.tap('Permitir a câmera');
        await shows(t, 'Chegue perto');
        await t.read({ codigo: { parou: 'A câmera caiu.' } });
        await shows(t, 'A câmera caiu.');
      }
    }
    await t.set('leitor-estado', '');
    await t.tap('Apontar de novo');
    await shows(t, 'Chegue perto');
    await t.run(`Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'hidden' }); document.dispatchEvent(new Event('visibilitychange', { bubbles: true }))`);
    await shows(t, 'Parei porque você saiu desta tela.');
    same('largou a câmera', (await t.asked()).at(-1), 'stop_finding');
    await t.run(`delete document.visibilityState; document.dispatchEvent(new Event('visibilitychange', { bubbles: true }))`);
    // O código que chega tarde não manda nada.
    await t.read({ codigo: 'achou' });
    await sleep(100);
    same('nada saiu', await count(t, 'send_images'), 0);
  },

  async 'o envio que se para no meio diz como acabou, e recomeça do código'(open) {
    const t = await kept(open);
    await offer(t);
    await seek(t);
    await sends(t);
    await t.read({ envio: { Progress: [10, 40] } });
    await t.tap('Parar o envio');
    await shows(t, FAULTS.Stopped);
    same('uma parada', await count(t, 'stop_sending'), 1);
    await t.tap('Apontar de novo');
    await shows(t, 'Chegue perto');
    await sends(t);
    await t.read({ envio: { Progress: [10, 40] } });
    // O voltar também para, e diz nas imagens o que houve.
    await t.run('history.back()');
    await t.says('Esta leva', 'h1');
    await t.until('como acabou', `texto('.scan-sent') === ${JSON.stringify(FAULTS.Stopped)}`);
    same('duas paradas', await count(t, 'stop_sending'), 2);
    await shoot(t, 'parado-na-volta');
    await t.tap(ENTER);
    await t.title('Enviar ao computador?');
    await seek(t);
    await sends(t);
    await t.read({ envio: { Done: 2 } });
    await shows(t, '2 imagens chegaram');
  },

  async 'voltar ou sair da tela em cada passo não deixa nada aberto'(open) {
    const steps = [
      ['na pergunta', offer, null],
      ['procurando', async (t) => { await offer(t); await seek(t); }, 'stop_finding'],
      ['enviando', async (t) => { await offer(t); await seek(t); await sends(t); }, 'stop_sending'],
      ['conferindo', async (t) => { await offer(t); await seek(t); await sends(t); await t.read({ envio: { Progress: [40, 40] } }); await t.title('Conferindo…'); }, 'stop_sending'],
      ['no fim', async (t) => { await offer(t); await seek(t); await sends(t); await t.read({ envio: { Failed: 'Unsure' } }); await t.title('Não sei se chegou'); }, null],
    ];
    for (const [name, reach, order] of steps) {
      for (const how of ['voltar', 'sair']) {
        const t = await kept(open);
        await reach(t);
        const at = (await t.asked()).length;
        if (how === 'voltar') {
          await t.run('history.back()');
          await t.says('Esta leva', 'h1');
          same(`${name}, o que se pediu`, (await since(t, at)).filter((one) => one.startsWith('stop')), order ? [order] : []);
          await t.until(`${name}, dá para enviar`, `botao('${ENTER}')`);
          if (name === 'no fim') await shows(t, FAULTS.Unsure);
          await t.run('history.back()');
          await t.until('a câmera', VIEW);
          await t.start();
        } else {
          await t.go('/menus');
          await t.gone('.scan-page');
          same(`${name}, ao sair`, (await t.asked()).at(-1), 'close');
          // De volta, nada diz que as imagens chegaram: o que não se viu acabar não se conta.
          await t.go('/camera');
          await t.hint('Pausada.');
          await terms(t);
          await shows(t, 'Em dúvida: 2.');
          same(`${name}, de volta`, await t.run(`/cheg(ou|aram)|envio/.test(document.querySelector('.scan-page').innerText)`), false);
        }
        same(`${name}, ${how}: a marca`, await t.run(`document.documentElement.hasAttribute('data-camera')`), how === 'voltar');
      }
    }
  },

  async 'quem ouve sabe de cada passo uma vez, e não do andamento'(open) {
    const t = await kept(open);
    await offer(t);
    await t.run(`globalThis.ouvido = []; new MutationObserver(() => { const said = texto('.scan-page > [role=status]'); if (said && said !== ouvido.at(-1)) ouvido.push(said); })
      .observe(document.querySelector('.scan-page > [role=status]'), { childList: true, characterData: true, subtree: true })`);
    const heard = async () => JSON.parse(await t.run('JSON.stringify(ouvido.splice(0))'));
    await seek(t);
    await t.read({ codigo: 'NotOurs' });
    await shows(t, 'Este não é');
    await sleep(100);
    const seeking = await heard();
    same('a procura', seeking.slice(-2), ['Aponte para o código na tela do computador. Chegue perto, até ele quase encher a moldura.', 'Este não é o código do programa que recebe as imagens.']);
    await sends(t);
    for (let sent = 1; sent <= 40; sent += 1) await t.read({ envio: { Progress: [sent, 40] } });
    await t.title('Conferindo…');
    await t.read({ envio: { Failed: 'Unsure' } });
    await shows(t, FAULTS.Unsure);
    await sleep(100);
    same('o envio', await heard(), ['Enviando as imagens.', 'Conferindo…', `Não sei se chegou. ${FAULTS.Unsure}`]);
  },

  async 'cada passo cabe na tela, e a câmera é a da leva'(open) {
    for (const [name, width, height, letter] of [
      ['360', 360, 740, 1], ['390', 390, 844, 1], ['desktop', 1280, 800, 1], ['letra-2', 360, 740, 2], ['deitado', 740, 360, 1], ['deitado-letra-2', 740, 360, 2],
    ]) {
      const t = await kept(open, { width, height, letter, storage: { 'leitor-ensaio': 'sim', 'leitor-envio': 'Ask' } });
      const view = await t.place(VIEW);
      const fits = async (step) => {
        const wrong = await t.run(`(() => { const root = document.scrollingElement; const wrong = [];
          if (root.scrollWidth > innerWidth || root.scrollHeight > innerHeight) wrong.push('a página rola');
          for (const one of document.querySelectorAll('.scan-foot button:not(.away)')) { const box = one.getBoundingClientRect();
            if (box.height < 40 || box.left < 0 || box.right > innerWidth || box.bottom > innerHeight || one.scrollWidth > one.clientWidth + 1) wrong.push(one.textContent); }
          for (const one of document.querySelectorAll('.scan-cannot, .scan-body')) if (one.scrollWidth > one.clientWidth) wrong.push('largo demais');
          const title = document.querySelector('.scan-title').getBoundingClientRect();
          if (title.top < 0 || title.bottom > innerHeight) wrong.push('o título fora da vista');
          return wrong.join('; '); })()`);
        if (wrong) throw new Error(`${name}, ${step}: ${wrong}`);
        await shoot(t, `${name}-${step}`);
      };
      await t.tap('Pausar');
      await terms(t);
      await t.run(`document.querySelector('.scan-images').scrollIntoView({ block: 'end' })`);
      await fits('imagens');
      await t.tap(ENTER);
      await t.title('Enviar ao computador?');
      await fits('pergunta');
      await seek(t);
      await t.read({ lanterna: false }, { codigo: 'NotHome' });
      await shows(t, 'O endereço deste código');
      same(`${name}: a câmera`, await t.place(VIEW), view);
      await fits('procurando');
      await sends(t);
      await t.read({ envio: { Progress: [400_000, 900_000] } });
      await shows(t, '0,4 de 0,9 MB');
      await fits('enviando');
      await t.read({ envio: { Blocked: 'Denied' } });
      await shows(t, 'Nada foi enviado. Sem essa permissão');
      await fits('recusada');
      await t.set('leitor-envio', 'Ready');
      await t.tap('Tentar de novo');
      await t.title('Enviar ao computador?');
      await seek(t);
      await sends(t);
      await t.read({ envio: { Failed: 'ComputerFull' } });
      await shows(t, FAULTS.ComputerFull);
      await fits('computador-cheio');
    }
  },
};

const chosen = Object.entries(CASES).filter(([name]) => !wanted.length || wanted.some((one) => name.includes(one)));
if (!chosen.length) throw new Error('nenhum caso com esse nome');
let failed = 0;
await withChrome(dist, async (browser, origin) => {
  const errors = [];
  browser.listen((message) => {
    const error = errorIn(message);
    if (error) errors.push(error);
  });
  for (const [name, run] of chosen) {
    errors.length = 0;
    try {
      await closingTabs((keep) => run(async (options) => keep(await screen(browser, origin, options))));
      if (errors.length) throw new Error(`erros no console: ${errors.join(' | ')}`);
      console.log(`ok     ${name}`);
    } catch (error) {
      failed += 1;
      console.log(`FALHOU ${name}\n  ${error.message}`);
    }
  }
});
if (failed) {
  console.log(`${failed} de ${chosen.length} falharam`);
  process.exitCode = 1;
}
