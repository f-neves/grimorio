package com.neves.grimorio.dev

import android.graphics.Color
import android.os.Bundle
import android.view.View
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  // O Voltar é tratado aqui: o do Tauri só anda no histórico.
  override val handleBackNavigation = false

  override fun onCreate(savedInstanceState: Bundle?) {
    // Ícones claros: os temas prontos são todos escuros.
    val bars = SystemBarStyle.dark(Color.TRANSPARENT)
    enableEdgeToEdge(bars, bars)
    super.onCreate(savedInstanceState)
    keepClearOfSystemBars(findViewById(android.R.id.content))
  }

  override fun onWebViewCreate(webView: WebView) {
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() = goBack(webView)
    })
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
    /** Volta um passo, ou responde `true` se não há para onde voltar. */
    const val STEP_BACK = """(hasPrevious) => {
      if (!document.querySelector('dialog[open]')) {
        if (location.pathname === '/') return true;
        const decks = document.querySelector('.tabs a[href="/"]');
        if (decks) return void decks.click();
      }
      if (!hasPrevious) return true;
      history.back();
    }"""
  }
}
