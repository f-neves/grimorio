package com.neves.grimorio.dev

/** A lente de trás, como o aparelho a descreve. O que ele não diz fica nulo. */
class Lens(
  private val nearestDiopters: Double?,
  private val isCalibrated: Boolean,
  private val focalMm: Double?,
  private val sensorMm: Double?,
) {
  /**
   * O menor zoom em que a carta enche a moldura sem ficar perto demais para a lente. Sem medida em
   * que se confie, é 1x.
   */
  fun startZoom(max: Double): Double {
    val nearest = nearestDiopters ?: return 1.0
    val focal = focalMm ?: return 1.0
    val sensor = sensorMm ?: return 1.0
    // Com foco fixo o limite é zero.
    if (!isCalibrated || nearest <= 0 || focal <= 0 || sensor <= 0) return 1.0
    // A que distância a carta ocupa a moldura, em dioptrias (1 sobre metros), sem zoom.
    val needed = GUIDE * sensor / (CARD_M * focal)
    val choices = CHOICES.filter { it <= max + 0.01 }
    return choices.firstOrNull { needed / it <= nearest } ?: choices.lastOrNull() ?: 1.0
  }

  private companion object {
    const val CARD_M = 0.088

    /** Quanto da altura do quadro a moldura da tela ocupa. */
    const val GUIDE = 0.82
    val CHOICES = listOf(1.0, 2.0, 3.0)
  }
}