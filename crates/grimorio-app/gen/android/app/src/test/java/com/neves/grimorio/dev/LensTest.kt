package com.neves.grimorio.dev

import org.junit.Assert.assertEquals
import org.junit.Test

class LensTest {
  /** A do S21 FE: a carta que enche a moldura pede 12,4 dioptrias a 1x, e a lente vai a 10. */
  private fun lens(nearest: Double? = 10.0, isCalibrated: Boolean = true, focal: Double? = 5.4, sensor: Double? = 7.2) =
    Lens(nearest, isCalibrated, focal, sensor)

  private fun start(lens: Lens, max: Double = 8.0) = lens.startZoom(max)

  @Test
  fun theS21FeStartsWithRoomToFocus() = assertEquals(1.5, start(lens()), 1e-9)

  @Test
  fun aLensThatFocusesCloserNeedsNoZoom() = assertEquals(1.0, start(lens(nearest = 20.0)), 1e-9)

  @Test
  fun aWorseLensAsksForMore() {
    assertEquals(2.5, start(lens(nearest = 6.0)), 1e-9)
    // Dali em diante só se esticam os pontos.
    assertEquals(3.0, start(lens(nearest = 2.0)), 1e-9)
    assertEquals(2.0, start(lens(nearest = 6.0), max = 2.0), 1e-9)
    assertEquals(1.0, start(lens(), max = 0.5), 1e-9)
  }

  @Test
  fun whatCannotBeTrustedStaysAtOne() {
    val all = listOf(lens(nearest = 0.0), lens(nearest = null), lens(isCalibrated = false), lens(focal = null), lens(sensor = 0.0))
    for (lens in all) assertEquals(1.0, start(lens), 1e-9)
  }

  @Test
  fun theChoicesHaveTheStartOnce() {
    assertEquals(listOf(1.0, 1.5, 2.0, 3.0), Lens.choices(1.5, 8.0))
    assertEquals(listOf(1.0, 2.0, 3.0), Lens.choices(2.0, 8.0))
    assertEquals(listOf(1.0, 1.4), Lens.choices(1.4, 1.8))
    assertEquals(listOf(1.0), Lens.choices(1.0, 1.0))
  }
}
