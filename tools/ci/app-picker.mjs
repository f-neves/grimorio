// O seletor de arquivos do Android com a tela "Trazer meus dados": o que acontece entre tocar em
// "Escolher arquivo" e o banco ler o arquivo, quando a pessoa ou o Android atrapalham.
//
//   node tools/ci/app-picker.mjs <novo.apk> <pasta de saída>
//
// Nada é gravado aqui: o que entra no banco é com o app-backup.mjs.
import { execFileSync } from 'node:child_process';
import { sleep } from './chrome.mjs';
import * as device from './app-device.mjs';
import * as files from './app-files.mjs';
import { calibrate, outlasts, paused, watchPauses } from './app-owned.mjs';

const { PACKAGE, back, dialogs, path, pid, press, prove, root, run, shell, shot, start, stop, until } = device;
const { BIG, bar, bring, canPick, cancel, choose, giveUp, isChosen, isClean, isFront, isSame, left, local, make, openPicker, outcome, pick, push, reopen, scan, sending, shows, step } = files;
const [apk, out] = process.argv.slice(2);
if (!out) {
  console.log('::error::uso: app-picker.mjs <novo.apk> <pasta de saída>');
  process.exit(2);
}
const NAME = 'ensaio-grande.db';
const NOT_HERE = /^Este arquivo não está no aparelho\. Baixe-o antes e escolha de novo\.$/;
const NOT_OURS = /^O arquivo não é um backup do Grimório\.$/;

const rotate = (to) => shell(`settings put system accelerometer_rotation 0; settings put system user_rotation ${to}`);
async function restart() {
  await stop();
  await start();
  await bring();
}
async function isStill() {
  if (!(await isSame())) throw new Error('a página recarregou');
}
/** O arquivo não veio: a tela tem de continuar viva, deixar desistir e trazer outro arquivo. */
async function escape() {
  await isStill();
  if (!(await dialogs())) throw new Error('a janela fechou sozinha');
  // Com o envio parado, a janela não oferece escolher: a pessoa desiste primeiro.
  if (await run(`!document.querySelector('dialog[open] .backup-file')`)) {
    await cancel();
    await bring();
  }
  await choose(NAME);
  await shows(BIG);
  await cancel();
}
const percent = ({ value, max }) => `${Math.round((value * 100) / max)}%`;

await prove(out, {
  'instala, e põe um arquivo de 150 MB em Downloads': async () => {
    make(NAME);
    await push(NAME);
    scan();
    execFileSync('bash', ['tools/ci/nuvem/build.sh', local('nuvem.apk')], { stdio: 'inherit' });
    for (const file of [apk, local('nuvem.apk')]) {
      const answer = device.install(file);
      if (!/Success/.test(answer)) throw new Error(answer);
    }
    await start();
    await bring();
    await shot('trazer');
  },
  'o seletor abre com um toque, e a tela mostra o que há no .db de Downloads': async () => {
    await openPicker();
    await sleep(2_000);
    await shot('seletor');
    await pick(NAME);
    const found = await isChosen(NAME);
    await shows(BIG);
    await isStill();
    await cancel();
    return JSON.stringify(found);
  },
  'girar durante a escolha': async () => {
    await bring();
    await openPicker();
    rotate(1);
    await sleep(3_000);
    try {
      await pick(NAME);
      await isChosen(NAME);
      await isStill();
      await sending(0);
      await cancel();
    } finally {
      rotate(0);
      await sleep(2_000);
    }
  },
  'encerrado pelo Android durante a escolha: reabre sem o arquivo, e a escolha seguinte funciona': async () => {
    await bring();
    await openPicker();
    // O Android só guarda o estado da tela depois de o seletor a cobrir.
    await sleep(3_000);
    const before = pid();
    root(`kill -9 ${before}`);
    await sleep(1_500);
    await pick(NAME);
    await until('o aplicativo não voltou', () => isFront() && pid() && pid() !== before, 30_000);
    // Só religa a depuração ao processo novo.
    await device.launch();
    await until('a tela não apareceu', device.isReady);
    await sleep(1_000);
    await shot('depois-de-encerrado');
    const where = `${await path()}, com ${await dialogs()} janelas`;
    if ((await dialogs()) || left()) throw new Error(`reabriu em ${where}, e no aparelho há "${left()}"`);
    await bring();
    await choose(NAME);
    await shows(BIG);
    await cancel();
    return `reabre em ${where}`;
  },
  'girar e ir para outro aplicativo no meio do envio': async () => {
    await restart();
    await choose(NAME);
    await sending();
    rotate(1);
    await sleep(1_500);
    rotate(0);
    shell('input keyevent HOME');
    await sleep(500);
    const gone = await bar();
    await sleep(3_000);
    const later = await bar();
    reopen();
    await isStill();
    await shows(BIG);
    await cancel();
    const say = (now) => (now.max ? percent(now) : 'o fim');
    return `fora da tela, foi de ${say(gone)} a ${say(later)}; de volta, terminou, e o banco leu`;
  },
  'o Voltar no meio do envio pergunta: continuar termina, e largar apaga': async () => {
    const goBack = async () => {
      await sending();
      back();
      await until('o Voltar não abriu a pergunta', () => run(`!!button('Largar') && !!button('Continuar')`), 10_000);
      if (!isFront()) throw new Error('o Voltar saiu do aplicativo');
    };
    await restart();
    await choose(NAME);
    await goBack();
    await shot('largar');
    await press('Continuar');
    await shows(BIG);
    await cancel();
    await bring();
    await choose(NAME);
    await goBack();
    await press('Largar');
    await until('as janelas não fecharam', async () => !(await dialogs()), 10_000);
    await isClean();
    if ((await path()) !== '/configuracoes') throw new Error(`foi parar em ${await path()}`);
  },
  'o Android destrói a atividade no meio do envio': async () => {
    await restart();
    await choose(NAME);
    await sending();
    const before = pid();
    // O mesmo que tirar o aplicativo da lista de recentes. O comando às vezes não volta, ou não tira.
    const task = files.taskOf();
    if (!task) throw new Error('não achei a tarefa do aplicativo');
    const hasTask = () => shell('dumpsys activity activities').includes(`${PACKAGE}/.MainActivity t${task}`);
    await until('o Android não encerrou o aplicativo tirado dos recentes (não é defeito dele)', async () => {
      if (hasTask()) shell(`timeout 8 am stack remove ${task} || true`);
      await sleep(1_000);
      return pid() !== before;
    }, 40_000);
    await device.settle();
    const kept = left();
    await start();
    if (left()) throw new Error(`reaberto, ficou no aparelho: ${left()}`);
    return kept ? 'o pedaço que chegou ficou no aparelho, e sumiu ao abrir' : 'nada ficou no aparelho';
  },
  'arquivo que muda ou some no meio do envio': async () => {
    for (const change of [`echo x >> /sdcard/Download/${NAME}`, `rm /sdcard/Download/${NAME}`]) {
      await restart();
      await choose(NAME);
      await sending(1e6);
      shell(change);
      const { why, text } = await outcome();
      if (!NOT_HERE.test(why)) throw new Error(`depois de "${change}", a tela diz: ${why ?? text}`);
      await isClean();
      await canPick();
      await push(NAME);
    }
    await shot('sumiu');
  },
  'provedor que não tem o arquivo no aparelho: a tela diz o que houve, ou deixa desistir e escolher outro': async () => {
    const said = [];
    for (const name of ['guardado.db', 'baixado.db', 'cano.db', 'cano-sem-tamanho.db']) {
      await restart();
      await openPicker();
      await watchPauses();
      await pick(name, /^Nuvem de ensaio$/);
      const begin = Date.now();
      const isHere = await until('a página não recebeu o arquivo', () => run('!!window.file'), 60_000).catch((error) => {
        if (name === 'guardado.db') throw error;
      });
      const wait = ((Date.now() - begin) / 1000).toFixed(1);
      const { why, text } = !isHere ? {} : await outcome(60_000).catch((error) => {
        if (name === 'guardado.db') throw error;
        return {};
      });
      if (!why && !text) {
        const where = isHere ? `com a tela em "${(await step()).split('\n')[0]}"` : 'sem chegar à página';
        await shot(`sem-resposta-${name}`);
        await escape();
        said.push(`${name}: não respondeu, ${where}; deu para desistir, e outro arquivo foi lido até o fim`);
        continue;
      }
      const pause = await paused();
      // O conteúdo não é de um backup. O que baixa uma vez e guarda é o único que tem de chegar.
      const isTold = name === 'guardado.db' ? NOT_OURS.test(why) : NOT_OURS.test(why) || NOT_HERE.test(why);
      if (!isTold) throw new Error(`com ${name}, a tela diz: ${why ?? text}`);
      await isClean();
      // Confere cada byte com a conta do provedor.
      const read = await run(`await (async () => {
        const { file } = window;
        let right = 0;
        try {
          for (let at = 0; at < file.size; at += 1048576) {
            const part = new Uint8Array(await file.slice(at, at + 1048576).arrayBuffer());
            for (let i = 0; i < part.length; i += 1) if (part[i] !== (((at + i) * 31 + ((at + i) >> 12)) & 255)) return 'byte trocado em ' + (at + i);
            right += part.length;
          }
          return right + ' bytes certos';
        } catch (error) { return right + ' bytes certos, e depois ' + error; }
      })()`).catch((error) => error.message);
      said.push(`${name}: chegou em ${wait} s; "${why}"; a página parou no máximo ${pause} ms; ${read}`);
      if (/byte trocado/.test(read) || (name === 'guardado.db' && read !== '20971520 bytes certos')) throw new Error(said.at(-1));
    }
    return said.join('\n  ');
  },
  'a nuvem que não responde: a janela continua viva, e dá para cancelar': async () => {
    await restart();
    await calibrate();
    // Onde o "Cancelar" fica antes do envio e durante ele, com o arquivo grande.
    const where = () => run(`(({ left, top, width, height }) => [left + width / 2, top + height / 2].map((one) => one * devicePixelRatio))(button('Cancelar').getBoundingClientRect())`);
    const spots = [await where()];
    await choose(NAME);
    await sending(0);
    spots.push(await where());
    await cancel();
    // De pé, a barra de cima do Android tem 66 px.
    const cancels = spots.map(([x, y]) => [Math.round(x), Math.round(y) + 66]);
    return outlasts('nuvem-travada', {
      async begin() {
        await restart();
        await calibrate();
        await openPicker();
        await pick('travado.db', /^Nuvem de ensaio$/);
      },
      async after() {
        await bring();
        await choose(NAME);
        await shows(BIG);
        await cancel();
      },
      cancels,
    });
  },
  'ir para a tela inicial durante a escolha, e voltar pelo ícone': async () => {
    await restart();
    await openPicker();
    shell('input keyevent HOME');
    await sleep(2_000);
    reopen();
    await sleep(2_000);
    const isPickerOpen = !isFront();
    await isStill();
    if (isPickerOpen) {
      await pick(NAME);
      await isChosen(NAME);
    } else {
      await choose(NAME);
    }
    await sending(0);
    await cancel();
    return isPickerOpen ? 'o seletor continuava aberto' : 'o seletor fechou, e a janela continuava lá';
  },
  'desistir no seletor volta à mesma janela, e dá para escolher de novo': async () => {
    await restart();
    await openPicker();
    const taps = await giveUp();
    await isStill();
    await canPick();
    if ((await run('!!window.file')) || (await files.problem())) throw new Error(`veio arquivo, ou a tela diz: ${await step()}`);
    await choose(NAME);
    await sending(0);
    await cancel();
    return `${taps} toques`;
  },
});
