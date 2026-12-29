package com.neves.grimorio.prova

import android.os.Build
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.io.OutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.channels.Channels
import java.nio.channels.FileChannel
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.zip.Deflater
import java.util.zip.ZipEntry
import java.util.zip.ZipInputStream
import java.util.zip.ZipOutputStream

/** O que mexe no disco e pode falhar. Os testes trocam por um que falha quando eles mandam. */
open class Disk {
    open fun move(from: File, to: File) = from.renameTo(to)

    open fun list(folder: File): List<File>? = folder.listFiles()?.toList()

    /** Apaga e confere. */
    open fun remove(file: File) = file.deleteRecursively() && !file.exists()

    /** Grava ao lado, espera chegar ao disco e troca de nome: nunca fica um arquivo pela metade. */
    open fun save(file: File, content: JSONObject) {
        val draft = File(file.path + ".novo")
        draft.writeSynced { it.write(content.toString(1).toByteArray()) }
        check(move(draft, file)) { "não consegui gravar ${file.name}" }
    }
}

/** Escreve e só volta quando os bytes estão no disco, e não na memória do sistema. */
fun File.writeSynced(write: (OutputStream) -> Unit) = FileOutputStream(this).use { file ->
    val buffer = file.buffered(1 shl 16)
    write(buffer)
    buffer.flush()
    file.fd.sync()
}

/**
 * Que cartas são proxy. Fica num arquivo à parte, e nem o registro das fotos nem o da sessão falam
 * dele: quem mede o leitor não pode saber antes. Tem sempre uma casa por carta, com marca ou sem,
 * para o tamanho não dizer quantas são.
 */
class Marks private constructor(private val file: File, private var row: String, private val disk: Disk) {
    fun isProxy(card: Int) = row[card - 1] == YES

    /** O disco primeiro, a memória depois. */
    fun set(card: Int, isProxy: Boolean) {
        val changed = row.replaceRange(card - 1, card, if (isProxy) "$YES" else "$NO")
        write(file, changed, disk)
        row = changed
    }

    companion object {
        const val NAME = "marcas.json"
        private const val YES = '1'
        private const val NO = '0'

        private fun write(file: File, row: String, disk: Disk) = disk.save(file, JSONObject().put("cards", row))

        fun start(folder: File, cards: Int, disk: Disk) = write(File(folder, NAME), "$NO".repeat(cards), disk)

        fun open(folder: File, cards: Int, disk: Disk): Marks {
            val file = File(folder, NAME)
            check(file.exists()) { "falta o arquivo $NAME na pasta ${folder.name}" }
            val row = JSONObject(file.readText()).getString("cards")
            check(row.length == cards && row.all { it == YES || it == NO }) { "o arquivo $NAME está estragado" }
            return Marks(file, row, disk)
        }
    }
}

/** Só os dois donos de pasta do próprio Android: a memória do celular, com o cartão, e a pasta Download. */
fun isLocal(owner: String?) = owner == "com.android.externalstorage.documents" || owner == "com.android.providers.downloads.documents"

/** Um arquivo dentro da cópia, como ele tem de estar lá. */
data class Packed(val name: String, val size: Long, val crc: Long)

/**
 * Uma sessão é uma pasta. O que foi gravado é o que está no disco: uma captura é escrita numa
 * pasta provisória e só troca de nome depois de inteira, então fechar no meio não deixa meia
 * captura contada. Ao refazer, a antiga espera ao lado, com o nome do lugar dela, e só some
 * depois de a nova estar no lugar.
 */
class Session private constructor(private val folder: File, private var info: JSONObject, private val disk: Disk) {
    val recipe = Recipe.of(info.getString("recipe"))
    val cards = info.getInt("cards")
    val round = Round.entries.first { it.key == info.getString("round") }
    val piles = info.getJSONArray("piles").let { list ->
        Pile.restore((0 until list.length()).map(list::getJSONObject).map { it.getString("key") to it.getInt("size") })
    }

    private val marks = if (round.hasMarks) Marks.open(folder, cards, disk) else null

    /** A receita desta foto: a da sessão, menos nas extras e nos grupos que têm a deles. */
    fun recipe(spot: Spot) = if (spot.isExtra) Recipe.EXTRA else place(spot.card).first.recipe ?: recipe

    var second: Condition?
        get() = info.optString("second").takeIf { it.isNotEmpty() }?.let(Condition::of)
        set(value) = change { put("second", value!!.key) }

    val conditions get() = listOfNotNull(Condition.GOOD, second)

    /** A metade que falta terminar: a primeira, a segunda, ou nenhuma (2). O ensaio só tem a primeira. */
    val half: Int get() = when {
        !isDone(Condition.GOOD) -> 0
        round.halves == 1 -> 2
        second?.let(::isDone) ?: false -> 2
        else -> 1
    }

    fun condition(half: Int) = if (half == 0) Condition.GOOD else second

    // ---------- cartas ----------

    /** A situação fica no fim do nome também nas extras: é por ele que se copia e se apaga uma metade. */
    private fun name(spot: Spot, condition: Condition) =
        String.format(Locale.ROOT, "%03d-", spot.card) + (if (spot.isExtra) "${spot.position}-" else "") + condition.key
    private fun taken(spot: Spot, condition: Condition) = File(folder, name(spot, condition))
    private fun skip(card: Int, condition: Condition) = File(folder, name(Spot(card), condition) + SKIPPED)

    /** Todas as fotos que o plano admite, as extras logo depois da principal. */
    private fun spots() = (1..cards).flatMap(::spotsOf)
    private fun spotsOf(card: Int) = (1..round.positions).map { Spot(card, it) }

    fun isTaken(spot: Spot, condition: Condition) = File(taken(spot, condition), RECORD).exists()
    fun isTaken(card: Int, condition: Condition) = isTaken(Spot(card), condition)

    /** As fotos gravadas de uma carta. */
    fun shotsOf(card: Int, condition: Condition) = spotsOf(card).filter { isTaken(it, condition) }

    fun countExtras(condition: Condition) = spots().count { it.isExtra && isTaken(it, condition) }

    /** Onde entra mais uma foto desta carta, ou nada se ela já tem todas, ou se falta a principal. */
    fun nextExtra(card: Int, condition: Condition): Spot? =
        if (!isTaken(card, condition)) null else spotsOf(card).firstOrNull { it.isExtra && !taken(it, condition).exists() && asides(taken(it, condition)).isEmpty() }

    /** A foto vale mais que a marca: se as duas existem, a carta está gravada. */
    fun isSkipped(card: Int, condition: Condition) = !isTaken(card, condition) && skip(card, condition).exists()
    fun wasErased(condition: Condition) = condition.key in strings("erased")
    fun wasCopied(condition: Condition) = condition.key in strings("copied")

    /** A primeira carta que não foi gravada nem pulada, contando de 1. */
    fun next(condition: Condition): Int? {
        if (wasErased(condition)) return null
        return (1..cards).firstOrNull { !isTaken(it, condition) && !isSkipped(it, condition) }
    }

    fun isDone(condition: Condition) =
        wasErased(condition) || (next(condition) == null && pendingReview(condition) == null && stuck(condition).isEmpty())

    /** Fotos guardadas fora do lugar, ou no lugar e sem registro: contam como problema até serem refeitas. */
    fun stuck(condition: Condition) = spots().filter { spot ->
        val place = taken(spot, condition)
        asides(place).isNotEmpty() || (place.exists() && !isTaken(spot, condition))
    }

    /** O que espera fora do lugar de uma carta: a captura anterior, e as que não estavam inteiras. */
    private fun asides(place: File) = folder.listFiles().orEmpty().filter { it.name.endsWith("-${place.name}") }

    /** Fotos de uma metade que se mandou apagar e continuam no aparelho. */
    fun hasLeftovers(condition: Condition) = wasErased(condition) && photosOf(condition).isNotEmpty()

    private fun photosOf(condition: Condition) =
        folder.listFiles().orEmpty().filter { it.isDirectory && it.name.endsWith("-${condition.key}") }

    fun countTaken(condition: Condition) = (1..cards).count { isTaken(it, condition) }

    fun isProxy(card: Int) = marks?.isProxy(card) ?: false

    /** As cartas gravadas que estão marcadas. */
    fun proxies(condition: Condition) = (1..cards).filter { isProxy(it) && isTaken(it, condition) }

    /** Marca ou desmarca. O que já foi enviado não tem esta marca: volta a faltar enviar. */
    fun setProxy(card: Int, isProxy: Boolean) {
        val marks = checkNotNull(marks) { "esta gravação não tem marcas" }
        if (marks.isProxy(card) == isProxy) return
        if (strings("copied").isNotEmpty()) change { put("copied", JSONArray()) }
        marks.set(card, isProxy)
    }

    fun setSkipped(card: Int, condition: Condition) {
        // A marca era da carta que não se gravou: a próxima a ocupar o número começa sem ela.
        if (isProxy(card) && !isTaken(card, condition)) setProxy(card, false)
        if (!isTaken(card, condition)) check(skip(card, condition).createNewFile() || isSkipped(card, condition)) { "não consegui marcar a carta como pulada" }
    }

    /** Pula o que falta de uma pilha. Se nada dela foi gravado, também não há o que rever. */
    fun skipRest(pile: Pile, condition: Condition) {
        val cards = cardsOf(pile)
        cards.filterNot { isTaken(it, condition) }.forEach { setSkipped(it, condition) }
        if (cards.none { isTaken(it, condition) }) setReviewed(pile, condition)
    }

    fun unskip(card: Int, condition: Condition) {
        check(skip(card, condition).delete()) { "não consegui desfazer o pulo" }
    }

    /** A pilha de uma carta, e a posição dela na pilha, contando de 1. */
    fun place(card: Int): Pair<Pile, Int> {
        var at = card
        for (pile in piles) {
            if (at <= pile.size) return pile to at
            at -= pile.size
        }
        error("carta $card fora do plano")
    }

    fun cardsOf(pile: Pile): IntRange {
        val first = piles.takeWhile { it !== pile }.sumOf { it.size } + 1
        return first until first + pile.size
    }

    /** As pilhas com todas as cartas gravadas ou puladas. */
    fun finished(condition: Condition) =
        if (wasErased(condition)) emptyList() else piles.filter { pile -> cardsOf(pile).all { isTaken(it, condition) || isSkipped(it, condition) } }

    /** A pilha pronta que a pessoa ainda não reviu: fechar o aplicativo nesse ponto não pula a revisão. */
    fun pendingReview(condition: Condition) = finished(condition).firstOrNull { "${condition.key}/${it.key}" !in strings("reviewed") }

    fun setReviewed(pile: Pile, condition: Condition) {
        val key = "${condition.key}/${pile.key}"
        if (key !in strings("reviewed")) change { put("reviewed", JSONArray(strings("reviewed") + key)) }
    }

    // ---------- gravar ----------

    /** Grava uma captura: `write` enche a pasta provisória, que troca com a anterior só no fim. */
    fun record(spot: Spot, condition: Condition, write: (File) -> JSONObject) {
        check(!spot.isExtra || isTaken(spot.card, condition)) { "a carta ${spot.card} ainda não tem a foto principal" }
        val place = taken(spot, condition)
        val old = File(folder, OLD + place.name)
        bringBack(old)
        // Com a do lugar inteira, a antiga tem de sair antes: se ficasse, voltaria por cima numa queda.
        check(!old.exists() || !isWhole(place)) { "não consegui descartar a foto anterior a esta; a desta carta continua valendo" }
        // Se ela ainda espera, a do lugar não está inteira: as duas ficam até a nova entrar.
        val aside = if (old.exists()) generateSequence(1) { it + 1 }.map { File(folder, "$LEFT$it-${place.name}") }.first { !it.exists() } else old
        val draft = File(folder, DRAFT)
        draft.deleteRecursively()
        check(draft.mkdirs()) { "não consegui criar a pasta da captura" }
        try {
            disk.save(File(draft, RECORD), write(draft))
            check(isWhole(draft)) { "a foto nova não ficou inteira no celular" }
            // Tempos e cópia são das fotos de antes: param de valer antes da troca, e não depois.
            check(!timings.exists() || disk.remove(timings)) { "não consegui descartar os tempos antigos; a captura anterior continua valendo" }
            if (wasCopied(condition)) change { put("copied", JSONArray(strings("copied") - condition.key)) }
            if (place.exists()) check(disk.move(place, aside)) { "não consegui trocar a captura; a anterior continua valendo" }
            if (!disk.move(draft, place)) {
                val isBack = !aside.exists() || disk.move(aside, place)
                error("não consegui guardar a captura" + if (isBack) "" else "; a anterior está guardada e volta quando você abrir de novo")
            }
            check(isWhole(place)) { "a foto nova não ficou inteira, e a anterior continua guardada. Refaça esta carta" }
            asides(place).forEach(disk::remove)
            if (!spot.isExtra) skip(spot.card, condition).delete()
        } finally {
            draft.deleteRecursively()
        }
    }

    /**
     * Devolve ao lugar vazio a captura que esperava uma troca, ou a descarta se a nova entrou inteira.
     * Se o lugar tem uma que não está inteira, nenhuma se apaga: a carta conta como problema, e é a
     * foto refeita que tira as duas. Com sobras ao lado, também não volta: ela pode ser a mais velha.
     */
    private fun bringBack(old: File) {
        if (!old.exists()) return
        val place = File(folder, old.name.removePrefix(OLD))
        if (isWhole(place)) disk.remove(old)
        else if (!place.exists() && asides(place).size == 1) check(disk.move(old, place)) { "a captura anterior está guardada, mas não voltou ao lugar" }
    }

    /** Apaga uma foto extra. As outras da carta ficam como estão, com os números que tinham. */
    fun removeExtra(spot: Spot, condition: Condition) {
        check(spot.isExtra) { "a foto principal se refaz, e não se apaga" }
        val place = taken(spot, condition)
        // Primeiro sai do lugar, de uma vez: apagar pela metade não vira uma foto estragada.
        for (one in asides(place) + listOf(place).filter { it.exists() }) {
            val gone = generateSequence(1) { it + 1 }.map { File(folder, "$GONE$it") }.first { !it.exists() }
            check(disk.move(one, gone)) { "não consegui apagar a foto ${spot.position} da carta ${spot.card}" }
            disk.remove(gone)
        }
    }

    // ---------- conferir ----------

    fun photo(spot: Spot, condition: Condition) = File(taken(spot, condition), PHOTO)

    private fun record(folder: File) = JSONObject(File(folder, RECORD).readText())
    private fun filesIn(record: JSONObject) = record.getJSONArray("files").let { list -> (0 until list.length()).map(list::getJSONObject) }

    fun rotation(spot: Spot, condition: Condition) =
        filesIn(record(taken(spot, condition))).first { it.getString("name") == PHOTO }.getInt("rotation")

    /** As fotos fora do lugar, com registro ilegível, arquivo faltando ou de tamanho diferente do anotado. */
    fun damaged(condition: Condition): List<Spot> {
        val stuck = stuck(condition).toSet()
        return spots().filter { spot -> spot in stuck || (isTaken(spot, condition) && taken(spot, condition).let { !isWhole(it) || !isListed(it) }) }
    }

    private fun isWhole(place: File) = runCatching {
        val files = filesIn(record(place))
        files.any { it.getString("name") == PHOTO } && files.all { File(place, it.getString("name")).length() == it.getLong("bytes") }
    }.getOrDefault(false)

    /** A lista da pasta mostra tudo o que a carta anotou: é por ela que se copia. Só serve para avisar, nunca para apagar. */
    private fun isListed(place: File) = runCatching {
        val names = list(place).map { it.name }
        RECORD in names && filesIn(record(place)).all { it.getString("name") in names }
    }.getOrDefault(false)

    /** Até `count` capturas, uma de cada condição e pilha por vez, para nenhuma ficar de fora. */
    fun sample(count: Int): List<Pair<File, JSONObject>> {
        val groups = conditions.flatMap { condition -> piles.map { pile -> ArrayDeque(cardsOf(pile).filter { isTaken(it, condition) }.map { taken(Spot(it), condition) }) } }
        val chosen = ArrayList<File>()
        while (chosen.size < count && groups.any { it.isNotEmpty() }) {
            for (group in groups) if (chosen.size < count) group.removeFirstOrNull()?.let(chosen::add)
        }
        // Um registro que não se lê sai da amostra, e não derruba a medida.
        return chosen.mapNotNull { folder -> runCatching { folder to record(folder) }.getOrNull() }
    }

    fun hasPhotos(condition: Condition) = (1..cards).any { isTaken(it, condition) }

    // ---------- copiar ----------

    /** O resultado do Medir tempos. Vai junto na cópia. */
    val timings = File(folder, "tempos.txt")

    /** O resultado do Testar o leitor não é de sessão nenhuma. Vai junto na cópia da mesa clara, que é da mesma versão. */
    private val reading = reading(checkNotNull(folder.parentFile?.parentFile))

    private fun filesOf(condition: Condition) =
        list(folder).filter { it.name.substringBefore('.').endsWith("-${condition.key}") && !it.name.startsWith(OLD) && !it.name.startsWith(LEFT) }
            .flatMap { if (it.isDirectory) list(it) else listOf(it) }

    /** Pasta que não se deixa ler é erro, e não pasta vazia: a cópia sairia sem as fotos e pareceria boa. */
    private fun list(folder: File): List<File> = checkNotNull(disk.list(folder)) { "não consegui ler a pasta ${folder.name}" }

    fun bytes(condition: Condition) = filesOf(condition).sumOf { it.length() }

    /** Copia uma metade para um arquivo só. As fotos já são comprimidas, então aqui só se juntam. */
    fun pack(condition: Condition, out: OutputStream, progress: (Long) -> Unit): List<Packed> {
        val packed = ArrayList<Packed>()
        var done = 0L
        ZipOutputStream(out.buffered(1 shl 16)).use { zip ->
            zip.setLevel(Deflater.NO_COMPRESSION)
            // Só os tempos e o teste do leitor podem faltar. Uma foto que sumiu entre a lista e a leitura interrompe a cópia.
            val files = listOf(File(folder, INFO)) + listOf(timings).filter { it.exists() } +
                listOf(File(folder, Marks.NAME)).filter { marks != null } +
                listOf(reading).filter { round == Round.LIGHT && it.exists() } + filesOf(condition).sorted()
            for (file in files) {
                val inside = if (file == reading) file.name else file.relativeTo(folder).invariantSeparatorsPath
                val entry = ZipEntry("${round.key}-${folder.name}/$inside")
                zip.putNextEntry(entry)
                file.inputStream().use { it.copyTo(zip, 1 shl 16) }
                zip.closeEntry()
                check(entry.size == file.length()) { "${file.name} mudou durante a cópia" }
                packed += Packed(entry.name, entry.size, entry.crc)
                done += entry.size
                progress(done)
            }
        }
        // O que cada carta anotou tem de estar na cópia: a lista pode ter vindo sem uma foto.
        val sizes = packed.associate { it.name to it.size }
        for (spot in spots()) {
            val place = taken(spot, condition)
            val home = "${round.key}-${folder.name}/${place.name}/"
            // Imagem sem o registro também conta: sem ele, a carta não serve para nada.
            if (!isTaken(spot, condition) && sizes.keys.none { it.startsWith(home) }) continue
            val isAll = home + RECORD in sizes && filesIn(record(place)).all { sizes[home + it.getString("name")] == it.getLong("bytes") }
            check(isAll) { "a carta $spot não entrou inteira na cópia" }
        }
        return packed
    }

    fun setCopied(condition: Condition) = change { put("copied", JSONArray((strings("copied") + condition.key).distinct())) }

    // ---------- apagar ----------

    /** Apaga as fotos de uma metade, e lembra que ela foi feita. As marcas de pulada ficam: a outra metade as mostra. */
    fun erase(condition: Condition) {
        val stuck = stuck(condition)
        check(wasErased(condition) || stuck.isEmpty()) { "refaça antes as cartas com problema: ${stuck.joinToString()}" }
        // Gravada depois de pulada: sem a foto, a marca velha a faria parecer pulada.
        for (card in 1..cards) if (isTaken(card, condition)) {
            val mark = skip(card, condition)
            check(!mark.exists() || disk.remove(mark)) { "não consegui desfazer o pulo antigo da carta $card. Nada foi apagado" }
        }
        // Antes de apagar: se fechar no meio, a metade não volta pela metade.
        change { put("erased", JSONArray((strings("erased") + condition.key).distinct())) }
        check(eraseMarked()) { "sobraram fotos desta metade" }
    }

    fun eraseAll() {
        // Primeiro sai do lugar, de uma vez: apagar pela metade não vira uma sessão estragada.
        val gone = File(folder.parentFile, GONE + folder.name)
        check(disk.move(folder, gone)) { "não consegui apagar" }
        gone.deleteRecursively()
        check(!gone.exists()) { "sobraram fotos. Feche o aplicativo, abra e veja se elas somem" }
    }

    private fun eraseMarked(): Boolean {
        val marked = strings("erased").flatMap { photosOf(Condition.of(it)) }
        return marked.map(disk::remove).all { it }
    }

    /** Termina o que ficou pelo meio quando o aplicativo fechou. */
    private fun sweep() {
        File(folder, DRAFT).deleteRecursively()
        folder.listFiles().orEmpty().filter { it.name.startsWith(GONE) }.forEach { it.deleteRecursively() }
        // Se uma não voltar agora, ela fica guardada para a próxima vez.
        folder.listFiles().orEmpty().filter { it.name.startsWith(OLD) }.forEach { runCatching { bringBack(it) } }
        // As sobras não se apagam aqui, nem as que parecem incompletas: a carta conta como problema, e a foto refeita as tira.
        eraseMarked()
    }

    private fun strings(key: String): List<String> {
        val list = info.optJSONArray(key) ?: return emptyList()
        return (0 until list.length()).map(list::getString)
    }

    /** O que o aparelho oferece: vai uma vez, quando a câmera abre. */
    fun describe(camera: JSONObject) = change { put("camera", camera) }

    /** O disco primeiro, a memória depois: se não gravar, nada na tela diz que gravou. */
    private fun change(edit: JSONObject.() -> Unit) {
        val changed = JSONObject(info.toString()).apply(edit)
        disk.save(File(folder, INFO), changed)
        info = changed
    }

    companion object {
        /** Onde fica o resultado do Testar o leitor, ao lado das pastas das sessões. */
        fun reading(root: File) = File(root, "leitura.txt")

        private const val INFO = "sessao.json"
        private val EARLY = setOf("$INFO.novo", Marks.NAME, "${Marks.NAME}.novo")
        private const val RECORD = "captura.json"
        private const val PHOTO = "foto.jpg"
        private const val SKIPPED = ".pulada"
        private const val DRAFT = "gravando"
        private const val OLD = "trocando-"
        private const val LEFT = "sobra-"
        private const val GONE = "apagando-"

        /**
         * A gravação guardada, se houver. Só existe uma de cada por vez. Se há fotos e o registro não
         * abre, falha: quem chama não pode oferecer começar outra por cima.
         */
        fun open(root: File, round: Round, disk: Disk = Disk()): Session? {
            val folders = File(root, round.key).listFiles().orEmpty().filter { it.isDirectory }
            folders.filter { it.name.startsWith(GONE) }.forEach { it.deleteRecursively() }
            // Vazia, ou ainda sem o registro, que é o último a entrar: o aplicativo fechou antes de a sessão começar.
            val folder = folders.filterNot { it.name.startsWith(GONE) || it.list().orEmpty().all { name -> name in EARLY } }.maxByOrNull { it.name } ?: return null
            val info = File(folder, INFO)
            check(info.exists()) { "falta o arquivo ${info.name} na pasta ${folder.name}" }
            return Session(folder, JSONObject(info.readText()), disk).also { it.sweep() }
        }

        fun start(root: File, round: Round, recipe: Recipe, disk: Disk = Disk()): Session {
            val folder = File(File(root, round.key), SimpleDateFormat("yyyyMMdd-HHmmss", Locale.ROOT).format(Date()))
            check(folder.mkdirs()) { "não consegui criar a pasta da sessão" }
            val info = JSONObject()
                .put("app", BuildConfig.VERSION_NAME)
                .put("device", "${Build.MANUFACTURER} ${Build.MODEL}")
                .put("android", Build.VERSION.SDK_INT)
                .put("round", round.key)
                .put("cards", round.cards)
                .put("recipe", recipe.key)
                .put("piles", JSONArray(Pile.plan(round).map { JSONObject().put("key", it.key).put("size", it.size) }))
            if (round.hasMarks) Marks.start(folder, round.cards, disk)
            disk.save(File(folder, INFO), info)
            return Session(folder, info, disk)
        }

        /**
         * Confere a cópia pelos dois lados: o conteúdo de cada arquivo, que o zip soma, e o índice do
         * fim, que é por onde o computador abre. Sem o índice, o conteúdo inteiro não serve de nada.
         */
        fun verify(copy: FileChannel, expected: List<Packed>, progress: (Long) -> Unit) {
            check(index(copy) == expected) { "o índice da cópia não bate com o que foi copiado" }
            copy.position(0)
            var done = 0L
            var count = 0
            val buffer = ByteArray(1 shl 16)
            val zip = ZipInputStream(Channels.newInputStream(copy).buffered(1 shl 16))
            while (zip.nextEntry != null) {
                while (true) {
                    val read = zip.read(buffer)
                    if (read < 0) break
                    done += read
                }
                count++
                progress(done)
            }
            check(count == expected.size) { "a cópia tem $count arquivos, e eram ${expected.size}" }
        }

        /** O índice do fim do zip. Só o formato que o `pack` escreve: sem comentário e com menos de 4 GB. */
        private fun index(copy: FileChannel): List<Packed> {
            val size = copy.size()
            check(size >= END) { "a cópia está vazia ou cortada" }
            val end = read(copy, size - END, END)
            check(end.getInt(0) == 0x06054b50) { "a cópia está cortada: falta o fim" }
            val count = end.getShort(10).toInt() and 0xffff
            val length = end.getInt(12).toLong() and 0xffffffffL
            val start = end.getInt(16).toLong() and 0xffffffffL
            check(start + length + END == size) { "o índice da cópia está fora do lugar" }
            val table = read(copy, start, length.toInt())
            var at = 0
            return List(count) {
                check(table.getInt(at) == 0x02014b50) { "o índice da cópia está estragado" }
                val nameLength = table.getShort(at + 28).toInt() and 0xffff
                val name = String(table.array(), at + 46, nameLength, Charsets.UTF_8)
                val entry = Packed(name, table.getInt(at + 24).toLong() and 0xffffffffL, table.getInt(at + 16).toLong() and 0xffffffffL)
                at += 46 + nameLength + (table.getShort(at + 30).toInt() and 0xffff) + (table.getShort(at + 32).toInt() and 0xffff)
                entry
            }
        }

        private const val END = 22

        private fun read(copy: FileChannel, from: Long, length: Int): ByteBuffer {
            val bytes = ByteBuffer.allocate(length).order(ByteOrder.LITTLE_ENDIAN)
            while (bytes.hasRemaining()) check(copy.read(bytes, from + bytes.position()) > 0) { "a cópia está cortada" }
            return bytes
        }
    }
}
