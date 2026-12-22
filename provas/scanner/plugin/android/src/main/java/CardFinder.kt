package com.neves.cardscanner

import org.opencv.core.Core
import org.opencv.core.Mat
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

    // Faixa do nome em fração da carta, com folga para um contorno impreciso.
    private const val NAME_X = 0.03
    private const val NAME_Y = 0.02
    private const val NAME_W = 0.76
    private const val NAME_H = 0.095
    private const val STRIP_W = 960
    private const val STRIP_H = 168

    /** Cantos na ordem topo-esquerda, topo-direita, base-direita, base-esquerda. */
    fun findCard(gray: Mat): List<Point>? {
        val scale = min(1.0, SEARCH_SIDE / max(gray.cols(), gray.rows()))
        val small = Mat()
        Imgproc.resize(gray, small, Size(), scale, scale, Imgproc.INTER_AREA)
        Imgproc.GaussianBlur(small, small, Size(5.0, 5.0), 0.0)
        val quad = largestCard(small, edges = true) ?: largestCard(small, edges = false)
        small.release()
        return quad?.map { Point(it.x / scale, it.y / scale) }
    }

    /**
     * Procura pelas bordas (Canny) e, só se não achar, pelo limiar adaptativo: a
     * borda preta some numa mesa escura, mas o miolo claro da carta aparece.
     */
    private fun largestCard(small: Mat, edges: Boolean): List<Point>? {
        val bin = Mat()
        if (edges) {
            Imgproc.Canny(small, bin, 40.0, 120.0)
            Imgproc.dilate(bin, bin, rect(3.0))
        } else {
            Imgproc.adaptiveThreshold(small, bin, 255.0, Imgproc.ADAPTIVE_THRESH_MEAN_C, Imgproc.THRESH_BINARY, 37, -5.0)
            Imgproc.morphologyEx(bin, bin, Imgproc.MORPH_CLOSE, rect(7.0))
        }
        val contours = ArrayList<MatOfPoint>()
        val hierarchy = Mat()
        Imgproc.findContours(bin, contours, hierarchy, Imgproc.RETR_EXTERNAL, Imgproc.CHAIN_APPROX_SIMPLE)
        val minArea = small.total() * 0.06
        var best: List<Point>? = null
        var bestArea = minArea
        for (contour in contours) {
            val curve = MatOfPoint2f(*contour.toArray())
            val box = Imgproc.minAreaRect(curve)
            if (box.size.area() > bestArea) {
                val approx = MatOfPoint2f()
                Imgproc.approxPolyDP(curve, approx, 0.02 * Imgproc.arcLength(curve, true), true)
                val corners = if (approx.total() == 4L) approx.toArray() else Array(4) { Point() }.also(box::points)
                approx.release()
                val quad = upright(corners.toList())
                val area = polygonArea(quad)
                val ratio = dist(quad[0], quad[1]) / max(1.0, dist(quad[0], quad[3]))
                if (area > bestArea && abs(ratio - CARD_RATIO) <= 0.12) {
                    best = quad
                    bestArea = area
                }
            }
            curve.release()
            contour.release()
        }
        hierarchy.release()
        bin.release()
        return best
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

    private fun rect(side: Double) = Imgproc.getStructuringElement(Imgproc.MORPH_RECT, Size(side, side))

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
