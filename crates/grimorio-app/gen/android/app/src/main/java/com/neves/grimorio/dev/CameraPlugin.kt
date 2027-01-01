package com.neves.grimorio.dev

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Color
import android.graphics.Rect
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraMetadata
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.CaptureResult
import android.hardware.camera2.TotalCaptureResult
import android.hardware.display.DisplayManager
import android.media.AudioManager
import android.media.ToneGenerator
import android.net.Uri
import android.os.BatteryManager
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.util.Size
import android.view.HapticFeedbackConstants
import android.view.ViewGroup
import android.webkit.WebView
import android.widget.FrameLayout
import androidx.annotation.OptIn
import androidx.appcompat.app.AppCompatActivity
import androidx.camera.camera2.interop.Camera2CameraControl
import androidx.camera.camera2.interop.Camera2CameraInfo
import androidx.camera.camera2.interop.Camera2Interop
import androidx.camera.camera2.interop.CaptureRequestOptions
import androidx.camera.camera2.interop.ExperimentalCamera2Interop
import androidx.camera.core.AspectRatio
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.CameraState
import androidx.camera.core.FocusMeteringAction
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceOrientedMeteringPointFactory
import androidx.camera.core.TorchState
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LiveData
import androidx.lifecycle.Observer
import app.tauri.PermissionState
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import app.tauri.plugin.PluginManager
import java.io.File
import java.util.concurrent.Executors
import kotlin.math.abs
import kotlin.math.roundToInt

private const val PHOTO = "photo"
private const val VIDEO = "video"

/** O lugar da câmera na página, em px dela, contado do canto do WebView. */
@InvokeArg
class AreaArgs {
  var left = 0.0
  var top = 0.0
  var width = 0.0
  var height = 0.0
}

@InvokeArg
class CameraArgs {
  lateinit var area: AreaArgs

  /** Avisa que a câmera parou sozinha. */
  lateinit var stopped: Channel

  /** Como a câmera procura o foco sozinha: `photo` ou `video`. A tela de medida compara os dois. */
  var follow = PHOTO

  /** Conta o zoom em uso e os que se oferecem, a cada vez que a câmera liga e a cada mudança. */
  lateinit var zoomed: Channel

  /** Conta se a lanterna está acesa, a cada vez que a câmera liga e a cada mudança. */
  lateinit var torched: Channel
}

@InvokeArg
class ZoomArgs {
  var zoom = 1.0
}

@InvokeArg
class TorchArgs {
  var on = false
}

/** O aviso de uma carta: se entrou, ou se ficou para conferir, e o que a pessoa ligou. */
@InvokeArg
class SignalArgs {
  var entered = false
  var sound = false
  var vibration = false
}

/** Onde a pessoa tocou, em px da página, contado do canto do WebView. */
@InvokeArg
class TouchArgs {
  var left = 0.0
  var top = 0.0
}

/**
 * A câmera, atrás da página, e os quadros para o leitor. Daqui nenhuma imagem sai do processo: o quadro
 * vai ao Rust pela memória e é largado em seguida. O que se guarda no aparelho é do `album.rs`.
 */
@TauriPlugin(permissions = [Permission(strings = [Manifest.permission.CAMERA], alias = CameraPlugin.CAMERA)])
class CameraPlugin(activity: Activity) : Plugin(activity) {
  private var webView: WebView? = null
  private var preview: PreviewView? = null
  private var provider: ProcessCameraProvider? = null

  /** A imagem da tela e os quadros. Os dois precisam saber para que lado o aparelho está. */
  private var uses: Pair<Preview, ImageAnalysis>? = null
  private var stopped: Channel? = null
  private var zoomed: Channel? = null
  private var torched: Channel? = null

  /** O estado da câmera aberta, e quem o ouve. */
  private var watched: Pair<LiveData<CameraState>, Observer<CameraState>>? = null
  private var lit: Pair<LiveData<Int>, Observer<Int>>? = null

  /** Quem toca os avisos. Só existe depois do primeiro, e até a câmera fechar. */
  private var tones: ToneGenerator? = null

  private var camera: Camera? = null
  private var follow = PHOTO

  /** O zoom em que esta lente começa, se a pessoa não escolheu outro. */
  private var start = 1.0

  /** O que a lente disse desde que a câmera abriu, para a tela de medida. */
  @Volatile private var focus = Focus()
  @Volatile private var lens = Seen(null, null, null, null)

  /** A largura do sensor inteiro, em pontos dele. */
  @Volatile private var sensorWidth = 0

  /** Cresce a cada toque: o fim de um não desfaz o seguinte. */
  private var touches = 0

  /** Cresce a cada abertura e a cada fechamento: a resposta atrasada de uma não mexe na seguinte. */
  private var turn = 0
  private val frames = Executors.newSingleThreadExecutor()

  /** A atividade de agora: a que criou o plugin pode ter sido refeita. */
  private val screen get() = PluginManager.activity as AppCompatActivity

  /** De um lado deitado para o outro, a página não muda de tamanho e não diz nada. */
  private val turns = object : DisplayManager.DisplayListener {
    override fun onDisplayChanged(display: Int) = aim()
    override fun onDisplayAdded(display: Int) = Unit
    override fun onDisplayRemoved(display: Int) = Unit
  }
  private val displays get() = screen.getSystemService(DisplayManager::class.java)

  override fun load(webView: WebView) {
    this.webView = webView
  }

  /** Fora da frente nada se lê, nem na volta: a pessoa começa de novo. Vale também enquanto a câmera abre. */
  override fun onStop(activity: AppCompatActivity) {
    if (preview != null) stop("Parei porque você saiu desta tela.")
  }

  @Command
  fun status(invoke: Invoke) = invoke.resolveObject(status())

  private fun status(): String {
    if (!screen.packageManager.hasSystemFeature("android.hardware.camera")) return NO_CAMERA
    return when (getPermissionState(CAMERA)) {
      PermissionState.GRANTED -> READY
      PermissionState.DENIED -> DENIED
      else -> NEEDS_PERMISSION
    }
  }

  @Command
  fun ask(invoke: Invoke) {
    val status = status()
    if (status != NEEDS_PERMISSION) return invoke.resolveObject(status)
    requestPermissionForAlias(CAMERA, invoke, "asked")
  }

  @PermissionCallback
  fun asked(invoke: Invoke) = invoke.resolveObject(status())

  @Command
  fun settings(invoke: Invoke) {
    val page = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", screen.packageName, null))
    screen.startActivity(page)
    invoke.resolve()
  }

  /** Onde estão os modelos dentro do APK. O Rust os lê de lá, sem outra cópia no aparelho. */
  @Command
  fun models(invoke: Invoke) {
    val found = JSObject().put("apk", screen.applicationInfo.sourceDir)
    try {
      for (name in listOf("achar", "ler")) {
        screen.assets.openFd("leitor/$name.onnx").use {
          found.put(name, JSObject().put("start", it.startOffset).put("length", it.length))
        }
      }
      invoke.resolve(found)
    } catch (error: Exception) {
      invoke.reject("Esta versão do aplicativo veio sem o leitor de cartas.")
    }
  }

  @Command
  fun open(invoke: Invoke) {
    val args = invoke.parseArgs(CameraArgs::class.java)
    screen.runOnUiThread {
      close()
      val status = status()
      if (status != READY) return@runOnUiThread invoke.resolveObject(status)
      // O pedido chegou depois de a pessoa sair.
      if (!screen.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) return@runOnUiThread invoke.resolveObject(BUSY)
      stopped = args.stopped
      follow = args.follow
      zoomed = args.zoomed
      torched = args.torched
      show(args.area)
      connect(invoke)
    }
  }

  /** Liga a câmera que a pausa soltou. Se ela não soltou, não faz nada. */
  @Command
  fun resume(invoke: Invoke) {
    screen.runOnUiThread {
      when {
        provider != null -> invoke.resolveObject(READY)
        preview == null -> invoke.resolveObject(BUSY)
        status() != READY -> invoke.resolveObject(status())
        else -> connect(invoke)
      }
    }
  }

  @Command
  fun pause(invoke: Invoke) {
    screen.runOnUiThread {
      val wasLit = lit != null
      release()
      // Sem a câmera não há lanterna acesa, e ela não volta a acender sozinha.
      if (wasLit) tellTorch(false)
      invoke.resolve()
    }
  }

  private fun connect(invoke: Invoke) {
    val own = turn
    val waiting = ProcessCameraProvider.getInstance(screen)
    waiting.addListener({
      if (own != turn) return@addListener invoke.resolveObject(BUSY)
      val answer = try {
        val provider = waiting.get()
        this.provider = provider
        if (provider.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)) bind(provider, own) else NO_CAMERA
      } catch (error: Exception) {
        BUSY
      }
      if (answer != READY) close()
      invoke.resolveObject(answer)
    }, ContextCompat.getMainExecutor(screen))
  }

  @Command
  fun area(invoke: Invoke) {
    val area = invoke.parseArgs(AreaArgs::class.java)
    screen.runOnUiThread {
      preview?.layoutParams = place(area)
      aim()
      invoke.resolve()
    }
  }

  /** A atividade não se refaz ao girar: sem isto, o leitor receberia a carta deitada. */
  private fun aim() {
    val side = preview?.display?.rotation ?: return
    uses?.run {
      first.targetRotation = side
      second.targetRotation = side
    }
  }

  /** Foca onde a pessoa tocou, por uns segundos. Depois volta a medir o centro. */
  @Command
  fun focus(invoke: Invoke) {
    val touch = invoke.parseArgs(TouchArgs::class.java)
    screen.runOnUiThread {
      focus(touch)
      invoke.resolve()
    }
  }

  private fun focus(touch: TouchArgs) {
    val view = preview ?: return
    val camera = camera ?: return
    val density = screen.resources.displayMetrics.density
    val x = (touch.left * density).toFloat() - view.left
    val y = (touch.top * density).toFloat() - view.top
    if (x < 0 || y < 0 || x > view.width || y > view.height) return
    val own = ++touches
    search(camera, PHOTO)
    val point = view.meteringPointFactory.createPoint(x, y)
    camera.cameraControl.startFocusAndMetering(FocusMeteringAction.Builder(point, METERED).disableAutoCancel().build())
    view.postDelayed({
      if (own == touches && camera === this.camera) letGo(camera)
    }, TOUCH_MS)
  }

  /** Larga o lugar tocado, se há um, e volta ao centro. */
  private fun letGo(camera: Camera) {
    val own = ++touches
    camera.cameraControl.cancelFocusAndMetering().addListener({
      if (own == touches && camera === this.camera) {
        search(camera, follow)
        center(camera)
      }
    }, ContextCompat.getMainExecutor(screen))
  }

  /**
   * Foco e luz medidos no meio da moldura, sem prazo e sem travar: a câmera segue procurando sozinha,
   * mas só ali. O lugar é o centro do que se vê: o giro não o muda, e o zoom o pede de novo.
   */
  private fun center(camera: Camera) {
    val middle = SurfaceOrientedMeteringPointFactory(1f, 1f).createPoint(0.5f, 0.5f, MIDDLE)
    camera.cameraControl.startFocusAndMetering(
      FocusMeteringAction.Builder(middle, METERED).setLockingMode(0).disableAutoCancel().build(),
    )
  }

  /** Como procurar o foco sem ninguém pedir. O de foto é o do CameraX. */
  @SuppressLint("UnsafeOptInUsageError")
  @OptIn(ExperimentalCamera2Interop::class)
  private fun search(camera: Camera, follow: String) {
    val modes = Camera2CameraInfo.from(camera.cameraInfo).getCameraCharacteristic(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES)
    val video = CameraMetadata.CONTROL_AF_MODE_CONTINUOUS_VIDEO
    val control = Camera2CameraControl.from(camera.cameraControl)
    if (follow == VIDEO && modes != null && video in modes) {
      control.setCaptureRequestOptions(CaptureRequestOptions.Builder().setCaptureRequestOption(CaptureRequest.CONTROL_AF_MODE, video).build())
    } else {
      control.clearCaptureRequestOptions()
    }
  }

  /** O que a lente faz em cada quadro. */
  private class Seen(val diopters: Double?, val mode: Int?, val isCentered: Boolean?, val zoom: Double?)

  @SuppressLint("UnsafeOptInUsageError")
  @OptIn(ExperimentalCamera2Interop::class)
  private fun watch(shown: Preview.Builder) {
    val focus = Focus()
    this.focus = focus
    lens = Seen(null, null, null, null)
    Camera2Interop.Extender(shown).setSessionCaptureCallback(object : CameraCaptureSession.CaptureCallback() {
      override fun onCaptureCompleted(session: CameraCaptureSession, request: CaptureRequest, result: TotalCaptureResult) {
        if (focus !== this@CameraPlugin.focus) return
        focus.see(result.get(CaptureResult.CONTROL_AF_STATE), SystemClock.elapsedRealtime())
        val whole = result.get(CaptureResult.SCALER_CROP_REGION)
        val area = result.get(CaptureResult.CONTROL_AF_REGIONS)?.firstOrNull { it.meteringWeight > 0 }?.rect
        lens = Seen(
          result.get(CaptureResult.LENS_FOCUS_DISTANCE)?.toDouble(),
          result.get(CaptureResult.CONTROL_AF_MODE),
          whole?.let { area != null && isMiddle(area, it) },
          whole?.let { zoomOf(result, it) },
        )
      }
    })
  }

  /** O zoom que valeu no quadro. Nos aparelhos antigos, é o pedaço do sensor que se usa. */
  private fun zoomOf(result: CaptureResult, used: Rect): Double? {
    val full = sensorWidth
    if (full == 0 || used.width() == 0) return null
    val ratio = if (Build.VERSION.SDK_INT >= 30) result.get(CaptureResult.CONTROL_ZOOM_RATIO)?.toDouble() ?: 1.0 else 1.0
    return ratio * full / used.width()
  }

  private fun isMiddle(area: Rect, whole: Rect): Boolean {
    val slack = whole.width() * 0.05
    return abs(area.exactCenterX() - whole.exactCenterX()) < slack &&
      abs(area.exactCenterY() - whole.exactCenterY()) < slack &&
      abs(area.width() - whole.width() * MIDDLE) < slack
  }

  /** O foco e o zoom em uso, para a tela de medida. Nada com a câmera fechada. */
  @Command
  fun lens(invoke: Invoke) {
    screen.runOnUiThread {
      val camera = camera ?: return@runOnUiThread invoke.resolve(JSObject())
      val (frames, focused, losses, returns) = focus.count()
      val seen = lens
      fun part(share: Double) = returns.getOrNull(minOf(returns.size - 1, (returns.size * share).toInt()))
      invoke.resolve(
        JSObject()
          .put("zoom", seen.zoom as Any?)
          .put("zoom_asked", camera.cameraInfo.zoomState.value?.zoomRatio?.toDouble() as Any?)
          .put("diopters", seen.diopters as Any?)
          .put("mode", seen.mode as Any?)
          .put("is_centered", seen.isCentered as Any?)
          .put("is_lit", camera.cameraInfo.takeIf { it.hasFlashUnit() }?.let { it.torchState.value == TorchState.ON } as Any?)
          .put("frames", frames)
          .put("focused", focused)
          .put("losses", losses)
          .put("back", part(0.5) as Any?)
          .put("back_late", part(0.95) as Any?),
      )
    }
  }

  @Command
  fun close(invoke: Invoke) {
    screen.runOnUiThread {
      close()
      invoke.resolve()
    }
  }

  /** Onde ficam as imagens guardadas, fora de qualquer cópia do Android, e quanto há livre ali. */
  @Command
  fun images(invoke: Invoke) {
    val own = screen.noBackupFilesDir
    invoke.resolve(JSObject().put("folder", File(own, "leituras").path).put("free", own.usableSpace))
  }

  /** O calor, como o Android o conta: de 0 (nenhum aperto) a 6, e a bateria em graus. */
  @Command
  fun heat(invoke: Invoke) {
    val battery = screen.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
    val tenths = battery?.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, 0) ?: 0
    val status = if (Build.VERSION.SDK_INT >= 29) screen.getSystemService(PowerManager::class.java).currentThermalStatus else null
    invoke.resolve(JSObject().put("status", status as Any?).put("battery", tenths / 10.0))
  }

  /** Põe a câmera atrás da página e deixa a página transparente. O que ela não pinta, mostra a câmera. */
  private fun show(area: AreaArgs) {
    val page = webView ?: return
    val holder = page.parent as? ViewGroup ?: return
    val view = PreviewView(screen)
    // Numa textura, ela anda junto da página. A outra forma abre um buraco na janela.
    view.implementationMode = PreviewView.ImplementationMode.COMPATIBLE
    view.scaleType = PreviewView.ScaleType.FILL_CENTER
    // Até o primeiro quadro, e depois de uma pausa.
    view.setBackgroundColor(WAITING)
    holder.addView(view, 0, place(area))
    page.setBackgroundColor(Color.TRANSPARENT)
    preview = view
    displays.registerDisplayListener(turns, null)
  }

  private fun place(area: AreaArgs): FrameLayout.LayoutParams {
    val density = screen.resources.displayMetrics.density
    fun px(length: Double) = (length * density).roundToInt()
    return FrameLayout.LayoutParams(px(area.width), px(area.height)).apply {
      leftMargin = px(area.left)
      topMargin = px(area.top)
    }
  }

  private fun close() {
    release()
    stopped = null
    zoomed = null
    torched = null
    tones?.release()
    tones = null
    val view = preview ?: return
    preview = null
    displays.unregisterDisplayListener(turns)
    // O quadro opaco da página pode chegar depois deste pedido: antes dele, veria-se um buraco.
    view.postDelayed({
      if (preview == null) webView?.setBackgroundColor(ContextCompat.getColor(screen, R.color.background))
      (view.parent as? ViewGroup)?.removeView(view)
    }, LAST_IMAGE_MS)
  }

  /** Solta a câmera, e deixa o lugar dela na página. */
  private fun release() {
    turn++
    watched?.run { first.removeObserver(second) }
    watched = null
    lit?.run { first.removeObserver(second) }
    lit = null
    camera = null
    provider?.unbindAll()
    provider = null
    uses = null
  }

  private fun bind(provider: ProcessCameraProvider, own: Int): String {
    val view = preview ?: return BUSY
    val ratio = AspectRatioStrategy(AspectRatio.RATIO_4_3, AspectRatioStrategy.FALLBACK_RULE_AUTO)
    val shown = Preview.Builder()
      .also(::watch)
      .setResolutionSelector(ResolutionSelector.Builder().setAspectRatioStrategy(ratio).build())
      .build()
    val read = ImageAnalysis.Builder()
      // Com o leitor ocupado, só o quadro mais novo espera.
      .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
      .setResolutionSelector(
        ResolutionSelector.Builder()
          .setAspectRatioStrategy(ratio)
          .setResolutionStrategy(ResolutionStrategy(FRAME, ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER))
          .build(),
      )
      .build()
    // Um quadro que não passa se perde, e o seguinte tenta.
    read.setAnalyzer(frames) { image -> image.use { runCatching { FrameLink.send(it) } } }
    shown.surfaceProvider = view.surfaceProvider
    provider.unbindAll()
    uses = Pair(shown, read)
    val camera = provider.bindToLifecycle(screen, CameraSelector.DEFAULT_BACK_CAMERA, shown, read)
    this.camera = camera
    search(camera, follow)
    val start = startZoom(camera)
    this.start = start
    setZoom(camera, saved.getFloat(ZOOM, start.toFloat()).toDouble())
    val state = camera.cameraInfo.cameraState
    val observer = Observer<CameraState> { now ->
      if (own != turn) return@Observer
      now.error?.let(::trouble)
      // Também quando ela reabre sozinha, depois de um erro que passou.
      if (now.type == CameraState.Type.OPEN && own == turn) center(camera)
    }
    state.observe(screen, observer)
    watched = Pair(state, observer)
    watchTorch(camera, own)
    // O aparelho pode ter girado enquanto ela abria.
    aim()
    return READY
  }

  /** Conta a lanterna, também quando é o Android que a apaga. Sem ela no aparelho, diz uma vez que não há. */
  private fun watchTorch(camera: Camera, own: Int) {
    if (!camera.cameraInfo.hasFlashUnit()) return tellTorch(null)
    val state = camera.cameraInfo.torchState
    val observer = Observer<Int> { if (own == turn) tellTorch(it == TorchState.ON) }
    lit = Pair(state, observer)
    state.observe(screen, observer)
  }

  private fun tellTorch(isOn: Boolean?) {
    torched?.send(JSObject().apply { if (isOn != null) put("is_on", isOn) })
  }

  /** Acende ou apaga. Com a câmera solta, ou sem lanterna, não faz nada. O que valeu, [watchTorch] conta. */
  @Command
  fun torch(invoke: Invoke) {
    val isOn = invoke.parseArgs(TorchArgs::class.java).on
    screen.runOnUiThread {
      camera?.takeIf { it.cameraInfo.hasFlashUnit() }?.cameraControl?.enableTorch(isOn)
      invoke.resolve()
    }
  }

  /**
   * O som e a vibração de uma carta. A vibração é a resposta ao toque do Android: não pede permissão, e
   * só acontece se a pessoa a tem ligada no aparelho.
   */
  @Command
  fun signal(invoke: Invoke) {
    val args = invoke.parseArgs(SignalArgs::class.java)
    screen.runOnUiThread {
      if (args.vibration) vibrate(args.entered)
      if (args.sound) sound(args.entered)
      invoke.resolve()
    }
  }

  private fun vibrate(entered: Boolean) {
    val kind = when {
      Build.VERSION.SDK_INT >= 30 -> if (entered) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.REJECT
      entered -> HapticFeedbackConstants.VIRTUAL_KEY
      else -> HapticFeedbackConstants.LONG_PRESS
    }
    screen.window.decorView.performHapticFeedback(kind)
  }

  private fun sound(entered: Boolean) {
    if (preview == null) return
    // O volume do sistema nem sempre se cala sozinho no silencioso.
    if (screen.getSystemService(AudioManager::class.java).ringerMode != AudioManager.RINGER_MODE_NORMAL) return
    // O Android pode não ter mais canais de som. Sem aviso, a leitura segue.
    val tones = tones ?: runCatching { ToneGenerator(AudioManager.STREAM_SYSTEM, VOLUME) }.getOrNull() ?: return
    this.tones = tones
    tones.startTone(if (entered) ToneGenerator.TONE_PROP_ACK else ToneGenerator.TONE_PROP_NACK)
  }

  /** O que se resolve sozinho não conta. O resto fecha a câmera, e a página diz. */
  private fun trouble(error: CameraState.StateError) {
    val isTaken = error.code == CameraState.ERROR_CAMERA_IN_USE || error.code == CameraState.ERROR_MAX_CAMERAS_IN_USE
    if (error.type == CameraState.ErrorType.RECOVERABLE && !isTaken) return
    val why = when (error.code) {
      CameraState.ERROR_CAMERA_IN_USE, CameraState.ERROR_MAX_CAMERAS_IN_USE -> "Outro aplicativo está usando a câmera."
      CameraState.ERROR_CAMERA_DISABLED -> "O Android bloqueou o uso da câmera."
      CameraState.ERROR_DO_NOT_DISTURB_MODE_ENABLED -> "O modo Não perturbe está bloqueando a câmera."
      else -> "A câmera parou."
    }
    stop(why)
  }

  /** Fecha sem a página pedir, e diz por quê. */
  private fun stop(why: String) {
    val listener = stopped
    close()
    listener?.send(JSObject().put("why", why))
  }

  /** Muda o zoom com a câmera aberta. A escolha fica no aparelho, e vale na próxima vez. */
  @Command
  fun zoom(invoke: Invoke) {
    val asked = invoke.parseArgs(ZoomArgs::class.java).zoom
    screen.runOnUiThread {
      camera?.takeIf { asked.isFinite() }?.let {
        saved.edit().apply { if (Lens.isSame(asked, start)) remove(ZOOM) else putFloat(ZOOM, asked.toFloat()) }.apply()
        setZoom(it, asked)
      }
      invoke.resolve()
    }
  }

  private val saved get() = screen.getSharedPreferences("camera", Context.MODE_PRIVATE)

  private fun most(camera: Camera) = camera.cameraInfo.zoomState.value?.maxZoomRatio?.toDouble() ?: 1.0

  private fun setZoom(camera: Camera, zoom: Double) {
    val most = most(camera)
    val done = camera.cameraControl.setZoomRatio(zoom.coerceIn(1.0, maxOf(1.0, most)).toFloat())
    done.addListener({
      if (camera !== this.camera) return@addListener
      // Nos aparelhos antigos, o lugar medido é contado dentro do zoom: só depois dele. Se a pessoa
      // tocou na imagem, o toque acaba aqui.
      letGo(camera)
      val now = camera.cameraInfo.zoomState.value?.zoomRatio?.toDouble() ?: 1.0
      val choices = JSArray().apply { Lens.choices(start, most).forEach { put(it) } }
      zoomed?.send(JSObject().put("now", now).put("start", start).put("choices", choices))
    }, ContextCompat.getMainExecutor(screen))
  }

  @SuppressLint("UnsafeOptInUsageError")
  @OptIn(ExperimentalCamera2Interop::class)
  private fun startZoom(camera: Camera): Double {
    val info = Camera2CameraInfo.from(camera.cameraInfo)
    sensorWidth = info.getCameraCharacteristic(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE)?.width() ?: 0
    val calibration = info.getCameraCharacteristic(CameraCharacteristics.LENS_INFO_FOCUS_DISTANCE_CALIBRATION)
    val sensor = info.getCameraCharacteristic(CameraCharacteristics.SENSOR_INFO_PHYSICAL_SIZE)
    val lens = Lens(
      nearestDiopters = info.getCameraCharacteristic(CameraCharacteristics.LENS_INFO_MINIMUM_FOCUS_DISTANCE)?.toDouble(),
      isCalibrated = calibration != null && calibration != CameraMetadata.LENS_INFO_FOCUS_DISTANCE_CALIBRATION_UNCALIBRATED,
      focalMm = info.getCameraCharacteristic(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)?.firstOrNull()?.toDouble(),
      sensorMm = sensor?.let { maxOf(it.width, it.height).toDouble() },
    )
    return lens.startZoom(most(camera))
  }

  companion object {
    const val CAMERA = "camera"
    private const val ZOOM = "zoom"
    private const val READY = "ready"
    private const val NEEDS_PERMISSION = "ask"
    private const val DENIED = "denied"
    private const val NO_CAMERA = "none"
    private const val BUSY = "busy"

    /** O tamanho em que o leitor foi medido. */
    private val FRAME = Size(1280, 960)

    /** O que se vê no lugar da câmera antes da imagem. A página conta com esta cor. */
    private val WAITING = Color.rgb(0x23, 0x21, 0x1f)
    private const val LAST_IMAGE_MS = 150L

    /** De 0 a 100, por dentro do volume do sistema. */
    private const val VOLUME = 80

    private const val METERED = FocusMeteringAction.FLAG_AF or FocusMeteringAction.FLAG_AE

    /** O lado do pedaço medido, contra o do quadro: cabe na carta que enche a moldura, em pé e deitado. */
    private const val MIDDLE = 0.4f

    /** Quanto vale um toque. Mais que isto, a carta seguinte ficaria sem foco. */
    private const val TOUCH_MS = 3_000L
  }
}