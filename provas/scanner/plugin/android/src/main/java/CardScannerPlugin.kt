package com.neves.cardscanner

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.hardware.display.DisplayManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Size
import android.view.ViewGroup
import android.webkit.WebView
import android.widget.FrameLayout
import androidx.appcompat.app.AppCompatActivity
import androidx.camera.core.AspectRatio
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import app.tauri.PermissionState
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.opencv.android.OpenCVLoader
import org.opencv.core.Mat
import org.opencv.core.Size as CvSize
import org.opencv.imgcodecs.Imgcodecs
import org.opencv.imgproc.Imgproc
import java.io.File
import java.util.concurrent.Executors
import kotlin.concurrent.thread
import kotlin.math.max

@InvokeArg
internal class OpenArgs {
    lateinit var channel: Channel
}

@InvokeArg
internal class BenchArgs {
    var stripWidth: Int = CardReader.STRIP_WIDTH
}

@TauriPlugin(permissions = [Permission(strings = [Manifest.permission.CAMERA], alias = "camera")])
class CardScannerPlugin(private val activity: Activity) : Plugin(activity) {
    private lateinit var webView: WebView
    private var session: Session? = null

    override fun load(webView: WebView) {
        this.webView = webView
    }

    @Command
    fun open(invoke: Invoke) {
        val channel = invoke.parseArgs(OpenArgs::class.java).channel
        if (!activity.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)) {
            return invoke.reject("este aparelho não tem câmera")
        }
        if (getPermissionState("camera") != PermissionState.GRANTED) {
            return invoke.reject("sem permissão de câmera")
        }
        if (!OpenCVLoader.initLocal()) return invoke.reject("o OpenCV não carregou")
        activity.runOnUiThread {
            session?.close()
            session = Session(channel).also { it.start(invoke) }
        }
    }

    @Command
    fun close(invoke: Invoke) {
        activity.runOnUiThread {
            session?.close()
            session = null
            invoke.resolve()
        }
    }

    @Command
    fun openAppSettings(invoke: Invoke) {
        val uri = Uri.fromParts("package", activity.packageName, null)
        activity.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, uri))
        invoke.resolve()
    }

    /**
     * Passa fotos de `Android/data/<pacote>/files/bench` pela mesma leitura, reduzidas ao
     * tamanho de um quadro da câmera. Serve para conferir a leitura no emulador.
     */
    @Command
    fun bench(invoke: Invoke) {
        val stripWidth = invoke.parseArgs(BenchArgs::class.java).stripWidth
        if (!OpenCVLoader.initLocal()) return invoke.reject("o OpenCV não carregou")
        thread {
            val results = JSArray()
            CardReader(stripWidth).use { reader ->
                reader.warmUp(60_000)
                File(activity.getExternalFilesDir(null), "bench").listFiles().orEmpty().sorted().forEach { file ->
                    val photo = Imgcodecs.imread(file.absolutePath, Imgcodecs.IMREAD_GRAYSCALE)
                    if (!photo.empty()) {
                        val scale = FRAME.width.toDouble() / max(photo.cols(), photo.rows())
                        val frame = Mat()
                        Imgproc.resize(photo, frame, CvSize(), scale, scale, Imgproc.INTER_AREA)
                        results.put(reader.read(frame).put("file", file.name))
                        frame.release()
                    }
                    photo.release()
                }
            }
            invoke.resolve(JSObject().put("results", results))
        }
    }

    override fun onDestroy(activity: AppCompatActivity) {
        session?.close()
        session = null
    }

    /** A câmera aberta: prévia atrás do WebView e análise numa thread própria. */
    private inner class Session(private val channel: Channel) : DisplayManager.DisplayListener {
        private val preview = PreviewView(activity)
        private val executor = Executors.newSingleThreadExecutor()
        private val displays = activity.getSystemService(Context.DISPLAY_SERVICE) as DisplayManager
        private val reader = CardReader()
        private var provider: ProcessCameraProvider? = null
        private var analysis: ImageAnalysis? = null
        private var closed = false

        fun start(invoke: Invoke) {
            val parent = webView.parent as ViewGroup
            // Índice 0: a prévia fica atrás do WebView, que continua recebendo os toques.
            parent.addView(preview, 0, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
            webView.setBackgroundColor(Color.TRANSPARENT)
            webView.keepScreenOn = true
            displays.registerDisplayListener(this, Handler(Looper.getMainLooper()))
            thread { emit("ready", reader.warmUp(120_000)) }

            val future = ProcessCameraProvider.getInstance(activity)
            future.addListener({
                if (!closed) {
                    try {
                        bind(future.get())
                        invoke.resolve(deviceInfo())
                    } catch (e: Exception) {
                        close()
                        invoke.reject("a câmera não abriu: ${e.cause?.message ?: e.message}")
                    }
                } else {
                    invoke.reject("fechado antes de abrir")
                }
            }, ContextCompat.getMainExecutor(activity))
        }

        private fun bind(provider: ProcessCameraProvider) {
            this.provider = provider
            val ratio = AspectRatioStrategy(AspectRatio.RATIO_4_3, AspectRatioStrategy.FALLBACK_RULE_AUTO)
            val view = Preview.Builder()
                .setResolutionSelector(ResolutionSelector.Builder().setAspectRatioStrategy(ratio).build())
                .build()
            view.surfaceProvider = preview.surfaceProvider
            val analysis = ImageAnalysis.Builder()
                // Com a análise ocupada, o quadro velho é descartado e fica só o mais novo.
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .setResolutionSelector(
                    ResolutionSelector.Builder()
                        .setAspectRatioStrategy(ratio)
                        .setResolutionStrategy(ResolutionStrategy(FRAME, ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER))
                        .build(),
                )
                .build()
            analysis.setAnalyzer(executor, FrameAnalyzer(reader) { emit("frame", it) })
            this.analysis = analysis
            val owner = activity as AppCompatActivity
            val camera = provider.bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, view, analysis)
            camera.cameraInfo.cameraState.observe(owner) { state ->
                emit("camera", JSObject().put("state", state.type.name).put("error", state.error?.code))
            }
        }

        private fun deviceInfo() = JSObject()
            .put("device", "${Build.MANUFACTURER} ${Build.MODEL}")
            .put("android", Build.VERSION.SDK_INT)
            .put("mlkit", BuildConfig.MLKIT)

        private fun emit(type: String, data: JSObject) {
            if (!closed) channel.send(data.put("type", type))
        }

        fun close() {
            if (closed) return
            closed = true
            displays.unregisterDisplayListener(this)
            analysis?.clearAnalyzer()
            provider?.unbindAll()
            (preview.parent as? ViewGroup)?.removeView(preview)
            webView.setBackgroundColor(Color.WHITE)
            webView.keepScreenOn = false
            // Depois do quadro em andamento: fechar o leitor no meio dele derruba a leitura.
            executor.execute(reader::close)
            executor.shutdown()
        }

        override fun onDisplayChanged(displayId: Int) {
            // A atividade não é recriada ao girar: a análise precisa saber a nova posição. O
            // Display da própria View ainda traz a posição anterior neste momento.
            displays.getDisplay(displayId)?.let { analysis?.targetRotation = it.rotation }
        }

        override fun onDisplayAdded(displayId: Int) = Unit

        override fun onDisplayRemoved(displayId: Int) = Unit
    }

    private companion object {
        val FRAME = Size(1280, 960)
    }
}
