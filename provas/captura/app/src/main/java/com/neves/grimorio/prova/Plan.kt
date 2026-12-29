package com.neves.grimorio.prova

/**
 * O ensaio e o teste são gravações separadas, cada uma na sua pasta: uma não mexe na outra.
 * O ensaio é curto, para conferir no computador se as fotos servem antes de gastar uma tarde.
 */
enum class Round(val key: String, val title: String, val cards: Int, val halves: Int, val inGroups: Boolean = false, val positions: Int = 1) {
    PILOT("ensaio", "Ensaio", 8, 1),
    TEST("teste", "Teste", BuildConfig.CARDS, 2),

    /** Só o que faltou nas 120, em grupos que se pulam. Fica na pasta dela e não abre as outras. */
    FRESH("novas", "Fotos novas", 40, 1, inGroups = true),

    /** O que as 120 não têm: carta em cima de uma mesa clara, e a mão trocando a carta. */
    LIGHT("clara", "Mesa clara", 7, 1, inGroups = true),

    /** Só cartas que nunca passaram por aqui, com até seis fotos de cada uma, em posições diferentes. */
    UNSEEN("ineditas", "Cartas inéditas", 37, 1, inGroups = true, positions = 6),

    /** Também só cartas que nunca passaram por aqui, com proxies e originais misturadas: por isso não tem grupos. */
    SECOND("leva2", "Leva 2", 40, 1, inGroups = true, positions = 6),
    ;

    /** Uma fila só. Não há grupo a pular: acaba quando a pessoa quiser, e ela revê o que tirou a qualquer hora. */
    val isSingle get() = this == SECOND

    /** Cada carta tem a marca de proxy. Ela fica à parte das fotos (`Marks`). */
    val hasMarks get() = this == SECOND

    /** O zoom que se sugere para a carta: metade em 1x, um quarto em 2x e um quarto em 3x. Ninguém obriga. */
    fun zoomFor(card: Int): Double? = when {
        this != SECOND -> null
        card <= 20 -> 1.0
        card <= 30 -> 2.0
        else -> 3.0
    }
}

/** Uma foto do plano: a carta, contando de 1, e qual das fotos dela. A primeira é a principal; as outras são extras. */
data class Spot(val card: Int, val position: Int = 1) {
    val isExtra get() = position > 1

    /** O que se sugere para esta posição. É só sugestão: ninguém confere. */
    val idea get() = IDEAS.getOrNull(position - 2)

    override fun toString() = if (isExtra) "$card (foto $position)" else "$card"

    private companion object {
        val IDEAS = listOf("inclinada", "girada", "mais longe", "na mão", "com reflexo")
    }
}

/** Um grupo de cartas do mesmo tipo, passadas em seguida. `share` é a parte em 120; `recipe`, a do grupo, se não for a da sessão. */
class Pile(val key: String, val title: String, val hint: String, private val share: Int, val recipe: Recipe? = null) {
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

        /** Os grupos das fotos novas. Aqui o número é o de cartas, e não a parte em 120. */
        private fun fresh() = listOf(
            Pile("old-number", "Antigas de 1998 a 2014", "O número fica no meio do rodapé, com barra, como 89/249.", 10),
            Pile("old-bare", "Antigas até 1998", "As que não têm número no rodapé.", 4),
            Pile("same-art-pairs", "Pares com a mesma arte", "A mesma carta, com o mesmo desenho, em duas edições diferentes. São 5 pares: ponha as duas do par uma logo depois da outra.", 10),
            Pile("the-list", "The List", "As que têm um símbolo pequeno no canto de baixo, à esquerda.", 4),
            Pile("promo-new", "Promos", "De pré-lançamento, com carimbo ou de loja.", 4),
            Pile("double-face", "Dupla face", "Só a frente.", 4),
            Pile("tilted", "Com reflexo no nome", "Dentro do sleeve, com a luz batendo em cima do nome. Toque em Capturar e incline a carta devagar, de um lado para o outro, até o aviso de gravada.", 4, recipe = Recipe.TILT),
        )

        private fun light() = listOf(
            Pile("light-table", "Em cima de algo claro", "Ponha uma folha branca, ou outra coisa bem clara, embaixo da carta. Quatro cartas diferentes.", 4),
            Pile("swap", "A mão trocando a carta", "Deixe uma carta na moldura e outra do lado. Toque em Capturar e, com a mão, tire a primeira e ponha a segunda. São três trocas.", 3, recipe = Recipe.SWAP),
        )

        /** Os grupos das inéditas. As chaves são só delas: `restore` procura o grupo pela chave. */
        private fun unseen() = listOf(
            Pile("unseen-pairs", "A mesma carta em duas edições", "De 2015 para cá. São 5 pares: ponha as duas do par uma logo depois da outra.", 10),
            Pile("unseen-old", "Antigas", "De antes de 2014.", 8),
            Pile("unseen-promo", "Promocionais e The List", "De pré-lançamento, com carimbo, de loja ou da The List.", 5),
            Pile("unseen-double", "Dupla face", "Só a frente.", 4),
            Pile("unseen-foil", "Foil", "De qualquer época.", 5),
            Pile("unseen-pt", "Em português", "De qualquer época.", 5),
        )

        private fun second() = listOf(
            Pile("second-all", "Leva 2", "Só cartas que você nunca fotografou neste aplicativo. Embaralhe as proxies com as originais.", 40),
        )

        fun plan(round: Round) = when (round) {
            Round.SECOND -> second().onEach { it.size = it.share }
            Round.UNSEEN -> unseen().onEach { it.size = it.share }
            Round.FRESH -> fresh().onEach { it.size = it.share }
            Round.LIGHT -> light().onEach { it.size = it.share }
            else -> plan(round.cards)
        }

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
            val known = (all() + fresh() + light() + unseen() + second()).associateBy { it.key }
            return sizes.map { (key, size) -> known.getValue(key).also { it.size = size } }
        }
    }
}

/**
 * De quem é a vez na tela da câmera. O toque leva a carta que estava na tela, e até a operação dele
 * acabar nenhum outro toque vale: a foto nunca vai para a carta que aparecer depois.
 */
class Desk<T : Any>(first: T) {
    var card = first
        private set
    private var isFree = false

    /** A carta deste toque, ou nada se outro ainda não acabou. */
    fun take(): T? = if (isFree) card.also { isFree = false } else null

    fun release(next: T = card) {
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

    /** A carta se mexe de propósito: mais quadros ao vivo, e nenhuma espera pelo foco. */
    TILT("inclinando", 10, 375, 0, false, 0, 14_000_000),

    /** Seis segundos de quadros ao vivo, com a mão tirando uma carta e pondo a outra. */
    SWAP("trocando", 20, 300, 0, false, 0, 24_000_000),

    /** As fotos extras de uma carta: só o que o leitor usa, que são os quadros ao vivo, e a foto. */
    EXTRA("extra", 3, 375, 0, false, 0, 9_000_000),
    ;

    companion object {
        fun of(key: String) = entries.first { it.key == key }
    }
}
