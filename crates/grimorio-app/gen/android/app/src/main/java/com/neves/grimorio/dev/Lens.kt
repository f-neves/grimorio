package com.neves.grimorio.dev

import kotlin.math.abs
import kotlin.math.ceil

/** A lente de trás, como o aparelho a descreve. O que ele não diz fica nulo. */
class Lens(
  private val nearestDiopters: Double?,
  private val isCalibrated: Boolean,
  private val focalMm: Double?,
  private val sensorMm: Double?,
) {
  /**
   * O menor zoom em que a carta enche a moldura com folga para a lente focar. Sem medida em que se
   * confie, é 1x.
   */
  fun startZoom(max: Double): Double {
    val nearest = nearestDiopters ?: return 1.0
    val focal = focalMm ?: return 1.0
    val sensor = sensorMm ?: return 1.0
    // Com foco fixo o limite é zero.
    if (!isCalibrated || nearest <= 0 || focal <= 0 || sensor <= 0) return 1.0
    // A que distância a carta ocupa a moldura, em dioptrias (1 sobre metros), sem zoom.
    val needed = GUIDE * sensor / (CARD_M * focal)
    // De décimo em décimo, para cima. O que é décimo justo não sobe pelo erro da conta.
    val zoom = ceil(needed / (nearest * SLACK) * 10 - 1e-6) / 10
    return zoom.coerceIn(1.0, maxOf(1.0, minOf(max, MOST)))
  }

  companion object {
    private const val CARD_M = 0.088

    /** Quanto da altura do quadro a moldura da tela ocupa. */
    private const val GUIDE = 0.82

    /**
     * Que parte do alcance da lente se usa. No S21 FE, que foca até 10 dioptrias, as fotos entre 8 e 9
     * saíram desfocadas em 4 de cada 100, e as acima de 9, em 6.
     */
    private const val SLACK = 0.85

    /** Mais que isto só estica os mesmos pontos. */
    private const val MOST = 3.0
    private val WHOLE = listOf(1.0, 2.0, 3.0)

    /** Os zooms que se oferecem, do menor ao maior. */
    fun choices(start: Double, max: Double): List<Double> =
      (WHOLE.filter { it <= max + 0.01 && !isSame(it, start) } + start).sorted()

    /** O aparelho arredonda o zoom que se pede. */
    fun isSame(one: Double, other: Double) = abs(one - other) < 0.05
  }
}
