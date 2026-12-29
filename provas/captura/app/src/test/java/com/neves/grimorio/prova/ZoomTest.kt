package com.neves.grimorio.prova

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ZoomTest {
    private fun lens(limit: Double?, isCalibrated: Boolean = true, focal: Double? = 5.4, sensor: Double? = 7.0) = Lens(limit, isCalibrated, focal, sensor)

    @Test
    fun `so aparecem os zooms que o aparelho alcanca`() {
        assertEquals(listOf(1.0), Lens.choices(1.0))
        assertEquals(listOf(1.0), Lens.choices(1.9))
        assertEquals(listOf(1.0, 2.0), Lens.choices(2.0))
        assertEquals(listOf(1.0, 2.0, 3.0), Lens.choices(30.0))
    }

    @Test
    fun `comeca no menor zoom que foca`() {
        // Com esta lente a carta enche a moldura a 11,8 dioptrias.
        val all = Lens.CHOICES
        assertEquals(1.0, lens(12.5).startZoom(all), 0.0)
        assertEquals(2.0, lens(10.0).startZoom(all), 0.0)
        assertEquals(3.0, lens(5.0).startZoom(all), 0.0)
        assertEquals(3.0, lens(1.0).startZoom(all), 0.0)
        assertEquals(1.0, lens(10.0).startZoom(listOf(1.0)), 0.0)
    }

    @Test
    fun `sem medida em que se confie comeca em 1x`() {
        val all = Lens.CHOICES
        for (one in listOf(lens(null), lens(0.0), lens(10.0, isCalibrated = false), lens(10.0, focal = null), lens(10.0, sensor = null), lens(10.0, focal = 0.0))) {
            assertEquals(1.0, one.startZoom(all), 0.0)
        }
        assertFalse(lens(0.0).hasFocus || lens(null).hasFocus)
        assertTrue(lens(10.0, isCalibrated = false).hasFocus)
    }

    @Test
    fun `aviso de perto demais nao pisca`() {
        val alarm = TooClose()
        assertFalse(alarm.see(false, true, 0))
        assertFalse(alarm.see(false, true, 900))
        // O foco voltou por um quadro: a conta recomeça.
        assertFalse(alarm.see(true, true, 950))
        assertFalse(alarm.see(false, true, 1_000))
        assertFalse(alarm.see(null, true, 1_900))
        assertTrue(alarm.see(false, true, 2_000))
        // Um quadro só com foco não o tira, nem a câmera procurando, nem a lente sair do limite sem achar foco.
        assertTrue(alarm.see(true, true, 2_100))
        assertTrue(alarm.see(false, true, 2_200))
        assertTrue(alarm.see(null, false, 5_000))
        assertTrue(alarm.see(false, false, 9_000))
        assertTrue(alarm.see(true, false, 9_100))
        assertFalse(alarm.see(true, false, 9_500))
    }

    @Test
    fun `sem foco longe do limite nao pede para afastar`() {
        val alarm = TooClose()
        for (at in 0L..10_000L step 100) assertFalse(alarm.see(false, false, at))
    }
}
