package com.neves.grimorio.dev

import org.junit.Assert.assertEquals
import org.junit.Test

class FocusTest {
  private val focus = Focus()

  /** Um quadro a cada 100 ms. */
  private fun see(vararg states: Int?) = states.forEachIndexed { at, state -> focus.see(state, at * 100L) }

  @Test
  fun theFirstSearchIsNotALoss() {
    see(1, 1, 2, 2)
    assertEquals(Focus.Count(4, 2, 0, listOf()), focus.count())
  }

  @Test
  fun eachLossCountsOnceAndItsReturnIsTimed() {
    see(2, 1, 6, 1, 2, 1, 2)
    assertEquals(Focus.Count(7, 3, 2, listOf(100L, 300L)), focus.count())
  }

  @Test
  fun aLossWithoutReturnHasNoTime() {
    see(4, 5, 5)
    assertEquals(Focus.Count(3, 1, 1, listOf()), focus.count())
  }

  @Test
  fun aLensThatDoesNotSayIsNotCounted() {
    see(null, 0, null)
    assertEquals(Focus.Count(0, 0, 0, listOf()), focus.count())
  }
}
