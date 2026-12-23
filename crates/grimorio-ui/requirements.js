// Confere se o navegador, ou o WebView do aplicativo, abre o Grimório. Se não abre, avisa no lugar da tela vazia.
// Tem de rodar num WebView de 2018 (Chrome 69): nada de `let`, seta, `?.`, `await` nem módulo.
(function () {
  // A política de segurança do aplicativo usa 'wasm-unsafe-eval', que os motores entendem a partir desta versão.
  var MINIMUM = 97;
  // Um módulo com uma função que recebe `externref`: exige reference types, do Chrome 96.
  // Com a política, compilar também exige que o motor a entenda.
  var PROBE = [0, 97, 115, 109, 1, 0, 0, 0, 1, 5, 1, 96, 1, 111, 0];

  // Carga que não termina nem dá erro também deixaria a página vazia.
  var LIMIT = 30000;

  var isApp = location.hostname === 'tauri.localhost';
  var isDone = false;
  var hasStarted = false;
  var box = null;

  function compiles() {
    try {
      new WebAssembly.Module(new Uint8Array(PROBE));
      return true;
    } catch (error) {
      return false;
    }
  }

  function unsupported() {
    var found = /Chrom(?:e|ium)\/(\d+)/.exec(navigator.userAgent);
    var version = found ? Number(found[1]) : 0;
    if (version >= MINIMUM) {
      return [
        'O Grimório não abriu',
        'O WebAssembly está desligado neste navegador, e o Grimório precisa dele.',
        'Ligue-o nas configurações de segurança ' + (isApp ? 'do aparelho' : 'do navegador') + ' e abra de novo.'
      ];
    }
    if (isApp) {
      return [
        'Atualize o WebView',
        'O Grimório precisa do Android System WebView ' + MINIMUM + ' ou mais novo.' +
          (version ? ' Este aparelho tem a versão ' + version + '.' : ''),
        'Na Play Store, procure por Android System WebView e toque em Atualizar. Depois, abra o Grimório de novo.',
        // No Android 7 a 9, quem mostra as páginas pode ser o Chrome.
        'Se ele já estiver atualizado, atualize também o Google Chrome.'
      ];
    }
    return [
      'Atualize o navegador',
      'O Grimório precisa de um navegador mais novo. No Chrome, da versão ' + MINIMUM + ' em diante.' +
        (version ? ' Este é da versão ' + version + '.' : ''),
      'Atualize e abra esta página de novo.'
    ];
  }

  function failed() {
    return isApp
      ? ['O Grimório não abriu', 'Feche o aplicativo e abra de novo.']
      : ['O Grimório não abriu', 'Confira a conexão e recarregue a página.'];
  }

  function slow() {
    return ['Está demorando', 'O Grimório ainda está carregando. Com a conexão lenta, leva mais tempo: ele abre sozinho quando terminar.'];
  }

  function clear() {
    if (box) box.parentNode.removeChild(box);
    box = null;
  }

  function show(lines) {
    clear();
    box = document.createElement('main');
    box.setAttribute('role', 'alert');
    box.style.cssText = 'max-width:480px;margin:0 auto;padding:48px 24px;color:#ece4d0;font:16px/1.5 Jost,sans-serif';
    for (var i = 0; i < lines.length; i += 1) {
      var line = document.createElement(i === 0 ? 'h1' : 'p');
      line.style.cssText = i === 0 ? 'margin:0 0 16px;font-size:24px;line-height:1.3' : 'margin:0 0 12px';
      line.textContent = lines[i];
      box.appendChild(line);
    }
    document.body.style.background = '#0b0b0d';
    document.body.appendChild(box);
  }

  function stop(lines) {
    if (isDone) return;
    isDone = true;
    function draw() {
      if (!hasStarted) show(lines);
    }
    if (document.body) draw();
    else document.addEventListener('DOMContentLoaded', draw);
  }

  if (!compiles()) {
    stop(unsupported());
    return;
  }

  // Daqui até a página começar, qualquer erro a deixaria vazia.
  function onError(event) {
    var target = event.target;
    // Fonte ou ícone que não veio não impede de abrir.
    if (target && target !== window && target.tagName !== 'SCRIPT') return;
    stop(failed());
  }
  window.addEventListener('error', onError, true);
  window.addEventListener('unhandledrejection', onError);
  // No site, a carga pode só estar lenta, e recarregar a faria começar de novo.
  var timer = setTimeout(function () {
    if (isApp) stop(failed());
    else if (!isDone) show(slow());
  }, LIMIT);
  window.addEventListener('TrunkApplicationStarted', function () {
    clearTimeout(timer);
    isDone = true;
    hasStarted = true;
    // O erro era de fora, de uma extensão do navegador por exemplo, e a página abriu.
    clear();
    window.removeEventListener('error', onError, true);
    window.removeEventListener('unhandledrejection', onError);
  });
})();
