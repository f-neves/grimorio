package com.neves.grimorio.prova

/**
 * O ensaio e o teste são gravações separadas, cada uma na sua pasta: uma não mexe na outra.
 * O ensaio é curto, para conferir no computador se as fotos servem antes de gastar uma tarde.
 */
enum class Round(val key: String, val title: String, val cards: Int, val halves: Int) {
    PILOT("ensaio", "Ensaio", 8, 1),
    TEST("teste", "Teste", BuildConfig.CARDS, 2),
}

/** Um grupo de cartas do mesmo tipo, passadas em seguida. `share` é a parte em 120. */
class Pile(val key: String, val title: String, val hint: String, private val share: Int) {
    var size = 0
        private set

    companion object {
        private fun all() = listOf(
            Pile("modern-en", "Modernas em inglês", "Cartas comuns de 2015 para cá, sem foil.", 25),
            Pile("modern-pt", "Modernas em português", "De 2015 para cá, sem foil.", 20),
            Pile("foil", "Foil", "De qualquer época.", 15),
            Pile("old", "Antigas", "De antes de 2015. Quanto mais variadas, melhor.", 20),
            Pile("special", "Sem borda, showcase e arte estendida", "As de moldura diferente.", 10),
            Pile("same-art", "Mesma arte em edições diferentes", "Ponha as iguais uma logo depois da outra.", 15),
            Pile("promo", "Promos e The List", "Se tiver: uma de pré-lançamento, uma com carimbo e uma da The List.", 10),
            Pile("other", "Dupla face e terrenos básicos", "Das de dupla face, a frente.", 5),
        )

        /** Reparte `total` cartas entre as pilhas, na proporção de cada uma. As sobras vão às maiores. */
        fun plan(total: Int): List<Pile> {
            val piles = all()
            val whole = piles.sumOf { it.share }
            piles.forEach { it.size = it.share * total / whole }
            val left = total - piles.sumOf { it.size }
            piles.sortedByDescending { it.share * total % whole }.take(left).forEach { it.size++ }
            return piles.filter { it.size > 0 }
        }

        /** As pilhas como estavam quando a gravação começou, mesmo que uma versão nova as reparta de outro jeito. */
        fun restore(sizes: List<Pair<String, Int>>): List<Pile> {
            val known = all().associateBy { it.key }
            return sizes.map { (key, size) -> known.getValue(key).also { it.size = size } }
        }
    }
}

/**
 * De quem é a vez na tela da câmera. O toque leva a carta que estava na tela, e até a operação dele
 * acabar nenhum outro toque vale: a foto nunca vai para a carta que aparecer depois.
 */
class Desk(first: Int) {
    var card = first
        private set
    private var isFree = false

    /** A carta deste toque, ou nada se outro ainda não acabou. */
    fun take(): Int? = if (isFree) card.also { isFree = false } else null

    fun release(next: Int = card) {
        card = next
        isFree = true
    }
}

/** Onde as cartas passam. A primeira metade é sempre a de luz boa; a segunda, a pessoa escolhe. */
enum class Condition(val key: String, val title: String) {
    GOOD("boa", "Luz boa, carta na mesa"),
    DIM("fraca", "Luz fraca, carta na mesa"),
    SLEEVE("plastico", "Carta dentro do plástico"),
    HAND("mao", "Carta na mão"),
    ;

    companion object {
        fun of(key: String) = entries.first { it.key == key }
    }
}

/**
 * O que cada captura grava. O peso é estimativa, com folga, para uma foto de 12 MP: sai do JPEG
 * medido em cartas do Scryfall (jpeg.py). A câmera do emulador só vai a 1280×960.
 */
enum class Recipe(
    val key: String,
    val liveFrames: Int,
    val liveEveryMs: Long,
    val highFrames: Int,
    val crops: Boolean,
    val rawEvery: Int,
    val bytes: Long,
) {
    SMALL("menor", 3, 500, 2, true, 0, 7_000_000),
    FULL("completa", 5, 375, 3, false, 10, 14_000_000),
    ;

    companion object {
        fun of(key: String) = entries.first { it.key == key }
    }
}
