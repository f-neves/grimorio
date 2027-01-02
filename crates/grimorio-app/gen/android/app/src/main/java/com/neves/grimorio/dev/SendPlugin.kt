package com.neves.grimorio.dev

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import android.view.WindowManager
import androidx.appcompat.app.AppCompatActivity
import androidx.lifecycle.Lifecycle
import app.tauri.PermissionState
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import app.tauri.plugin.PluginManager
import java.io.File
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import kotlin.concurrent.thread

/** O que o QR disse e o que se manda. O endereço já se conferiu no Rust (`invite.rs`). */
@InvokeArg
class SendArgs {
  /** O número deste envio, que só cresce. */
  var number = 0
  lateinit var address: String
  var port = 0
  lateinit var seal: String
  lateinit var code: String
  lateinit var folder: String
  lateinit var ids: List<String>
  lateinit var progressed: Channel
}

@InvokeArg
class StopArgs {
  var number = 0
}

/**
 * Manda as imagens guardadas ao computador do QR, pelo Wi-Fi de casa e só por ele: a conexão nasce presa
 * a essa rede, e os dados móveis não servem de saída. Os nomes que vão ao Rust são os de `SendGate` e
 * `SendFault`.
 */
@SuppressLint("InlinedApi") // No Android mais velho a permissão não existe, e não se pergunta por ela.
@TauriPlugin(permissions = [Permission(strings = [Manifest.permission.ACCESS_LOCAL_NETWORK], alias = SendPlugin.NETWORK)])
class SendPlugin(activity: Activity) : Plugin(activity) {
  private val screen get() = PluginManager.activity as AppCompatActivity
  private val networks get() = screen.getSystemService(ConnectivityManager::class.java)

  /** O envio em curso, e até que número já se mandou parar: o aviso pode chegar antes do envio. */
  private var sending: Sender? = null
  private var stopped = 0
  private val lock = Any()

  @Command
  fun gate(invoke: Invoke) = invoke.resolveObject(gate())

  private fun gate() = when {
    Build.VERSION.SDK_INT < 29 -> "TooOld"
    Build.VERSION.SDK_INT >= 37 && getPermissionState(NETWORK) == PermissionState.DENIED -> "Denied"
    Build.VERSION.SDK_INT >= 37 && getPermissionState(NETWORK) != PermissionState.GRANTED -> "Ask"
    all().any { it.second.hasTransport(NetworkCapabilities.TRANSPORT_VPN) } -> "Vpn"
    wifi() == null -> "NoWifi"
    else -> READY
  }

  @Command
  fun ask(invoke: Invoke) {
    val gate = gate()
    if (gate != "Ask") return invoke.resolveObject(gate)
    requestPermissionForAlias(NETWORK, invoke, "asked")
  }

  @PermissionCallback
  fun asked(invoke: Invoke) = invoke.resolveObject(gate())

  @Suppress("DEPRECATION") // A lista de agora é o que se quer, e não avisos de mudança.
  private fun all() = networks.allNetworks.mapNotNull { one -> networks.getNetworkCapabilities(one)?.let { one to it } }

  private fun wifi(): Network? = all().firstOrNull { (_, can) ->
    can.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) && can.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
  }?.first

  /** Responde um `Sent`, sempre, e só quando o envio acabou. */
  @Command
  fun send(invoke: Invoke) {
    val args = invoke.parseArgs(SendArgs::class.java)
    try {
      thread(name = "grimorio-envio") { invoke.resolve(answer(args)) }
    } catch (error: Throwable) {
      invoke.resolve(JSObject().put("Failed", "Dropped"))
    }
  }

  private fun answer(args: SendArgs) = try {
    JSObject().put("Done", send(args))
  } catch (blocked: Blocked) {
    JSObject().put("Blocked", blocked.name)
  } catch (fault: SendFault) {
    JSObject().put("Failed", fault.name)
  } catch (error: Throwable) {
    // Fora do `Sender`, que trata os dele: nada tinha saído.
    JSObject().put("Failed", "Dropped")
  }

  /** A rede ou a permissão não deixam. O nome é o de um `SendGate`. */
  private class Blocked(gate: String) : SendFault(gate)

  private fun send(args: SendArgs): Int {
    // Dos quatro números, e não de um nome: não há o que perguntar à internet.
    val address = InetAddress.getByAddress(ByteArray(4) { args.address.split('.')[it].toInt().toByte() })
    val sender = Sender(InetSocketAddress(address, args.port), args.address, args.port, args.seal, args.code)
    synchronized(lock) {
      if (args.number <= stopped) throw SendFault("Stopped")
      sending = sender
    }
    try {
      // Registrado antes de olhar: quem sai da tela daqui em diante para este envio.
      if (!screen.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) throw SendFault("Dropped")
      light(true)
      var shown = -1L
      return sender.send(File(args.folder), args.ids, { open(address) }) { sent, total ->
        val percent = sent * 100 / total
        if (percent != shown) args.progressed.send(JSObject().put("sent", sent).put("total", total))
        shown = percent
      }
    } finally {
      synchronized(lock) {
        // Se já há outro envio, a tela acesa é dele.
        if (sending === sender) {
          sending = null
          light(false)
        }
      }
    }
  }

  /** Uma conexão por ligar, presa ao Wi-Fi, se o endereço está nesta mesma rede, sem roteador no meio. */
  private fun open(address: InetAddress): Socket {
    // Na hora de ligar: a rede pode ter mudado desde o código, e enquanto as imagens se conferiam.
    gate().let { if (it != READY) throw Blocked(it) }
    val network = wifi() ?: throw Blocked("NoWifi")
    val routes = networks.getLinkProperties(network)?.routes.orEmpty()
    // A rota mais estreita é a que o Android usa.
    val route = routes.filter { it.matches(address) }.maxByOrNull { it.destination.prefixLength }
    val isNear = route != null && !route.isDefaultRoute && route.gateway.let { it == null || it.isAnyLocalAddress }
    if (!isNear) throw SendFault("NotFound")
    return network.socketFactory.createSocket()
  }

  /** A tela que apaga para o envio: ela fica acesa até ele acabar. */
  private fun light(isOn: Boolean) = screen.runOnUiThread {
    val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
    if (isOn) screen.window.addFlags(flag) else screen.window.clearFlags(flag)
  }

  @Command
  fun stop(invoke: Invoke) {
    val number = invoke.parseArgs(StopArgs::class.java).number
    synchronized(lock) {
      stopped = maxOf(stopped, number)
      sending
    }?.stop("Stopped")
    invoke.resolve()
  }

  override fun onStop(activity: AppCompatActivity) {
    synchronized(lock) { sending }?.stop("Dropped")
  }

  companion object {
    const val NETWORK = "network"
    private const val READY = "Ready"
  }
}
