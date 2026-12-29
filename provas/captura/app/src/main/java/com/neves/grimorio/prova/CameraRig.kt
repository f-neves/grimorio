package com.neves.grimorio.prova

import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CameraMetadata
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.CaptureResult
import android.hardware.camera2.TotalCaptureResult
import android.graphics.ImageFormat
import android.os.Build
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
import kotlin.math.abs

/**
 * A câmera em dois arranjos, porque nem todo aparelho dá os quadros grandes e a foto na
 * resolução máxima ao mesmo tempo: `live` tem os quadros de 1280×960 e a foto; `high`, os
 * quadros grandes. A troca acontece no meio de cada captura.
 *
 * Tudo aqui, menos `focus`, `setZoom` e `release`, roda fora da thread da tela.
 */
@OptIn(ExperimentalCamera2Interop::class)
class CameraRig(
    private val activity: ComponentActivity,
    private val view: PreviewView,
    /** O zoom que a pessoa já escolheu. Nulo: a câmera começa pelo que a lente pede. */
    private val chosen: Double? = 1.0,
    /** Muda quando a carta fica perto demais para o foco, e quando deixa de estar. Na thread da tela. */
    private val onTooClose: (Boolean) -> Unit = {},
) {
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
    @Volatile private var lens = Lens(null, false, null, null)
    private val tooClose = TooClose()
    private var hasPhotoFailed = false

    @Volatile var zoom = Zoom(chosen ?: 1.0, isChosen = chosen != null)
        private set

    /** Os zooms que este aparelho alcança. */
    @Volatile var zooms = listOf(1.0)
        private set

    private class Wanted(val count: Int, val everyMs: Long) {
        val frames = ArrayList<Frame>()
        val done = CountDownLatch(1)
        @Volatile var trouble: Throwable? = null
        // O primeiro a chegar pode ser de antes do toque.
        var skip = 1
        var last = 0L
    }

    /** Os números do sensor em cada quadro, pela hora dele. Um por arranjo, para não misturar. */
    private inner class Sensor : CameraCaptureSession.CaptureCallback() {
        private val byTime = object : LinkedHashMap<Long, JSONObject>() {
            override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Long, JSONObject>) = size > SENSOR_KEPT
        }

        @Volatile var isSettled = false
            private set

        /** A largura do sensor inteiro. Nos aparelhos antigos, o zoom é o pedaço dele que se usa. */
        @Volatile var fullWidth = 0

        /** O zoom do último quadro, ou nada se o aparelho não diz. */
        @Volatile var zoom: Double? = null
            private set

        /** Já chegou algum quadro deste arranjo. */
        @Volatile var isAwake = false
            private set

        override fun onCaptureCompleted(session: CameraCaptureSession, request: CaptureRequest, result: TotalCaptureResult) {
            val time = result.get(CaptureResult.SENSOR_TIMESTAMP) ?: return
            val focus = result.get(CaptureResult.CONTROL_AF_STATE)
            val light = result.get(CaptureResult.CONTROL_AE_STATE)
            val fixed = result.get(CaptureResult.CONTROL_AF_MODE) == CameraMetadata.CONTROL_AF_MODE_OFF
            isSettled = (fixed || focus in FOCUS_AT_REST) && (light == null || light in LIGHT_AT_REST)
            val region = result.get(CaptureResult.SCALER_CROP_REGION)
            val ratio = if (Build.VERSION.SDK_INT >= 30) result.get(CaptureResult.CONTROL_ZOOM_RATIO)?.toDouble() ?: 1.0 else 1.0
            zoom = if (region == null || region.width() == 0 || fullWidth == 0) null else ratio * fullWidth / region.width()
            isAwake = true
            val focal = result.get(CaptureResult.LENS_FOCAL_LENGTH)?.toDouble()
            val distance = result.get(CaptureResult.LENS_FOCUS_DISTANCE)?.toDouble()
            if (!fixed && lens.hasFocus) watchFocus(focus, distance, focal)
            val numbers = JSONObject()
                .put("zoom", zoom)
                .put("focalMm", focal)
                .put("lens", if (Build.VERSION.SDK_INT >= 29) result.get(CaptureResult.LOGICAL_MULTI_CAMERA_ACTIVE_PHYSICAL_ID) else null)
                .put("exposureNs", result.get(CaptureResult.SENSOR_EXPOSURE_TIME))
                .put("iso", result.get(CaptureResult.SENSOR_SENSITIVITY))
                .put("focusDiopters", distance)
                .put("focusState", focus)
                .put("lightState", light)
                .put("zoomRegion", region?.flattenToString())
            synchronized(byTime) { byTime[time] = numbers }
        }

        private fun watchFocus(state: Int?, distance: Double?, focal: Double?) {
            val isFocused = when (state) {
                CameraMetadata.CONTROL_AF_STATE_PASSIVE_FOCUSED, CameraMetadata.CONTROL_AF_STATE_FOCUSED_LOCKED -> true
                CameraMetadata.CONTROL_AF_STATE_PASSIVE_UNFOCUSED, CameraMetadata.CONTROL_AF_STATE_NOT_FOCUSED_LOCKED -> false
                else -> null
            }
            // Com outra lente em uso, o limite informado não é o dela: vale só o estado do foco.
            val isOther = focal != null && lens.focalMm != null && abs(focal - lens.focalMm!!) > 0.1
            val isNear = isOther || distance == null || distance >= NEAR * lens.nearestDiopters!!
            val before = tooClose.isOn
            val now = tooClose.see(isFocused, isNear, SystemClock.elapsedRealtime())
            if (now != before) activity.runOnUiThread { onTooClose(now) }
        }

        fun of(time: Long): Numbers = { synchronized(byTime) { byTime[time] } }
    }

    /** Abre a câmera e devolve o que o aparelho oferece. */
    fun open(): JSONObject {
        provider = ProcessCameraProvider.getInstance(activity).get(20, TimeUnit.SECONDS)
        check(provider.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)) { "este aparelho não tem câmera traseira" }
        bindLive()
        val info = Camera2CameraInfo.from(camera!!.cameraInfo)
        val nearest = info.getCameraCharacteristic(CameraCharacteristics.LENS_INFO_MINIMUM_FOCUS_DISTANCE)?.toDouble()
        val calibration = info.getCameraCharacteristic(CameraCharacteristics.LENS_INFO_FOCUS_DISTANCE_CALIBRATION)
        val focal = info.getCameraCharacteristic(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)?.firstOrNull()?.toDouble()
        val sensorSize = info.getCameraCharacteristic(CameraCharacteristics.SENSOR_INFO_PHYSICAL_SIZE)?.let { maxOf(it.width, it.height).toDouble() }
        lens = Lens(nearest, calibration != null && calibration != CameraMetadata.LENS_INFO_FOCUS_DISTANCE_CALIBRATION_UNCALIBRATED, focal, sensorSize)
        var most = 1.0
        onScreen { most = camera!!.cameraInfo.zoomState.value?.maxZoomRatio?.toDouble() ?: 1.0 }
        zooms = Lens.choices(most)
        val start = if (chosen == null) lens.startZoom(zooms) else zooms.last { it <= maxOf(chosen, 1.0) }
        zoom = Zoom(start, isChosen = chosen != null)
        onScreen(::applyZoom)
        val map = info.getCameraCharacteristic(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
        fun sizes(format: Int) = JSONArray(map?.getOutputSizes(format).orEmpty().map(Size::toString))
        return JSONObject()
            .put("level", info.getCameraCharacteristic(CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL))
            .put("orientation", info.getCameraCharacteristic(CameraCharacteristics.SENSOR_ORIENTATION))
            .put("nearestFocusDiopters", nearest)
            .put("focusCalibration", calibration)
            .put("focalMm", focal)
            .put("sensorMm", sensorSize)
            .put("maxZoom", most)
            .put("startZoom", lens.startZoom(zooms))
            .put("lenses", if (Build.VERSION.SDK_INT >= 28) JSONArray(activity.getSystemService(CameraManager::class.java).getCameraCharacteristics(info.cameraId).physicalCameraIds) else null)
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
        val zoom = zoom
        times.put("zoomReady", timed("zoomMs", ::awaitZoom))
        var photoError: String? = null
        val live: List<Frame>
        val photo: Photo?
        try {
            live = timed("liveMs") { grab(recipe.liveFrames, recipe.liveEveryMs) }
            photo = try {
                timed("photoMs", ::takePhoto).also { hasPhotoFailed = false }
            } catch (e: Throwable) {
                // Uma falha pode ser passageira: a pessoa tenta de novo. Na segunda seguida, vale o que o aparelho deu.
                if (this.photo != null && !hasPhotoFailed) {
                    hasPhotoFailed = true
                    throw e
                }
                photoError = e.message ?: e.toString()
                null
            }
        } catch (e: Throwable) {
            // Câmera que travou não destrava sozinha: o próximo Capturar a religa.
            isLive = false
            throw e
        }
        // Daqui em diante o principal já existe: nada que falhe joga fora os quadros e a foto.
        var highError: String? = null
        // Sem quadros grandes na receita, a câmera nem troca de arranjo.
        val high = if (recipe.highFrames == 0) emptyList() else try {
            timed("bindHighMs") { bindHigh() }
            times.put("highZoomReady", timed("highZoomMs", ::awaitZoom))
            times.put("settled", timed("settleMs", ::settle))
            timed("highMs") { grab(recipe.highFrames, HIGH_EVERY_MS) }
        } catch (e: Throwable) {
            highError = e.message ?: e.toString()
            emptyList()
        }
        wanted = null
        touched = null
        val shot = Shot(live, photo, high, photoError, highError, zoom, times)
        if (photo == null) isLive = false
        if (isLive) return shot
        runCatching { timed("bindLiveMs") { bindLive() } }.onFailure { times.put("bindLiveError", it.message ?: it.toString()) }
        return shot
    }

    /** Na thread da tela. A escolha passa a ser da pessoa. */
    fun setZoom(ratio: Double) {
        zoom = Zoom(ratio, isChosen = true)
        applyZoom()
    }

    private fun applyZoom() {
        camera?.cameraControl?.setZoomRatio(zoom.ratio.toFloat())
    }

    /** Espera os quadros virem com o zoom pedido. Cada arranjo novo começa em 1x. */
    private fun awaitZoom(): Boolean {
        val current = sensor
        val start = SystemClock.elapsedRealtime()
        var isRepeated = false
        while (true) {
            if (current.zoom?.let { abs(it - zoom.ratio) < 0.1 } == true) return true
            val passed = SystemClock.elapsedRealtime() - start
            // O aparelho que não diz o zoom não faz esperar o prazo todo.
            if (passed > ZOOM_MS || (current.isAwake && current.zoom == null && passed > ZOOM_MS / 4)) return false
            // Pedido feito com a câmera ainda abrindo pode se perder.
            if (!isRepeated && passed > ZOOM_MS / 2) {
                isRepeated = true
                onScreen(::applyZoom)
            }
            Thread.sleep(20)
        }
    }

    /** Na thread da tela. */
    fun focus(x: Float, y: Float) {
        touched = view.meteringPointFactory.createPoint(x, y).also(::focusOn)
    }

    /** Quem tem foco fixo não recebe pedido de foco. */
    private fun focusOn(point: MeteringPoint) {
        val action = FocusMeteringAction.Builder(point).build()
        camera?.takeIf { it.cameraInfo.isFocusMeteringSupported(action) }?.cameraControl?.startFocusAndMetering(action)
    }

    /** Na thread da tela. */
    fun release() {
        wanted = null
        everyFrame = null
        if (::provider.isInitialized) provider.unbindAll()
        frames.shutdown()
    }

    private fun bindLive() {
        try {
            bind(LIVE, ::photoOutput)
        } catch (e: IllegalArgumentException) {
            // Há aparelho que não dá a foto junto dos quadros. Ficam os quadros, e o registro diz.
            bind(LIVE) { null }
        }
        isLive = true
    }

    private fun photoOutput(numbers: Sensor) =
        ImageCapture.Builder()
            // Sem isto, a foto não traz o zoom nem a lente com que saiu.
            .also { Camera2Interop.Extender(it).setSessionCaptureCallback(numbers) }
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

    private fun bind(size: Size, makePhoto: (Sensor) -> ImageCapture?) = onScreen {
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
        val capture = makePhoto(numbers)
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
        numbers.fullWidth = Camera2CameraInfo.from(camera!!.cameraInfo).getCameraCharacteristic(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE)?.width() ?: 0
        applyZoom()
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
        val capture = checkNotNull(photo) { "este aparelho não dá a foto junto dos quadros" }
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
        const val ZOOM_MS = 2_000L

        /** A partir de que parte do limite da lente ela está no fim do curso. */
        const val NEAR = 0.9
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
