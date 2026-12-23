package com.neves.grimorio.dev

import android.app.Activity
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class ConnectArgs {
  lateinit var ending: Channel
}

/** O banco, que vive do lado do Rust. */
@TauriPlugin
class StorePlugin(activity: Activity) : Plugin(activity) {
  @Command
  fun connect(invoke: Invoke) {
    ending = invoke.parseArgs(ConnectArgs::class.java).ending
    invoke.resolve()
  }

  companion object {
    private var ending: Channel? = null

    /** Volta quando os pedidos já feitos foram gravados, ou quando o prazo acaba. */
    fun settle() {
      ending?.send(JSObject())
    }
  }
}
