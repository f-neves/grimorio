// O "Salvar como" num cartão de memória quase cheio: a casca só diz que salvou se o arquivo está
// inteiro no cartão, lido depois de desmontar e montar de novo.
//
//   node tools/ci/app-full.mjs <novo.apk> <pasta de saída> [exfat]
//
// Cada caso se repete, porque o corte nem sempre aparece: já houve o mesmo tamanho recusado numa vez e
// cortado na outra. Todas as vezes são medidas, mesmo depois de uma falha, e a tabela fica no registro.
import { spawn } from 'node:child_process';
import { join } from 'node:path';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';
import { same } from './app-owned.mjs';
import { CARD, CSV, accept, answer, ejectCard, exists, folder, formatExfat, freeOnCard, insertCard, isOnCard, isOpen, onCard, read, replace, request, save, sum, systemOfCard } from './app-saveas.mjs';

const { Unproven, adb, apart, prove, root, start, stop, until } = device;
const [apk, out, system = 'vfat'] = process.argv.slice(2);
if (!out) {
  console.log('::error::uso: app-full.mjs <novo.apk> <pasta de saída> [exfat]');
  process.exit(2);
}
const TIMES = 5;
const LEFT_BEHIND = /Ficou lá um arquivo incompleto/;
const DAMAGED = /já existia (ficou|pode ter ficado) incompleto/;
// Num cartão a casca tem como confirmar: esta frase é para quem não tem.
const UNSURE = /Não deu para confirmar/;

/** Um texto com este tamanho exato, em bytes. */
function textOf(size) {
  const head = Buffer.from(CSV).length;
  return CSV + '1,"Carta de ensaio"\r\n'.repeat(Math.ceil((size - head) / 21)).slice(0, size - head);
}
/** Tira o que o caso anterior deixou e enche o cartão até sobrar isto, em kB. */
function leave(left) {
  root(`rm -f ${folder}/enchimento* ; sync`);
  root(`dd if=/dev/zero of=${folder}/enchimento bs=1024 count=${freeOnCard() - left} 2>/dev/null; sync`);
  const free = freeOnCard();
  // O cartão conta em blocos de até 32 kB.
  if (Math.abs(free - left) > 32) throw new Unproven(`o cartão ficou com ${free} kB livres, e não ${left}`);
  return free;
}
/** Desmonta e monta: o que estava só na memória some. O aplicativo sai antes, e volta depois. */
async function remount() {
  await stop();
  const volume = /(public:\S+) mounted/.exec(root('sm list-volumes public'))[1];
  root(`sm unmount ${volume}`);
  await until('o cartão não desmontou', () => /unmounted/.test(root('sm list-volumes public')), 30_000);
  root(`echo 3 > /proc/sys/vm/drop_caches; sm mount ${volume}`);
  await until('o cartão não voltou', () => root(`ls ${folder} 2>/dev/null || true`).includes('enchimento'), 30_000);
}
const contents = (name) => (isOnCard(name) ? adb('exec-out', `su 0 cat ${folder}/${name}`) : null);
const isSame = (found, text) => found !== null && sum(found) === sum(Buffer.from(text));

/** O que a resposta promete e o cartão não cumpre. `old` é o texto que já estava no arquivo. */
function judge({ saved, error, found, text, old, mustFit }) {
  const wrong = [];
  const isWhole = isSame(found, text);
  if (saved === true && !isWhole) wrong.push('DISSE QUE SALVOU, e o arquivo não está inteiro');
  if (saved !== true && !error) wrong.push(`respondeu ${saved}`);
  if (mustFit && saved !== true) wrong.push('cabia, e foi recusado');
  if (!error) return wrong;
  if (UNSURE.test(error)) wrong.push('não soube confirmar, num cartão');
  if (old === undefined) {
    if (found !== null && !LEFT_BEHIND.test(error)) wrong.push('ficou um pedaço, e a frase não diz');
    if (found === null && LEFT_BEHIND.test(error)) wrong.push('a frase fala de um pedaço que não há');
    return wrong;
  }
  if (!isSame(found, old)) wrong.push(`o arquivo que já existia ${found === null ? 'sumiu' : 'não está como era'}`);
  else if (DAMAGED.test(error)) wrong.push('a frase diz que o arquivo que já existia se estragou, e ele está inteiro');
  return wrong;
}

/** Um caso, repetido. `during` começa junto com a gravação. */
const repeated = ({ left, size, old, mustFit, during }) => async () => {
  const text = textOf(size);
  const [wrong, tally] = [[], {}];
  for (let time = 1; time <= TIMES; time += 1) {
    // Sem o aplicativo, para a página não segurar o cartão, e com nome novo a cada vez.
    root(`rm -f ${folder}/ensaio*`);
    const name = `ensaio-${Date.now() % 1_000_000}.${old ? 'txt' : 'csv'}`;
    await start();
    if (old) {
      root(`rm -f ${folder}/enchimento*`);
      const { saved, error } = await answer(await save(name, textOf(old), 'text/plain', CARD));
      if (saved !== true) throw new Unproven(`o arquivo de antes não foi gravado: ${error ?? saved}`);
    }
    const before = leave(left);
    const other = during?.(name, time);
    const { saved, error } = await answer(old ? await replace(name, text, CARD) : await save(name, text, 'text/csv', CARD));
    await other?.ended;
    const after = freeOnCard();
    if (old && root(`ls ${folder}`).includes(`${name.slice(0, -4)} (`)) throw new Unproven(`o seletor criou uma cópia em vez de trocar. No cartão: ${onCard()}`);
    await remount();
    const found = contents(name);
    const problems = judge({ saved, error, found, text, old: old && textOf(old), mustFit });
    const size0 = found === null ? 'nada' : `${found.length} bytes, ${isSame(found, text) ? 'inteiro' : old && isSame(found, textOf(old)) ? 'o de antes, inteiro' : 'DIFERENTE'}`;
    console.log(`  vez ${time}: ${before} kB livres antes e ${after} depois; a casca disse ${error ? `"${error}"` : saved}; no cartão: ${size0}${problems.length ? `. !!! ${problems.join('; ')}` : ''}`);
    const kind = saved === true ? 'salvou' : 'recusou';
    tally[kind] = (tally[kind] ?? 0) + 1;
    if (problems.length) wrong.push(`vez ${time}: ${problems.join('; ')} (${size0})`);
  }
  const told = Object.entries(tally).map(([kind, times]) => `${kind} ${times}`).join(', ');
  if (wrong.length) throw new Error(`${wrong.length} de ${TIMES} vezes. ${told}. ${wrong.join(' | ')}`);
  if (during && !tally.recusou) throw new Unproven(`o cartão não encheu a tempo em nenhuma vez: ${told}`);
  return `${TIMES} vezes: ${told}`;
};

/**
 * Outro programa enche o cartão. Nas vezes ímpares, assim que o arquivo cresce; nas pares, um pouco depois
 * de o seletor o criar, vazio, para chegar antes de a casca gravar.
 */
function fillMeanwhile(name, time) {
  const file = `${folder}/${name}`;
  const begun = time % 2 ? `[ "$(stat -c %s ${file} 2>/dev/null || echo 0)" -gt 0 ]` : `[ -e ${file} ]`;
  const watch = `until ${begun}; do :; done; sleep ${time % 2 ? 0 : (time - 2) / 20}; dd if=/dev/zero of=${folder}/enchimento-2 bs=65536 2>/dev/null`;
  const child = spawn(join(process.env.ANDROID_HOME, 'platform-tools/adb'), ['shell', `su 0 timeout 90 sh -c '${watch}'`], { stdio: 'ignore' });
  return { ended: new Promise((done) => { child.on('exit', done); }) };
}

const CASES = [[64, 280], [64, 100], [64, 66], [64, 65], [0, 280], [0, 100], [0, 10], [2_048, 5_000]];
await prove(out, apart({
  'instala, abre e põe o cartão': async () => {
    const said = device.install(apk);
    if (!/Success/.test(said)) throw new Error(said);
    await start();
    await insertCard();
    if (system === 'exfat') await formatExfat();
    same('o sistema de arquivos do cartão', systemOfCard(), system);
    // Pôr o cartão remonta o armazenamento, e o Android encerra quem o usava.
    await stop();
    await sleep(2_000);
  },
  'com 64 kB livres, 30 kB cabem': repeated({ left: 64, size: 30_720, mustFit: true }),
  // No limite, caber ou não depende de quanto o sistema de arquivos gasta com o nome.
  'com 64 kB livres, 63 kB: inteiro, ou recusado': repeated({ left: 64, size: 64_512 }),
  'com 64 kB livres, 64 kB: inteiro, ou recusado': repeated({ left: 64, size: 65_536 }),
  ...Object.fromEntries(CASES.map(([left, size]) => [`com ${left} kB livres, ${size} kB não cabem`, repeated({ left, size: size * 1_024 + 1 })])),
  'por cima de um arquivo de 10 kB, com 64 kB livres, 200 kB não cabem: o de antes fica inteiro': repeated({ left: 64, size: 204_800, old: 10_240 }),
  'por cima de um arquivo de 200 kB, com 64 kB livres, 5 MB não cabem: o de antes fica inteiro': repeated({ left: 64, size: 5_120_000, old: 204_800 }),
  'por cima de um arquivo de 200 kB, com o cartão cheio, 10 kB cabem no lugar dele': repeated({ left: 0, size: 10_240, old: 204_800, mustFit: true }),
  'o cartão enche no meio da gravação de 5 MB': repeated({ left: 8_192, size: 5_120_000, during: fillMeanwhile }),
  'tira o cartão': () => ejectCard(),
  'memória do aparelho quase cheia: 5 MB com uns 3 MB livres': async () => {
    const free = () => Number(root('stat -f -c "%a" /data')) * Number(root('stat -f -c "%S" /data')) / 1024;
    const [text, name] = [textOf(5_120_000), 'ensaio-aparelho.csv'];
    await start();
    try {
      const at = await request(name, text);
      await isOpen();
      // Com o seletor já aberto: ele não abre num aparelho cheio.
      root(`fallocate -l ${Math.floor(free() - 3_072) * 1_024} /data/local/tmp/enchimento`);
      const before = free();
      const said = await accept().then(() => answer(at)).catch((error) => {
        throw new Unproven(`o Android não chegou a gravar: ${error.message}`);
      });
      root('sync; echo 3 > /proc/sys/vm/drop_caches');
      const found = exists(name) ? read(name) : null;
      const note = `${Math.round(before)} kB livres antes e ${Math.round(free())} depois; a casca disse ${said.error ? `"${said.error}"` : said.saved}; ficou ${found === null ? 'nada' : `${found.length} bytes`}`;
      const wrong = judge({ ...said, found, text });
      if (wrong.length) throw new Error(`${wrong.join('; ')}. ${note}`);
      return note;
    } finally {
      root('rm -f /data/local/tmp/enchimento');
    }
  },
}));
