package com.neves.grimorio.prova

import android.os.Build
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.io.InputStream
import java.io.OutputStream
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.zip.Deflater
import java.util.zip.ZipEntry
import java.util.zip.ZipInputStream
import java.util.zip.ZipOutputStream

/**
 * Uma sessão é uma pasta. O que foi gravado é o que está no disco: uma captura é escrita numa
 * pasta provisória e só troca de nome depois de inteira, então fechar no meio não deixa meia
 * captura contada.
 */
class Session private constructor(private val folder: File, private val info: JSONObject) {
    val recipe = Recipe.of(info.getString("recipe"))
    val cards = info.getInt("cards")
    val round = Round.entries.first { it.key == info.getString("round") }
    val piles = info.getJSONArray("piles").let { list ->
        Pile.restore((0 until list.length()).map(list::getJSONObject).map { it.getString("key") to it.getInt("size") })
    }

    var second: Condition?
        get() = info.optString("second").takeIf { it.isNotEmpty() }?.let(Condition::of)
        set(value) = change { put("second", value!!.key) }

    /** A metade que falta terminar: a primeira, a segunda, ou nenhuma (2). O ensaio só tem a primeira. */
    val half: Int get() = when {
        next(Condition.GOOD) != null -> 0
        round.halves == 1 -> 2
        second?.let { next(it) == null } ?: false -> 2
        else -> 1
    }

    fun condition(half: Int) = if (half == 0) Condition.GOOD else second

    private fun name(card: Int, condition: Condition) = String.format(Locale.ROOT, "%03d-%s", card, condition.key)
    private fun taken(card: Int, condition: Condition) = File(folder, name(card, condition))
    private fun skipped(card: Int, condition: Condition) = File(folder, name(card, condition) + ".pulada")

    fun isTaken(card: Int, condition: Condition) = File(taken(card, condition), RECORD).exists()
    fun wasErased(condition: Condition) = condition.key in strings("erased")
    fun wasCopied(condition: Condition) = condition.key in strings("copied")

    /** A primeira carta que não foi gravada nem pulada, contando de 1. */
    fun next(condition: Condition): Int? {
        if (wasErased(condition)) return null
        return (1..cards).firstOrNull { !isTaken(it, condition) && !skipped(it, condition).exists() }
    }

    fun countTaken(condition: Condition) = (1..cards).count { isTaken(it, condition) }

    fun skip(card: Int, condition: Condition) {
        if (!isTaken(card, condition)) skipped(card, condition).createNewFile()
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

    /** Grava uma captura: `write` enche a pasta provisória, que troca com a anterior só no fim. */
    fun record(card: Int, condition: Condition, write: (File) -> JSONObject) {
        val draft = File(folder, DRAFT)
        draft.deleteRecursively()
        check(draft.mkdirs()) { "não consegui criar a pasta da captura" }
        try {
            save(File(draft, RECORD), write(draft))
            val place = taken(card, condition)
            val old = File(folder, OLD)
            old.deleteRecursively()
            if (place.exists()) check(place.renameTo(old)) { "não consegui trocar a captura" }
            check(draft.renameTo(place)) { "não consegui guardar a captura" }
            old.deleteRecursively()
            skipped(card, condition).delete()
            // Regravar depois de copiar deixa a cópia velha.
            if (wasCopied(condition)) remove("copied", condition)
        } finally {
            draft.deleteRecursively()
        }
    }

    /** Um quadro da captura, para a miniatura. */
    fun thumbnail(card: Int, condition: Condition) = File(taken(card, condition), "ao-vivo-1.jpg").takeIf { it.exists() }

    fun rotation(card: Int, condition: Condition): Int {
        val record = JSONObject(File(taken(card, condition), RECORD).readText())
        return record.getJSONArray("files").getJSONObject(0).getInt("rotation")
    }

    /** As capturas que há no disco, espalhadas por todas as pilhas: pasta e registro. */
    fun sample(count: Int): List<Pair<File, JSONObject>> {
        val all = folder.listFiles().orEmpty().filter { File(it, RECORD).exists() }.sortedBy { it.name }
        val step = (all.size / count).coerceAtLeast(1)
        return all.filterIndexed { at, _ -> at % step == 0 }.take(count).map { it to JSONObject(File(it, RECORD).readText()) }
    }

    /** O resultado do Medir tempos. Vai junto na cópia. */
    val timings = File(folder, "tempos.txt")

    private fun filesOf(condition: Condition) =
        folder.walkTopDown().filter { it.isFile && it.relativeTo(folder).path.substringBefore('/').substringBefore('.').endsWith("-${condition.key}") }

    fun bytes(condition: Condition) = filesOf(condition).sumOf { it.length() }

    /** Copia uma metade para um arquivo só. As fotos já são comprimidas, então aqui só se juntam. */
    fun pack(condition: Condition, out: OutputStream, progress: (Long) -> Unit): Int {
        var count = 0
        var done = 0L
        ZipOutputStream(out.buffered(1 shl 16)).use { zip ->
            zip.setLevel(Deflater.NO_COMPRESSION)
            val files = (listOf(File(folder, INFO), timings) + filesOf(condition).sorted()).filter { it.exists() }
            for (file in files) {
                zip.putNextEntry(ZipEntry("${round.key}-${folder.name}/${file.relativeTo(folder).path}"))
                file.inputStream().use { it.copyTo(zip, 1 shl 16) }
                zip.closeEntry()
                count++
                done += file.length()
                progress(done)
            }
        }
        return count
    }

    /** Lê o arquivo copiado até o fim. O próprio zip acusa conteúdo estragado. */
    fun verify(copy: InputStream, expected: Int, progress: (Long) -> Unit) {
        var count = 0
        var done = 0L
        val buffer = ByteArray(1 shl 16)
        ZipInputStream(copy.buffered(1 shl 16)).use { zip ->
            while (zip.nextEntry != null) {
                while (true) {
                    val read = zip.read(buffer)
                    if (read < 0) break
                    done += read
                }
                count++
                progress(done)
            }
        }
        check(count == expected) { "a cópia tem $count arquivos, e eram $expected" }
    }

    fun markCopied(condition: Condition) = add("copied", condition)

    /** Apaga as fotos de uma metade, e lembra que ela foi feita. */
    fun erase(condition: Condition) {
        // Antes de apagar: se fechar no meio, a metade não volta pela metade.
        add("erased", condition)
        sweep()
    }

    fun eraseAll() {
        folder.deleteRecursively()
    }

    /** Termina o que ficou pelo meio quando o aplicativo fechou. */
    private fun sweep() {
        File(folder, DRAFT).deleteRecursively()
        val old = File(folder, OLD)
        if (old.exists()) {
            // Fechou entre as duas trocas de nome: a captura anterior volta para o lugar.
            val place = File(old, RECORD).takeIf { it.exists() }?.let { JSONObject(it.readText()) }
                ?.let { taken(it.getInt("card"), Condition.of(it.getString("condition"))) }
            if (place == null || place.exists() || !old.renameTo(place)) old.deleteRecursively()
        }
        for (key in strings("erased")) {
            folder.listFiles().orEmpty()
                .filter { it.name.substringBefore('.').endsWith("-$key") }
                .forEach { it.deleteRecursively() }
        }
    }

    private fun strings(key: String): List<String> {
        val list = info.optJSONArray(key) ?: return emptyList()
        return (0 until list.length()).map(list::getString)
    }

    private fun add(key: String, condition: Condition) = change { put(key, JSONArray((strings(key) + condition.key).distinct())) }
    private fun remove(key: String, condition: Condition) = change { put(key, JSONArray(strings(key) - condition.key)) }

    /** O que o aparelho oferece: vai uma vez, quando a câmera abre. */
    fun describe(camera: JSONObject) = change { put("camera", camera) }

    private fun change(edit: JSONObject.() -> Unit) {
        info.edit()
        save(File(folder, INFO), info)
    }

    companion object {
        private const val INFO = "sessao.json"
        private const val RECORD = "captura.json"
        private const val DRAFT = "gravando"
        private const val OLD = "trocando"

        /** A gravação guardada, se houver. Só existe uma de cada por vez. */
        fun open(root: File, round: Round): Session? {
            val folder = File(root, round.key).listFiles().orEmpty().filter { File(it, INFO).exists() }.maxByOrNull { it.name } ?: return null
            return Session(folder, JSONObject(File(folder, INFO).readText())).also { it.sweep() }
        }

        fun start(root: File, round: Round, recipe: Recipe): Session {
            root.mkdirs()
            // Fora da galeria.
            File(root, ".nomedia").createNewFile()
            val folder = File(File(root, round.key), SimpleDateFormat("yyyyMMdd-HHmmss", Locale.ROOT).format(Date()))
            check(folder.mkdirs()) { "não consegui criar a pasta da sessão" }
            val info = JSONObject()
                .put("app", BuildConfig.VERSION_NAME)
                .put("device", "${Build.MANUFACTURER} ${Build.MODEL}")
                .put("android", Build.VERSION.SDK_INT)
                .put("round", round.key)
                .put("cards", round.cards)
                .put("recipe", recipe.key)
                .put("piles", JSONArray(Pile.plan(round.cards).map { JSONObject().put("key", it.key).put("size", it.size) }))
            save(File(folder, INFO), info)
            return Session(folder, info)
        }

        /** Grava ao lado e troca de nome, para nunca ficar um arquivo pela metade. */
        private fun save(file: File, content: JSONObject) {
            val draft = File(file.path + ".novo")
            FileOutputStream(draft).use {
                it.write(content.toString(1).toByteArray())
                it.fd.sync()
            }
            check(draft.renameTo(file)) { "não consegui gravar ${file.name}" }
        }
    }
}
