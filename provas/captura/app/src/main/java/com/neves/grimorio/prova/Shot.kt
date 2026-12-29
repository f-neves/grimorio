package com.neves.grimorio.prova

import android.graphics.Bitmap
import android.graphics.BitmapRegionDecoder
import android.graphics.ImageFormat
import android.graphics.Rect
import android.graphics.YuvImage
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/** Um quadro da análise, em NV21, do jeito que a câmera entregou (sem girar). */
class Frame(val nv21: ByteArray, val width: Int, val height: Int, val rotation: Int, val atMs: Long, val sensor: Numbers)

/** Os números do sensor podem chegar depois da imagem: são lidos só na hora de escrever o registro. */
typealias Numbers = () -> JSONObject?

class Photo(val jpeg: ByteArray, val width: Int, val height: Int, val rotation: Int, val atMs: Long, val sensor: Numbers)

/** O que saiu de um toque em Capturar, ainda na memória. O que o aparelho não deu vem vazio, com o motivo. */
class Shot(
    val live: List<Frame>,
    val photo: Photo?,
    val high: List<Frame>,
    val photoError: String?,
    val highError: String?,
    val zoom: Zoom,
    val times: JSONObject,
)

/**
 * O que fazer quando a foto não sai. Uma falha pode ser passageira: a pessoa tenta de novo. Na
 * segunda seguida, ou se o aparelho nem oferece a foto, vale o que ele deu, e o motivo fica anotado.
 */
class PhotoLuck {
    var error: String? = null
        private set
    private var hasFailed = false

    fun <T : Any> take(isOffered: Boolean, shoot: () -> T): T? {
        error = null
        return try {
            shoot().also { hasFailed = false }
        } catch (e: Throwable) {
            if (isOffered && !hasFailed) {
                hasFailed = true
                throw e
            }
            error = e.message ?: e.toString()
            null
        }
    }
}

/** O aparelho não deu a foto: no lugar dela vai o quadro ao vivo mais nítido, com outro nome de tipo. */
fun writeStandIn(folder: File, files: JSONArray) {
    val best = (0 until files.length()).map(files::getJSONObject).filter { it.getString("kind") == "live" }.maxBy { it.getDouble("sharpness") }
    val file = File(folder, "foto.jpg")
    file.writeSynced { out -> File(folder, best.getString("name")).inputStream().use { it.copyTo(out) } }
    files.put(JSONObject(best.toString()).put("name", file.name).put("kind", "live-as-photo").put("bytes", file.length()))
}

/** A moldura da tela. O recorte é por ela, e não pelo contorno da carta, para não favorecer um caminho. */
object Guide {
    const val HEIGHT = 0.80
    private const val RATIO = 63.0 / 88.0

    /** Com mais do que isto, o recorte seria a imagem inteira. */
    private const val MARGIN = 0.08

    /** Largura da moldura, em fração da largura da imagem em pé. */
    fun width(uprightWidth: Int, uprightHeight: Int) = HEIGHT * uprightHeight * RATIO / uprightWidth

    /** A moldura com a margem, nas medidas da imagem deitada como veio. Ela é centrada: só os lados trocam. */
    fun crop(width: Int, height: Int, rotation: Int): Rect {
        val turned = rotation % 180 != 0
        val uprightWidth = if (turned) height else width
        val uprightHeight = if (turned) width else height
        val tall = (HEIGHT * (1 + 2 * MARGIN)).coerceAtMost(1.0) * uprightHeight
        val wide = (width(uprightWidth, uprightHeight) * (1 + 2 * MARGIN)).coerceAtMost(1.0) * uprightWidth
        val w = if (turned) tall else wide
        val h = if (turned) wide else tall
        // Em pares, porque a cor vem a cada dois pontos.
        val left = ((width - w) / 2).toInt() and 1.inv()
        val top = ((height - h) / 2).toInt() and 1.inv()
        return Rect(left, top, width - left, height - top)
    }
}

/** Escreve um toque na pasta e devolve o registro dele. */
class ShotWriter(private val recipe: Recipe) {
    private val files = JSONArray()

    fun write(folder: File, spot: Spot, pile: Pile, condition: Condition, shot: Shot): JSONObject {
        val start = System.nanoTime()
        val raw = recipe.rawEvery > 0 && spot.card % recipe.rawEvery == 1
        shot.live.forEachIndexed { at, frame -> writeFrame(folder, "ao-vivo-${at + 1}", "live", frame, crops = false, raw = raw && at == 0) }
        shot.high.forEachIndexed { at, frame -> writeFrame(folder, "alta-${at + 1}", "high", frame, crops = recipe.crops, raw = raw && at == 0) }
        if (shot.photo != null) writePhoto(folder, shot.photo) else writeStandIn(folder, files)
        shot.times.put("writeMs", (System.nanoTime() - start) / 1_000_000)
        return JSONObject()
            .put("card", spot.card)
            .put("position", spot.position)
            .put("idea", spot.idea)
            .put("zoom", shot.zoom.ratio)
            .put("zoomBy", if (shot.zoom.isChosen) "pessoa" else "aplicativo")
            .put("pile", pile.key)
            .put("condition", condition.key)
            .put("recipe", recipe.key)
            .put("at", System.currentTimeMillis())
            .put("guideHeight", Guide.HEIGHT)
            .put("times", shot.times)
            .put("photoError", shot.photoError ?: JSONObject.NULL)
            .put("highError", shot.highError ?: JSONObject.NULL)
            .put("files", files)
    }

    private fun writeFrame(folder: File, name: String, kind: String, frame: Frame, crops: Boolean, raw: Boolean) {
        val guide = Guide.crop(frame.width, frame.height, frame.rotation)
        val rect = if (crops) guide else Rect(0, 0, frame.width, frame.height)
        val file = File(folder, "$name.jpg")
        file.writeSynced {
            val image = YuvImage(frame.nv21, ImageFormat.NV21, frame.width, frame.height, null)
            check(image.compressToJpeg(rect, QUALITY, it)) { "o quadro não virou JPEG" }
        }
        // A nitidez é sempre a de dentro da moldura, com ou sem recorte: assim os quadros se comparam.
        note(file, kind, frame.width, frame.height, rect, frame.rotation, frame.atMs, frame.sensor)
            .put("sharpness", sharpness(frame.nv21, frame.width, guide))
        if (raw) {
            val whole = File(folder, "$name.nv21")
            whole.writeSynced { it.write(frame.nv21) }
            note(whole, "$kind-raw", frame.width, frame.height, Rect(0, 0, frame.width, frame.height), frame.rotation, frame.atMs, frame.sensor)
        }
    }

    private fun writePhoto(folder: File, photo: Photo) {
        val file = File(folder, "foto.jpg")
        val rect = if (recipe.crops) Guide.crop(photo.width, photo.height, photo.rotation) else Rect(0, 0, photo.width, photo.height)
        if (recipe.crops) {
            // O recorte passa por um segundo JPEG, de qualidade 95. A versão completa guarda o original.
            @Suppress("DEPRECATION")
            val decoder = checkNotNull(BitmapRegionDecoder.newInstance(photo.jpeg, 0, photo.jpeg.size, false)) { "a foto não abriu" }
            val part = decoder.decodeRegion(rect, null)
            decoder.recycle()
            file.writeSynced { check(part.compress(Bitmap.CompressFormat.JPEG, QUALITY, it)) { "a foto não virou JPEG" } }
            part.recycle()
        } else {
            file.writeSynced { it.write(photo.jpeg) }
        }
        note(file, "photo", photo.width, photo.height, rect, photo.rotation, photo.atMs, photo.sensor)
    }

    private fun note(file: File, kind: String, width: Int, height: Int, rect: Rect, rotation: Int, atMs: Long, sensor: Numbers): JSONObject {
        val entry = JSONObject()
            .put("name", file.name)
            .put("kind", kind)
            .put("sourceWidth", width)
            .put("sourceHeight", height)
            .put("crop", JSONArray(listOf(rect.left, rect.top, rect.right, rect.bottom)))
            .put("rotation", rotation)
            .put("atMs", atMs)
            .put("bytes", file.length())
            .put("sensor", sensor() ?: JSONObject.NULL)
        files.put(entry)
        return entry
    }

    private companion object {
        const val QUALITY = 95

        /** Variância do Laplaciano no cinza: quanto maior, mais nítido. */
        fun sharpness(gray: ByteArray, stride: Int, rect: Rect): Double {
            var sum = 0.0
            var squares = 0.0
            var count = 0L
            for (y in rect.top + 1 until rect.bottom - 1) {
                val row = y * stride
                for (x in rect.left + 1 until rect.right - 1) {
                    val at = row + x
                    val value = (gray[at - 1].toInt() and 255) + (gray[at + 1].toInt() and 255) +
                        (gray[at - stride].toInt() and 255) + (gray[at + stride].toInt() and 255) -
                        4 * (gray[at].toInt() and 255)
                    sum += value
                    squares += value * value.toDouble()
                    count++
                }
            }
            val mean = sum / count
            return squares / count - mean * mean
        }
    }
}
