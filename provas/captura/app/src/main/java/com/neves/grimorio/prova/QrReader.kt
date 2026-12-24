package com.neves.grimorio.prova

import androidx.camera.core.ImageProxy
import org.opencv.android.OpenCVLoader
import org.opencv.core.CvType
import org.opencv.core.Mat
import org.opencv.objdetect.QRCodeDetector

/** Lê o QR da tela do computador nos quadros da câmera, com o OpenCV que já está no aplicativo. */
class QrReader {
    private val detector: QRCodeDetector

    init {
        check(OpenCVLoader.initLocal()) { "o OpenCV não carregou" }
        detector = QRCodeDetector()
    }

    /** O texto do QR deste quadro, ou nada. */
    fun read(image: ImageProxy): String? {
        val plane = image.planes[0]
        val row = ByteArray(image.width)
        val gray = Mat(image.height, image.width, CvType.CV_8UC1)
        try {
            for (y in 0 until image.height) {
                plane.buffer.position(y * plane.rowStride)
                plane.buffer.get(row)
                gray.put(y, 0, row)
            }
            // Um quadro tremido pode fazer o OpenCV falhar: o próximo serve.
            return runCatching { detector.detectAndDecode(gray) }.getOrNull()?.takeIf { it.isNotEmpty() }
        } finally {
            gray.release()
        }
    }
}
