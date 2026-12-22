package com.neves.cardscanner

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.os.SystemClock
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import com.google.android.gms.tasks.Tasks
import com.google.mlkit.vision.common.InputImage
import com.google.mlkit.vision.text.Text
import com.google.mlkit.vision.text.TextRecognition
import com.google.mlkit.vision.text.latin.TextRecognizerOptions
import org.opencv.android.Utils
import org.opencv.core.Mat
import org.opencv.core.Point
import java.util.concurrent.TimeUnit

/** Uma leitura: contorno, texto da faixa do nome e o tempo de cada etapa. */
internal class CardReader(private val stripWidth: Int = STRIP_WIDTH) : AutoCloseable {
    private val recognizer = TextRecognition.getClient(TextRecognizerOptions.DEFAULT_OPTIONS)

    /** `gray` já em pé. Só o resultado sai daqui, nunca a imagem. */
    fun read(gray: Mat): JSObject {
        val start = SystemClock.elapsedRealtimeNanos()
        val quad = CardFinder.findCard(gray)
        val found = SystemClock.elapsedRealtimeNanos()
        val out = JSObject()
        out.put("width", gray.cols())
        out.put("height", gray.rows())
        out.put("findMs", ms(found - start))
        if (quad == null) return out

        out.put("quad", JSArray(quad.flatMap { listOf(it.x, it.y) }))
        out.put("area", CardFinder.polygonArea(quad) / gray.total())
        val strip = CardFinder.nameStrip(gray, quad, stripWidth)
        val bitmap = Bitmap.createBitmap(strip.cols(), strip.rows(), Bitmap.Config.ARGB_8888)
        Utils.matToBitmap(strip, bitmap)
        strip.release()
        val cropped = SystemClock.elapsedRealtimeNanos()
        out.put("cropMs", ms(cropped - found))
        try {
            out.put("name", nameOf(recognize(bitmap)))
        } catch (e: Exception) {
            out.put("ocrError", e.cause?.message ?: e.toString())
        }
        out.put("ocrMs", ms(SystemClock.elapsedRealtimeNanos() - cropped))
        return out
    }

    /** Lê uma imagem de teste até o modelo responder: mede o preparo, com ou sem download. */
    fun warmUp(limitMs: Long): JSObject {
        val bitmap = Bitmap.createBitmap(480, 96, Bitmap.Config.ARGB_8888)
        Canvas(bitmap).apply {
            drawColor(Color.WHITE)
            drawText("Grimorio", 24f, 68f, Paint(Paint.ANTI_ALIAS_FLAG).apply { textSize = 56f })
        }
        val start = SystemClock.elapsedRealtime()
        val out = JSObject()
        var attempts = 0
        while (true) {
            attempts++
            try {
                val attemptStart = SystemClock.elapsedRealtime()
                out.put("text", recognize(bitmap).text)
                out.put("lastAttemptMs", SystemClock.elapsedRealtime() - attemptStart)
                break
            } catch (e: Exception) {
                out.put("error", e.cause?.message ?: e.toString())
                if (e is InterruptedException || SystemClock.elapsedRealtime() - start > limitMs) break
                Thread.sleep(250)
            }
        }
        out.put("firstReadMs", SystemClock.elapsedRealtime() - start)
        out.put("attempts", attempts)
        return out
    }

    private fun recognize(bitmap: Bitmap): Text =
        Tasks.await(recognizer.process(InputImage.fromBitmap(bitmap, 0)), 10, TimeUnit.SECONDS)

    /** O nome é a linha mais longa da faixa; custo de mana e moldura viram linhas curtas. */
    private fun nameOf(text: Text): String? = text.textBlocks
        .flatMap { it.lines }
        .maxByOrNull { line -> line.text.count(Char::isLetter) }
        ?.text
        ?.trim()

    override fun close() = recognizer.close()

    private fun ms(nanos: Long) = nanos / 1e6

    companion object {
        /** Largura da faixa entregue ao leitor de texto: menor é mais rápido, até a letra ficar pequena. */
        const val STRIP_WIDTH = 1010
    }
}
