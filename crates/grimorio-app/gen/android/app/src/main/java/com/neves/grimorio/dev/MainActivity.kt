package com.neves.grimorio.dev

import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.os.Process
import android.view.View
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import org.json.JSONArray

class MainActivity : TauriActivity() {
  // O Voltar é tratado aqui: o do Tauri só anda no histórico.
  override val handleBackNavigation = false

  private var webView: WebView? = null

  /** Registrado aqui, e não no plugin: a volta do seletor chega mesmo se o processo é outro. */
  val fileChooser = registerForActivityResult(StartActivityForResult()) { SavePlugin.chosen(applicationContext, it) }

  /** As rotas de quando o Android encerrou o aplicativo, da mais antiga à que estava aberta. */
  private var routes: ArrayList<String>? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    // Ícones claros: os temas prontos são todos escuros.
    val bars = SystemBarStyle.dark(Color.TRANSPARENT)
    enableEdgeToEdge(bars, bars)
    // Antes do `super`, que cria a página.
    routes = savedInstanceState?.getStringArrayList(ROUTES)
    super.onCreate(savedInstanceState)
    keepClearOfSystemBars(findViewById(android.R.id.content))
  }

  /** O Android só devolve isto quando foi ele que encerrou. Quem fecha e abre começa em Decks. */
  override fun onSaveInstanceState(outState: Bundle) {
    super.onSaveInstanceState(outState)
    val history = webView?.copyBackForwardList() ?: return
    val visited = (0..history.currentIndex).map { address(history.getItemAtIndex(it).url) }
    // Janela aberta é uma entrada com a rota da tela, e não volta.
    val routes = visited.filterIndexed { at, route -> at == 0 || route != visited[at - 1] }
    outState.putStringArrayList(ROUTES, ArrayList(routes.takeLast(MAX_ROUTES)))
  }

  /**
   * Sem atividade, o Tauri encerra o processo com `exit`, que pode levar segundos e cair no
   * caminho. Quem reabrisse nesse meio-tempo abriria a tela no processo que está acabando: o
   * aplicativo fecharia, e o Android jogaria fora a rota guardada. Por isso o fim é aqui, antes
   * do `super`, que avisa o Tauri. A rota já foi guardada no `onSaveInstanceState`.
   */
  override fun onDestroy() {
    if (!isChangingConfigurations) {
      StorePlugin.settle()
      SavePlugin.settle()
      Process.killProcess(Process.myPid())
    }
    super.onDestroy()
  }

  /** O endereço dentro do site, como veio: codificado, com a consulta e a âncora. */
  private fun address(url: String): String {
    val uri = Uri.parse(url)
    val query = uri.encodedQuery?.let { "?$it" }.orEmpty()
    val anchor = uri.encodedFragment?.let { "#$it" }.orEmpty()
    return uri.encodedPath + query + anchor
  }

  override fun onWebViewCreate(webView: WebView) {
    this.webView = webView
    hideDevice(webView)
    reopen(webView)
    openMeasure(webView)
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() = goBack(webView)
    })
  }

  /** O atalho do ícone, com o aplicativo já aberto. */
  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    webView?.let { measure(it, intent) }
  }

  /**
   * O atalho do ícone, com o aplicativo fechado. O Tauri ainda vai abrir a página inicial, por cima
   * de qualquer endereço que se peça agora: é ela que troca, antes de começar.
   */
  private fun openMeasure(webView: WebView) {
    if (intent?.action != MEASURE) return
    if (!WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) return measure(webView, intent)
    WebViewCompat.addDocumentStartJavaScript(webView, TO_MEASURE, setOf(ORIGIN))
  }

  /** A tela de medida da câmera, que só este pacote de teste tem. */
  private fun measure(webView: WebView, intent: Intent?) {
    if (intent?.action == MEASURE) webView.post { webView.loadUrl("$ORIGIN/medida.html") }
  }

  /**
   * O `User-Agent` vai em todo pedido de imagem e de busca. Sai dele o modelo do aparelho e a
   * montagem do Android. Ficam as versões do Android e do WebView, que o `requirements.js` lê.
   */
  private fun hideDevice(webView: WebView) {
    val settings = webView.settings
    settings.userAgentString = settings.userAgentString.replace(DEVICE, "$1; wv)")
  }

  /** Refaz o histórico antes de a página começar: ela já abre na rota, e o Voltar funciona. */
  private fun reopen(webView: WebView) {
    val routes = routes ?: return
    if (!WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) return
    WebViewCompat.addDocumentStartJavaScript(webView, "($REOPEN)(${JSONArray(routes)})", setOf(ORIGIN))
  }

  /**
   * As telas ficam entre as barras e acima do teclado. A margem é daqui, e não do CSS,
   * porque o `safe-area-inset` depende da versão do WebView e nunca conta o teclado.
   */
  private fun keepClearOfSystemBars(content: View) {
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val taken = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or
          WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime(),
      )
      view.setPadding(taken.left, taken.top, taken.right, taken.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }

  /**
   * Janela aberta e rota funda são entradas do histórico da página. As abas não são: das
   * outras duas, o Voltar passa por Decks, e em Decks sai do aplicativo.
   *
   * Quem volta é a página: o `goBack` do WebView pula entrada criada sem toque na tela,
   * como a de uma janela que abre depois de uma espera.
   */
  private fun goBack(webView: WebView) {
    val hasPrevious = webView.copyBackForwardList().currentIndex > 0
    webView.evaluateJavascript("($STEP_BACK)($hasPrevious)") { left ->
      if (left == "true") moveTaskToBack(true)
    }
  }

  private companion object {
    /** De onde o Tauri serve a página. */
    const val ORIGIN = "http://tauri.localhost"
    const val MEASURE = "com.neves.grimorio.dev.MEASURE"
    const val ROUTES = "routes"
    const val MAX_ROUTES = 20

    /** `(Linux; Android 14; <modelo> Build/<montagem>; wv)`: o sistema fica no grupo. */
    val DEVICE = Regex("(\\(Linux; (?:U; )?Android [^;)]+);.*?; wv\\)")

    /** Só na primeira página: recarregar mantém o histórico que já existe. */
    const val REOPEN = """([first, ...others]) => {
      if (!first || history.length > 1) return;
      history.replaceState(null, '', first);
      for (const route of others) history.pushState(null, '', route);
    }"""

    /** Uma vez só: dali em diante a pessoa vai aonde quiser. */
    const val TO_MEASURE = """(() => {
      if (sessionStorage.getItem('medida')) return;
      sessionStorage.setItem('medida', 'sim');
      location.replace('/medida.html');
    })()"""

    /** Volta um passo, ou responde `true` se não há para onde voltar. */
    const val STEP_BACK = """(hasPrevious) => {
      if (!document.querySelector('dialog[open]')) {
        if (location.pathname === '/') return true;
        const decks = document.querySelector('.tabs [data-home-tab]');
        if (decks) return void decks.click();
      }
      if (!hasPrevious) return true;
      history.back();
    }"""
  }
}
