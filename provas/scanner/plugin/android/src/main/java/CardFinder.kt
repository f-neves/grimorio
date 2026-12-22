package com.neves.cardscanner

import org.opencv.core.Core
import org.opencv.core.Mat
import org.opencv.core.MatOfInt
import org.opencv.core.MatOfPoint
import org.opencv.core.MatOfPoint2f
import org.opencv.core.Point
import org.opencv.core.Size
import org.opencv.imgproc.Imgproc
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min

/** Acha a carta e recorta a faixa do nome, tudo em cinza. */
internal object CardFinder {
    private const val CARD_RATIO = 63.0 / 88.0
    private const val SEARCH_SIDE = 640.0
    private const val MIN_AREA = 0.06
    private const val MAX_RATIO_ERROR = 0.09

    // Faixa do nome em fração da carta, com folga para um contorno impreciso.
    private const val NAME_X = 0.03
    private const val NAME_Y = -0.005
    private const val NAME_W = 0.80
    private const val NAME_H = 0.13
    private const val STRIP_W = 1010
    private const val STRIP_H = 229

    /**
     * Cantos na ordem topo-esquerda, topo-direita, base-direita, base-esquerda.
     *
     * Três versões em preto e branco dão candidatos, porque nenhuma serve sozinha: a
     * borda preta some numa mesa escura. Vale o contorno grande com cara de carta. Pode
     * ser a borda de fora ou o miolo; a faixa do nome tem folga para os dois casos.
     */
    fun findCard(gray: Mat): List<Point>? {
        val scale = min(1.0, SEARCH_SIDE / max(gray.cols(), gray.rows()))
        val small = Mat()
        Imgproc.resize(gray, small, Size(), scale, scale, Imgproc.INTER_AREA)
        Imgproc.GaussianBlur(small, small, Size(5.0, 5.0), 0.0)
        val best = binaries(small).mapNotNull { bin -> bestCandidate(bin).also { bin.release() } }.maxByOrNull { it.score }
        small.release()
        return best?.quad?.map { Point(it.x / scale, it.y / scale) }
    }

    private class Candidate(val quad: List<Point>, val score: Double)

    private fun binaries(small: Mat): Sequence<Mat> = sequence {
        yield(Mat().also {
            Imgproc.Canny(small, it, 40.0, 120.0)
            Imgproc.dilate(it, it, square(3.0))
        })
        yield(Mat().also { Imgproc.threshold(small, it, 0.0, 255.0, Imgproc.THRESH_OTSU) })
        yield(Mat().also {
            Imgproc.adaptiveThreshold(small, it, 255.0, Imgproc.ADAPTIVE_THRESH_MEAN_C, Imgproc.THRESH_BINARY, 37, -5.0)
            Imgproc.morphologyEx(it, it, Imgproc.MORPH_CLOSE, square(7.0))
        })
    }

    private fun bestCandidate(bin: Mat): Candidate? {
        val contours = ArrayList<MatOfPoint>()
        val hierarchy = Mat()
        // Lista inteira: a carta pode estar dentro do contorno da mesa.
        Imgproc.findContours(bin, contours, hierarchy, Imgproc.RETR_LIST, Imgproc.CHAIN_APPROX_SIMPLE)
        hierarchy.release()
        val best = contours.mapNotNull { score(it, bin.cols(), bin.rows()) }.maxByOrNull { it.score }
        contours.forEach(Mat::release)
        return best
    }

    private fun score(contour: MatOfPoint, cols: Int, rows: Int): Candidate? {
        val minArea = MIN_AREA * cols * rows
        val box = Imgproc.boundingRect(contour)
        val cut = box.x <= 1 || box.y <= 1 || box.x + box.width >= cols - 1 || box.y + box.height >= rows - 1
        if (cut || box.area() < minArea) return null

        val points = contour.toArray()
        val indexes = MatOfInt()
        Imgproc.convexHull(contour, indexes)
        val hull = MatOfPoint2f(*indexes.toArray().map { points[it] }.toTypedArray())
        val approx = MatOfPoint2f()
        Imgproc.approxPolyDP(hull, approx, 0.02 * Imgproc.arcLength(hull, true), true)
        val corners = if (approx.total() == 4L) approx.toArray() else Array(4) { Point() }.also { Imgproc.minAreaRect(hull).points(it) }
        val hullArea = Imgproc.contourArea(hull)
        indexes.release()
        hull.release()
        approx.release()

        val quad = upright(corners.toList())
        val area = polygonArea(quad)
        if (area < minArea) return null
        val ratioError = abs(dist(quad[0], quad[1]) / dist(quad[0], quad[3]) - CARD_RATIO)
        val fill = hullArea / area
        if (ratioError > MAX_RATIO_ERROR || fill !in 0.88..1.1) return null
        // A área manda; proporção e preenchimento desempatam contornos parecidos.
        val fillError = max(0.0, 1.04 - fill)
        return Candidate(quad, area * (1 - 0.4 * ratioError / MAX_RATIO_ERROR) * (1 - 2 * fillError))
    }

    /** Endireita só a faixa do nome, já ampliada e com o contraste corrigido. */
    fun nameStrip(gray: Mat, quad: List<Point>): Mat {
        // Leva a carta a um plano em que a faixa do nome ocupa STRIP_W x STRIP_H.
        val w = STRIP_W / NAME_W
        val h = STRIP_H / NAME_H
        val x = -NAME_X * w
        val y = -NAME_Y * h
        val src = MatOfPoint2f(*quad.toTypedArray())
        val dst = MatOfPoint2f(Point(x, y), Point(x + w, y), Point(x + w, y + h), Point(x, y + h))
        val transform = Imgproc.getPerspectiveTransform(src, dst)
        val strip = Mat()
        Imgproc.warpPerspective(gray, strip, transform, Size(STRIP_W.toDouble(), STRIP_H.toDouble()), Imgproc.INTER_CUBIC, Core.BORDER_REPLICATE)
        Imgproc.createCLAHE(1.5, Size(8.0, 2.0)).apply(strip, strip)
        src.release()
        dst.release()
        transform.release()
        return strip
    }

    private fun square(side: Double) = Imgproc.getStructuringElement(Imgproc.MORPH_RECT, Size(side, side))

    private fun dist(a: Point, b: Point) = hypot(a.x - b.x, a.y - b.y)

    /** Ordena os cantos e, com a carta deitada, gira para o lado maior virar a altura. */
    private fun upright(p: List<Point>): List<Point> {
        val tl = p.minBy { it.x + it.y }
        val br = p.maxBy { it.x + it.y }
        val tr = p.minBy { it.y - it.x }
        val bl = p.maxBy { it.y - it.x }
        return if (dist(tl, tr) > dist(tl, bl)) listOf(bl, tl, tr, br) else listOf(tl, tr, br, bl)
    }

    fun polygonArea(p: List<Point>): Double =
        abs(p.indices.sumOf { i -> p[i].x * p[(i + 1) % p.size].y - p[(i + 1) % p.size].x * p[i].y }) / 2
}
