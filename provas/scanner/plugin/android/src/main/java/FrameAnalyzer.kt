package com.neves.cardscanner

import android.os.SystemClock
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import app.tauri.plugin.JSObject
import org.opencv.core.Core
import org.opencv.core.CvType
import org.opencv.core.Mat

/** Um quadro por vez, na thread do executor: devolve texto e medidas. */
internal class FrameAnalyzer(
    private val reader: CardReader,
    private val emit: (JSObject) -> Unit,
) : ImageAnalysis.Analyzer {
    private var sequence = 0

    override fun analyze(image: ImageProxy) {
        val start = SystemClock.elapsedRealtimeNanos()
        val captured = captureTime(image.imageInfo.timestamp, start)
        val gray = image.use(::uprightGray)
        val copied = SystemClock.elapsedRealtimeNanos()
        val out = reader.read(gray)
        gray.release()
        val end = SystemClock.elapsedRealtimeNanos()
        out.put("seq", sequence++)
        out.put("copyMs", (copied - start) / 1e6)
        out.put("totalMs", (end - start) / 1e6)
        out.put("endMs", end / 1e6)
        // Idade do quadro ao sair daqui: a página usa para saber se foi visto depois do toque.
        out.put("ageMs", (end - captured) / 1e6)
        emit(out)
    }

    /** O plano Y do YUV já é a imagem em cinza; falta só pôr em pé. */
    private fun uprightGray(image: ImageProxy): Mat {
        val y = image.planes[0]
        val frame = Mat(image.height, image.width, CvType.CV_8UC1, y.buffer, y.rowStride.toLong())
        val upright = Mat()
        when (image.imageInfo.rotationDegrees) {
            90 -> Core.rotate(frame, upright, Core.ROTATE_90_CLOCKWISE)
            180 -> Core.rotate(frame, upright, Core.ROTATE_180)
            270 -> Core.rotate(frame, upright, Core.ROTATE_90_COUNTERCLOCKWISE)
            else -> frame.copyTo(upright)
        }
        frame.release()
        return upright
    }

    /**
     * A hora do quadro vem num de dois relógios, conforme o aparelho. Vale o que der uma
     * idade possível; sem nenhum, conta a partir da chegada.
     */
    private fun captureTime(timestamp: Long, now: Long): Long {
        val ages = listOf(now - timestamp, System.nanoTime() - timestamp)
        return now - (ages.filter { it in 0..2_000_000_000L }.minOrNull() ?: 0L)
    }
}
