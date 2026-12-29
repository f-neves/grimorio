package com.neves.grimorio.prova

/** O zoom de uma foto, e se foi a pessoa que o escolheu ou o aplicativo. */
class Zoom(val ratio: Double, val isChosen: Boolean)

/** A lente de trás, como o aparelho a descreve. O que ele não diz fica nulo. */
class Lens(val nearestDiopters: Double?, val isCalibrated: Boolean, val focalMm: Double?, val sensorMm: Double?) {
    /** Com foco fixo o limite é zero. */
    val hasFocus get() = nearestDiopters != null && nearestDiopters > 0

    /**
     * O menor zoom em que a carta enche a moldura sem ficar perto demais para a lente. Sem medida em
     * que se confie, é o primeiro: quem avisa é o `TooClose`.
     */
    fun startZoom(choices: List<Double>): Double {
        val first = choices.first()
        if (!hasFocus || !isCalibrated || focalMm == null || sensorMm == null || focalMm <= 0 || sensorMm <= 0) return first
        // A que distância a carta ocupa a moldura, em dioptrias (1 sobre metros), sem zoom.
        val needed = Guide.HEIGHT * sensorMm / (CARD_M * focalMm)
        return choices.firstOrNull { needed / it <= nearestDiopters!! } ?: choices.last()
    }

    companion object {
        private const val CARD_M = 0.088
        val CHOICES = listOf(1.0, 2.0, 3.0)

        /** Os botões que este aparelho pode mostrar. O primeiro é sempre 1x. */
        fun choices(max: Double) = CHOICES.filter { it == 1.0 || it <= max + 0.01 }
    }
}

/**
 * Diz se a carta está perto demais para o foco. Só vale depois de um tempo sem foco com a lente no
 * limite, e só some depois de um tempo com foco: um aviso que pisca atrapalha.
 */
class TooClose {
    var isOn = false
        private set
    private var since: Long? = null

    /** `isFocused` é nulo enquanto a câmera ainda procura o foco: aí fica como estava. */
    fun see(isFocused: Boolean?, isNear: Boolean, atMs: Long): Boolean {
        val wanted = when {
            isFocused == null -> return isOn
            isFocused -> false
            // Sem foco e longe do limite: é outra coisa, e afastar não resolve. O aviso que já estava fica até o foco voltar.
            else -> isOn || isNear
        }
        if (wanted == isOn) {
            since = null
            return isOn
        }
        val start = since ?: atMs.also { since = it }
        if (atMs - start >= if (wanted) ON_MS else OFF_MS) {
            isOn = wanted
            since = null
        }
        return isOn
    }

    private companion object {
        const val ON_MS = 1_000L
        const val OFF_MS = 400L
    }
}
