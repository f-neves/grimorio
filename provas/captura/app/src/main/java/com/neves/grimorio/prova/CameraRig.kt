package com.neves.grimorio.prova

import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraMetadata
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.CaptureResult
import android.hardware.camera2.TotalCaptureResult
import android.graphics.ImageFormat
import android.os.SystemClock
import android.util.Size
import androidx.activity.ComponentActivity
import androidx.annotation.OptIn
import androidx.camera.camera2.interop.Camera2CameraInfo
import androidx.camera.camera2.interop.Camera2Interop
import androidx.camera.camera2.interop.ExperimentalCamera2Interop
import androidx.camera.core.AspectRatio
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.FocusMeteringAction
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageCapture
import androidx.camera.core.ImageCaptureException
import androidx.camera.core.ImageProxy
import androidx.camera.core.MeteringPoint
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

/**
 * A câmera em dois arranjos, porque nem todo aparelho dá os quadros grandes e a foto na
 * resolução máxima ao mesmo tempo: `live` tem os quadros de 1280×960 e a foto; `high`, os
 * quadros grandes. A troca acontece no meio de cada captura.
 *
 * Tudo aqui, menos `focus` e `release`, roda fora da thread da tela.
 */
@OptIn(ExperimentalCamera2Interop::class)
class CameraRig(private val activity: ComponentActivity, private val view: PreviewView) {
    private val frames = Executors.newSingleThreadExecutor()
    private lateinit var provider: ProcessCameraProvider
    private var camera: Camera? = null
    private var photo: ImageCapture? = null

    /** O ponto que a pessoa tocou. Vale para esta carta, também depois das trocas de arranjo. */
    @Volatile private var touched: MeteringPoint? = null
    @Volatile private var wanted: Wanted? = null
    @Volatile private var isLive = false
    @Volatile private var sensor = Sensor()
    @Volatile private var everyFrame: ((ImageProxy) -> Unit)? = null
    @Volatile private var streamTrouble: Throwable? = null

    private class Wanted(val count: Int, val everyMs: Long) {
        val frames = ArrayList<Frame>()
        val done = CountDownLatch(1)
        @Volatile var trouble: Throwable? = null
        // O primeiro a chegar pode ser de antes do toque.
        var skip = 1
        var last = 0L
    }

    /** Os números do sensor em cada quadro, pela hora dele. Um por arranjo, para não misturar. */
    private class Sensor : CameraCaptureSession.CaptureCallback() {
        private val byTime = object : LinkedHashMap<Long, JSONObject>() {
            override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Long, JSONObject>) = size > SENSOR_KEPT
        }

        @Volatile var isSettled = false
            private set

        override fun onCaptureCompleted(session: CameraCaptureSession, request: CaptureRequest, result: TotalCaptureResult) {
            val time = result.get(CaptureResult.SENSOR_TIMESTAMP) ?: return
            val focus = result.get(CaptureResult.CONTROL_AF_STATE)
            val light = result.get(CaptureResult.CONTROL_AE_STATE)
            val fixed = result.get(CaptureResult.CONTROL_AF_MODE) == CameraMetadata.CONTROL_AF_MODE_OFF
            isSettled = (fixed || focus in FOCUS_AT_REST) && (light == null || light in LIGHT_AT_REST)
            val numbers = JSONObject()
                .put("exposureNs", result.get(CaptureResult.SENSOR_EXPOSURE_TIME))
                .put("iso", result.get(CaptureResult.SENSOR_SENSITIVITY))
                .put("focusDiopters", result.get(CaptureResult.LENS_FOCUS_DISTANCE)?.toDouble())
                .put("focusState", focus)
                .put("lightState", light)
                .put("zoomRegion", result.get(CaptureResult.SCALER_CROP_REGION)?.flattenToString())
            synchronized(byTime) { byTime[time] = numbers }
        }

        fun of(time: Long): Numbers = { synchronized(byTime) { byTime[time] } }
    }

    /** Abre a câmera e devolve o que o aparelho oferece. */
    fun open(): JSONObject {
        provider = ProcessCameraProvider.getInstance(activity).get(20, TimeUnit.SECONDS)
        check(provider.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)) { "este aparelho não tem câmera traseira" }
        bindLive()
        val info = Camera2CameraInfo.from(camera!!.cameraInfo)
        val map = info.getCameraCharacteristic(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
        fun sizes(format: Int) = JSONArray(map?.getOutputSizes(format).orEmpty().map(Size::toString))
        return JSONObject()
            .put("level", info.getCameraCharacteristic(CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL))
            .put("orientation", info.getCameraCharacteristic(CameraCharacteristics.SENSOR_ORIENTATION))
            .put("nearestFocusDiopters", info.getCameraCharacteristic(CameraCharacteristics.LENS_INFO_MINIMUM_FOCUS_DISTANCE)?.toDouble())
            .put("analysisSizes", sizes(ImageFormat.YUV_420_888))
            .put("photoSizes", sizes(ImageFormat.JPEG))
    }

    /** Entrega cada quadro de 1280×960 a `work` durante um tempo, e conta quantos passaram. */
    fun stream(forMs: Long, work: (ImageProxy) -> Unit): Int {
        var count = 0
        streamTrouble = null
        everyFrame = { image ->
            work(image)
            count++
        }
        Thread.sleep(forMs)
        everyFrame = null
        streamTrouble?.let { throw IllegalStateException("a câmera falhou durante a medida: ${it.message ?: it}", it) }
        // A conta é da thread dos quadros: espera o último dela.
        return frames.submit<Int> { count }.get(10, TimeUnit.SECONDS)
    }

    /** Entrega cada quadro de 1280×960 a `work`, até a câmera fechar. */
    fun watch(work: (ImageProxy) -> Unit) {
        everyFrame = work
    }

    fun shoot(recipe: Recipe): Shot {
        val times = JSONObject()
        fun <T> timed(name: String, work: () -> T): T {
            val start = SystemClock.elapsedRealtime()
            return work().also { times.put(name, SystemClock.elapsedRealtime() - start) }
        }
        // A volta da captura anterior pode ter falhado.
        if (!isLive) bindLive()
        val (live, photo) = try {
            timed("liveMs") { grab(recipe.liveFrames, recipe.liveEveryMs) } to timed("photoMs", ::takePhoto)
        } catch (e: Exception) {
            // Câmera que travou não destrava sozinha: o próximo Capturar a religa.
            isLive = false
            throw e
        }
        // Daqui em diante o principal já existe: nada que falhe joga fora os quadros e a foto.
        var highError: String? = null
        // Sem quadros grandes na receita, a câmera nem troca de arranjo.
        val high = if (recipe.highFrames == 0) emptyList() else try {
            timed("bindHighMs") { bindHigh() }
            times.put("settled", timed("settleMs", ::settle))
            timed("highMs") { grab(recipe.highFrames, HIGH_EVERY_MS) }
        } catch (e: Exception) {
            highError = e.message ?: e.toString()
            emptyList()
        }
        wanted = null
        touched = null
        if (isLive) return Shot(live, photo, high, highError, times)
        runCatching { timed("bindLiveMs") { bindLive() } }.onFailure { times.put("bindLiveError", it.message ?: it.toString()) }
        return Shot(live, photo, high, highError, times)
    }

    /** Na thread da tela. */
    fun focus(x: Float, y: Float) {
        touched = view.meteringPointFactory.createPoint(x, y).also(::focusOn)
    }

    private fun focusOn(point: MeteringPoint) =
        camera?.cameraControl?.startFocusAndMetering(FocusMeteringAction.Builder(point).build())

    /** Na thread da tela. */
    fun release() {
        wanted = null
        everyFrame = null
        if (::provider.isInitialized) provider.unbindAll()
        frames.shutdown()
    }

    private fun bindLive() {
        bind(LIVE, ::photoOutput)
        isLive = true
    }

    private fun photoOutput() =
        ImageCapture.Builder()
            .setCaptureMode(ImageCapture.CAPTURE_MODE_MAXIMIZE_QUALITY)
            .setFlashMode(ImageCapture.FLASH_MODE_OFF)
            .setResolutionSelector(
                ResolutionSelector.Builder()
                    .setAspectRatioStrategy(RATIO)
                    // Perto de 12 MP. Os modos de 50 e 200 MP não cabem na memória junto dos quadros.
                    .setResolutionStrategy(ResolutionStrategy(PHOTO, ResolutionStrategy.FALLBACK_RULE_CLOSEST_LOWER_THEN_HIGHER))
                    .build(),
            )
            .build()

    private fun bindHigh() = bind(HIGH) { null }

    private fun bind(size: Size, makePhoto: () -> ImageCapture?) = onScreen {
        isLive = false
        val numbers = Sensor()
        val previewBuilder = Preview.Builder()
            .setResolutionSelector(ResolutionSelector.Builder().setAspectRatioStrategy(RATIO).build())
        Camera2Interop.Extender(previewBuilder).setSessionCaptureCallback(numbers)
        val preview = previewBuilder.build()
        val analysis = ImageAnalysis.Builder()
            .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
            .setResolutionSelector(
                ResolutionSelector.Builder()
                    .setAspectRatioStrategy(RATIO)
                    .setResolutionStrategy(ResolutionStrategy(size, ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER))
                    .build(),
            )
            .build()
        val capture = makePhoto()
        // Um quadro que não se converte falha a captura, e não o aplicativo.
        analysis.setAnalyzer(frames) { image ->
            runCatching { image.use { receive(it, numbers) } }.onFailure { error ->
                streamTrouble = error
                wanted?.let {
                    it.trouble = error
                    it.done.countDown()
                }
            }
        }
        provider.unbindAll()
        sensor = numbers
        preview.surfaceProvider = view.surfaceProvider
        camera = provider.bindToLifecycle(activity, CameraSelector.DEFAULT_BACK_CAMERA, *listOfNotNull(preview, analysis, capture).toTypedArray())
        photo = capture
        touched?.let(::focusOn)
    }

    /** Espera foco e luz pararem depois da troca de arranjo. Passado o prazo, grava assim mesmo, e o registro diz. */
    private fun settle(): Boolean {
        val deadline = SystemClock.elapsedRealtime() + SETTLE_MS
        val current = sensor
        while (SystemClock.elapsedRealtime() < deadline) {
            if (current.isSettled) return true
            Thread.sleep(30)
        }
        return false
    }

    private fun grab(count: Int, everyMs: Long): List<Frame> {
        val request = Wanted(count, everyMs)
        wanted = request
        check(request.done.await(count * everyMs + FRAMES_TIMEOUT_MS, TimeUnit.MILLISECONDS)) { "a câmera parou de mandar imagem" }
        wanted = null
        request.trouble?.let { throw IllegalStateException("o quadro da câmera não se converteu: ${it.message ?: it}", it) }
        return request.frames
    }

    private fun receive(image: ImageProxy, numbers: Sensor) {
        everyFrame?.let { return it(image) }
        val request = wanted ?: return
        // Quadro atrasado do arranjo anterior.
        if (numbers !== sensor) return
        val now = SystemClock.elapsedRealtime()
        if (request.skip > 0) {
            request.skip--
            return
        }
        if (request.frames.size == request.count || (request.last > 0 && now - request.last < request.everyMs)) return
        request.last = now
        val info = image.imageInfo
        request.frames += Frame(nv21(image), image.width, image.height, info.rotationDegrees, info.timestamp / 1_000_000, numbers.of(info.timestamp))
        if (request.frames.size == request.count) request.done.countDown()
    }

    private fun takePhoto(): Photo {
        val capture = checkNotNull(photo) { "a câmera ainda não abriu" }
        val done = CountDownLatch(1)
        val answer = AtomicReference<Result<Photo>>()
        val numbers = sensor
        capture.takePicture(
            frames,
            object : ImageCapture.OnImageCapturedCallback() {
                override fun onCaptureSuccess(image: ImageProxy) {
                    answer.set(
                        runCatching {
                            image.use {
                                val buffer = it.planes[0].buffer
                                val bytes = ByteArray(buffer.remaining()).also(buffer::get)
                                val info = it.imageInfo
                                Photo(bytes, it.width, it.height, info.rotationDegrees, info.timestamp / 1_000_000, numbers.of(info.timestamp))
                            }
                        },
                    )
                    done.countDown()
                }

                override fun onError(exception: ImageCaptureException) {
                    answer.set(Result.failure(exception))
                    done.countDown()
                }
            },
        )
        check(done.await(PHOTO_TIMEOUT_MS, TimeUnit.MILLISECONDS)) { "a foto não saiu" }
        return answer.get().getOrThrow()
    }

    /** Faz na thread da tela e espera. O erro volta para quem chamou. */
    private fun onScreen(work: () -> Unit) {
        val done = CountDownLatch(1)
        val answer = AtomicReference<Result<Unit>>()
        activity.runOnUiThread {
            answer.set(runCatching(work))
            done.countDown()
        }
        check(done.await(10, TimeUnit.SECONDS)) { "a câmera não abriu" }
        answer.get().getOrThrow()
    }

    private companion object {
        val LIVE = Size(1280, 960)
        val HIGH = Size(1920, 1440)
        val PHOTO = Size(4032, 3024)
        val RATIO = AspectRatioStrategy(AspectRatio.RATIO_4_3, AspectRatioStrategy.FALLBACK_RULE_AUTO)
        const val HIGH_EVERY_MS = 200L
        const val SETTLE_MS = 1_500L
        const val FRAMES_TIMEOUT_MS = 10_000L

        /** Uns 20 segundos: a troca de carta grava seis, e o registro só se escreve depois da foto. */
        const val SENSOR_KEPT = 600
        const val PHOTO_TIMEOUT_MS = 15_000L

        val FOCUS_AT_REST = setOf(
            CameraMetadata.CONTROL_AF_STATE_PASSIVE_FOCUSED,
            CameraMetadata.CONTROL_AF_STATE_PASSIVE_UNFOCUSED,
            CameraMetadata.CONTROL_AF_STATE_FOCUSED_LOCKED,
            CameraMetadata.CONTROL_AF_STATE_NOT_FOCUSED_LOCKED,
        )
        val LIGHT_AT_REST = setOf(
            CameraMetadata.CONTROL_AE_STATE_CONVERGED,
            CameraMetadata.CONTROL_AE_STATE_LOCKED,
            CameraMetadata.CONTROL_AE_STATE_FLASH_REQUIRED,
        )

        /** Junta os três planos da câmera num NV21: o cinza inteiro, depois as cores em pares. */
        fun nv21(image: ImageProxy): ByteArray {
            val width = image.width
            val height = image.height
            val out = ByteArray(width * height * 3 / 2)
            val gray = image.planes[0]
            for (row in 0 until height) {
                gray.buffer.position(row * gray.rowStride)
                gray.buffer.get(out, row * width, width)
            }
            val blue = image.planes[1]
            val red = image.planes[2]
            var at = width * height
            for (row in 0 until height / 2) {
                for (column in 0 until width / 2) {
                    out[at++] = red.buffer.get(row * red.rowStride + column * red.pixelStride)
                    out[at++] = blue.buffer.get(row * blue.rowStride + column * blue.pixelStride)
                }
            }
            return out
        }
    }
}
