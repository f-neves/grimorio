package com.neves.grimorio.prova

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.RandomAccessFile

/** As falhas de disco que não dá para provocar num emulador: aqui elas acontecem quando o teste manda. */
class SessionTest {
    @get:Rule val temp = TemporaryFolder()
    private val good = Condition.GOOD

    private class BadDisk : Disk() {
        /** Recusa as trocas de nome em que isto dá verdadeiro. */
        var refuses: (File, File) -> Boolean = { _, _ -> false }

        /** Recusa apagar o que isto disser. */
        var keeps: (File) -> Boolean = { false }

        /** Não deixa ler a pasta que isto disser. */
        var hides: (File) -> Boolean = { false }

        /** O que acontece com uma pasta logo depois de trocar de nome. */
        var afterMove: (File) -> Unit = {}

        /** O que acontece com uma pasta logo depois de listada. */
        var afterList: (File) -> Unit = {}

        override fun list(folder: File) = if (hides(folder)) null else super.list(folder).also { afterList(folder) }
        override fun remove(file: File) = !keeps(file) && super.remove(file)
        override fun move(from: File, to: File) = !refuses(from, to) && super.move(from, to).also { afterMove(to) }
    }

    private val disk = BadDisk()
    private val session by lazy { Session.start(temp.root, Round.PILOT, Recipe.SMALL, disk) }
    private val folder get() = File(temp.root, "ensaio").listFiles()!!.single()

    private fun reopen() = Session.open(temp.root, Round.PILOT, disk)!!

    private fun take(card: Int, content: String, into: Session = session) = into.record(Spot(card), good) { place ->
        File(place, "foto.jpg").writeText(content)
        JSONObject().put("card", card).put("condition", good.key)
            .put("files", JSONArray().put(JSONObject().put("name", "foto.jpg").put("bytes", content.toByteArray().size).put("rotation", 90)))
    }

    private fun Session.bad() = damaged(good).map { it.card }

    private fun photo(of: Session, card: Int) = of.photo(Spot(card), good).readText()

    @Test
    fun `refazer troca a foto`() {
        take(1, "antiga")
        take(1, "nova")
        assertEquals("nova", photo(session, 1))
        assertEquals(setOf("001-boa", "sessao.json"), folder.list()!!.toSet())
    }

    @Test
    fun `refazer que falha na troca devolve a antiga na hora`() {
        take(1, "antiga")
        disk.refuses = { from, _ -> from.name == "gravando" }
        repeat(2) { assertThrows(IllegalStateException::class.java) { take(1, "nova") } }
        assertEquals("antiga", photo(session, 1))
        assertEquals("antiga", photo(reopen(), 1))
    }

    @Test
    fun `antiga que nao volta espera, e nenhuma tentativa a apaga`() {
        take(1, "antiga")
        // Nada mais entra no lugar da carta: nem a nova, nem a antiga de volta.
        disk.refuses = { _, to -> to.name == "001-boa" }
        repeat(3) { assertThrows(IllegalStateException::class.java) { take(1, "nova") } }
        assertEquals("antiga", File(folder, "trocando-001-boa/foto.jpg").readText())
        // Abrir de novo ainda com o disco ruim também não apaga.
        assertFalse(reopen().isTaken(1, good))
        assertEquals("antiga", File(folder, "trocando-001-boa/foto.jpg").readText())
        disk.refuses = { _, _ -> false }
        assertEquals("antiga", photo(reopen(), 1))
    }

    @Test
    fun `registro que nao grava nao muda o que a tela diz`() {
        take(1, "foto")
        disk.refuses = { _, to -> to.name == "sessao.json" }
        assertThrows(IllegalStateException::class.java) { session.setCopied(good) }
        assertFalse(session.wasCopied(good))
        assertThrows(IllegalStateException::class.java) { session.second = Condition.DIM }
        assertNull(session.second)
        disk.refuses = { _, _ -> false }
        session.setCopied(good)
        assertTrue(session.wasCopied(good) && reopen().wasCopied(good))
        // Foto nova depois da cópia: a cópia deixa de valer.
        take(2, "outra")
        assertFalse(session.wasCopied(good))
    }

    private fun packed(): Pair<File, List<Packed>> {
        take(1, "foto da primeira")
        take(2, "foto da segunda")
        val copy = temp.newFile("copia.zip")
        return copy to session.pack(good, copy.outputStream()) {}
    }

    private fun verify(copy: File, expected: List<Packed>) = RandomAccessFile(copy, "r").use { Session.verify(it.channel, expected) {} }

    @Test
    fun `copia inteira passa`() {
        val (copy, list) = packed()
        verify(copy, list)
        java.util.zip.ZipFile(copy).use { zip -> assertEquals(list.map { it.name }, zip.entries().toList().map { it.name }) }
    }

    @Test
    fun `copia cortada em qualquer ponto do fim nao passa`() {
        val (copy, list) = packed()
        val bytes = copy.readBytes()
        for (cut in 1..400) {
            copy.writeBytes(bytes.copyOf(bytes.size - cut))
            assertThrows("cortada em $cut", Exception::class.java) { verify(copy, list) }
        }
    }

    @Test
    fun `copia com um byte trocado nao passa`() {
        val (copy, list) = packed()
        val bytes = copy.readBytes()
        val at = String(bytes, Charsets.ISO_8859_1).indexOf("foto da segunda")
        bytes[at] = 'F'.code.toByte()
        copy.writeBytes(bytes)
        assertThrows(Exception::class.java) { verify(copy, list) }
    }

    @Test
    fun `captura sem a foto, ou com ela cortada, aparece para refazer`() {
        for (card in 1..4) take(card, "foto $card")
        assertEquals(emptyList<Int>(), session.bad())
        session.photo(Spot(1), good).delete()
        session.photo(Spot(2), good).writeText("fo")
        File(folder, "003-boa/captura.json").writeText("{")
        assertEquals(listOf(1, 2, 3), session.bad())
    }

    @Test
    fun `sessao com fotos e sem registro nao vira sessao nova`() {
        take(1, "foto")
        File(folder, "sessao.json").writeText("{ estragado")
        assertThrows(Exception::class.java) { reopen() }
        File(folder, "sessao.json").delete()
        assertThrows(Exception::class.java) { reopen() }
        assertTrue(File(folder, "001-boa/foto.jpg").exists())
    }

    @Test
    fun `pular tem volta e a marca fica depois de apagar`() {
        take(1, "foto")
        session.setSkipped(2, good)
        assertEquals(3, session.next(good))
        session.unskip(2, good)
        assertEquals(2, session.next(good))
        session.setSkipped(2, good)
        session.erase(good)
        assertTrue(session.isSkipped(2, good) && !session.isTaken(1, good))
        assertTrue(reopen().isSkipped(2, good))
    }

    @Test
    fun `revisao pendente sobrevive a fechar`() {
        val pile = session.piles.first()
        for (card in session.cardsOf(pile)) take(card, "foto")
        assertEquals(pile.key, reopen().pendingReview(good)?.key)
        session.setReviewed(pile, good)
        assertNull(reopen().pendingReview(good))
        for (card in 1..session.cards) session.setSkipped(card, good)
        // Tudo gravado, e a última pilha por rever: o ensaio ainda não acabou.
        assertEquals(0, session.half)
        session.piles.forEach { session.setReviewed(it, good) }
        assertEquals(2, session.half)
    }

    @Test
    fun `apagar tudo que para no meio nao deixa sessao estragada`() {
        take(1, "foto")
        disk.refuses = { _, to -> to.name.startsWith("apagando-") }
        assertThrows(IllegalStateException::class.java) { session.eraseAll() }
        assertNotNull(reopen())
        // O nome já trocado, e o aplicativo fechou antes de apagar.
        folder.renameTo(File(folder.parentFile, "apagando-x"))
        assertNull(Session.open(temp.root, Round.PILOT, disk))
        assertEquals(0, File(temp.root, "ensaio").list()!!.size)
    }

    @Test
    fun `amostra cobre as condicoes e as pilhas`() {
        val test = Session.start(temp.root, Round.TEST, Recipe.SMALL, disk)
        test.second = Condition.DIM
        for (condition in test.conditions) for (card in 1..test.cards) {
            test.record(Spot(card), condition) { place ->
                File(place, "foto.jpg").writeText("foto")
                JSONObject().put("card", card).put("files", JSONArray().put(JSONObject().put("name", "foto.jpg").put("bytes", 4)))
            }
        }
        val names = test.sample(20).map { it.first.name }
        assertEquals(minOf(20, 2 * test.cards), names.toSet().size)
        for (condition in test.conditions) {
            val piles = names.filter { it.endsWith(condition.key) }.map { test.place(it.take(3).toInt()).first.key }.toSet()
            assertEquals("pilhas em ${condition.key}", test.piles.map { it.key }.toSet(), piles)
        }
    }

    @Test
    fun `fechar ao criar a sessao nao impede comecar`() {
        val folder = File(temp.root, "ensaio/20261227-100000").apply { mkdirs() }
        File(folder, "sessao.json.novo").writeText("{")
        assertNull(Session.open(temp.root, Round.PILOT, disk))
        // Com uma foto dentro, a pasta nunca é tida por vazia.
        File(folder, "001-boa").mkdirs()
        assertThrows(IllegalStateException::class.java) { Session.open(temp.root, Round.PILOT, disk) }
    }

    @Test
    fun `fotos novas pulam grupos e nao encostam nas do teste`() {
        val test = Session.start(temp.root, Round.TEST, Recipe.FULL, disk)
        take(1, "das 120", test)
        val before = File(temp.root, "teste").walk().filter { it.isFile }.associate { it.path to it.readText() }
        val fresh = Session.start(temp.root, Round.FRESH, Recipe.FULL, disk)
        assertEquals(listOf(10, 4, 10, 4, 4, 4, 4), fresh.piles.map { it.size })
        assertEquals(40, fresh.cards)
        assertEquals(Recipe.FULL, fresh.recipe(Spot(36)))
        assertEquals(Recipe.TILT, fresh.recipe(Spot(37)))

        // O primeiro grupo pela metade pede revisão; os outros, pulados inteiros, não.
        take(1, "nova", fresh)
        fresh.skipRest(fresh.piles[0], good)
        assertEquals(11, fresh.next(good))
        assertEquals("old-number", fresh.pendingReview(good)?.key)
        fresh.setReviewed(fresh.piles[0], good)
        fresh.piles.drop(1).forEach { fresh.skipRest(it, good) }
        val again = Session.open(temp.root, Round.FRESH, disk)!!
        assertEquals(2, again.half)
        assertEquals("nova", photo(again, 1))
        assertEquals(1, again.countTaken(good))
        assertEquals(before, File(temp.root, "teste").walk().filter { it.isFile }.associate { it.path to it.readText() })
    }

    @Test
    fun `mesa clara tem a receita da troca e leva o teste do leitor na copia`() {
        val light = Session.start(temp.root, Round.LIGHT, Recipe.FULL, disk)
        assertEquals(listOf(4, 3), light.piles.map { it.size })
        assertEquals(listOf(Recipe.FULL, Recipe.SWAP), listOf(4, 5).map { light.recipe(Spot(it)) })
        take(1, "clara", light)
        Session.reading(temp.root).writeText("tempos e textos")
        fun names(of: Session) = of.pack(good, java.io.ByteArrayOutputStream()) {}.map { it.name.substringAfter("/") }
        assertTrue("leitura.txt" in names(light))
        take(1, "das 120")
        assertTrue("leitura.txt" !in names(session))
        // O arquivo do teste ao lado das pastas não confunde quem abre as sessões.
        assertEquals(1, Session.open(temp.root, Round.LIGHT, disk)!!.countTaken(good))
    }

    @Test
    fun `dois toques seguidos nao trocam a carta da foto`() {
        val desk = Desk(1)
        assertNull("a câmera ainda abre", desk.take())
        desk.release(2)
        // Voltar uma, com a carta 2 na tela, e Capturar antes de a volta acabar.
        val back = desk.take()
        assertEquals(2, back)
        assertNull("Capturar não vale enquanto Voltar não acaba", desk.take())
        desk.release(back!! - 1)
        // O toque leva a carta que estava na tela, e o que mudar depois não a alcança.
        val shot = desk.take()
        assertEquals(1, shot)
        assertNull(desk.take())
        take(1, "foto da 1")
        take(2, "foto da 2")
        take(shot!!, "nova da 1")
        assertEquals("nova da 1", photo(session, 1))
        assertEquals("foto da 2", photo(session, 2))
    }

    @Test
    fun `foto fora do lugar conta como problema e impede apagar`() {
        for (card in 1..session.cards) take(card, "foto $card")
        session.piles.forEach { session.setReviewed(it, good) }
        assertTrue(session.isDone(good))
        disk.refuses = { _, to -> to.name == "001-boa" }
        assertThrows(IllegalStateException::class.java) { take(1, "nova") }
        for (now in listOf(session, reopen())) {
            assertEquals(listOf(1), now.bad())
            assertFalse(now.isDone(good))
            assertThrows(IllegalStateException::class.java) { now.erase(good) }
        }
        assertEquals("foto 1", File(folder, "trocando-001-boa/foto.jpg").readText())
        disk.refuses = { _, _ -> false }
        File(folder, "002-boa/captura.json").delete()
        assertEquals(listOf(2), reopen().bad())
        take(2, "refeita")
        assertEquals(emptyList<Int>(), session.bad())
    }

    /** Uma captura que ficou pela metade: tem a foto, e não tem o registro. */
    private fun half(name: String, content: String) = File(folder, name).run {
        mkdirs()
        File(this, "foto.jpg").writeText(content)
    }

    @Test
    fun `duas pela metade ficam as duas ate a nova entrar`() {
        take(2, "outra")
        half("trocando-001-boa", "da antiga")
        half("001-boa", "do lugar")
        repeat(2) {
            assertEquals(listOf(1), reopen().bad())
            assertEquals("da antiga", File(folder, "trocando-001-boa/foto.jpg").readText())
            assertEquals("do lugar", File(folder, "001-boa/foto.jpg").readText())
        }
        disk.refuses = { from, _ -> from.name == "gravando" }
        assertThrows(IllegalStateException::class.java) { take(1, "nova") }
        assertEquals("da antiga", File(folder, "trocando-001-boa/foto.jpg").readText())
        assertEquals("do lugar", File(folder, "001-boa/foto.jpg").readText())
        disk.refuses = { _, _ -> false }
        take(1, "nova")
        assertEquals("nova", photo(reopen(), 1))
        assertEquals(setOf("001-boa", "002-boa", "sessao.json"), folder.list()!!.toSet())
    }

    @Test
    fun `antiga inteira e a do lugar sem registro ficam as duas`() {
        take(1, "antiga")
        assertTrue(File(folder, "001-boa").renameTo(File(folder, "trocando-001-boa")))
        half("001-boa", "do lugar")
        repeat(2) {
            assertEquals(listOf(1), reopen().bad())
            assertEquals("antiga", File(folder, "trocando-001-boa/foto.jpg").readText())
            assertEquals("do lugar", File(folder, "001-boa/foto.jpg").readText())
        }
    }

    @Test
    fun `anterior que nao se apaga nao volta por cima da ultima`() {
        take(1, "primeira")
        disk.keeps = { it.name == "trocando-001-boa" }
        take(1, "segunda")
        // A terceira não entra: numa queda no meio, a primeira tomaria o lugar da segunda.
        assertThrows(IllegalStateException::class.java) { take(1, "terceira") }
        assertEquals("segunda", photo(session, 1))
        assertEquals("segunda", photo(reopen(), 1))
        disk.keeps = { false }
        take(1, "terceira")
        assertEquals("terceira", photo(reopen(), 1))
        assertEquals(setOf("001-boa", "sessao.json"), folder.list()!!.toSet())
    }

    @Test
    fun `tres pela metade ainda se refazem`() {
        take(2, "outra")
        for (name in listOf("trocando-001-boa", "sobra-1-001-boa", "001-boa")) half(name, name)
        assertEquals(listOf(1), reopen().bad())
        take(1, "nova")
        assertEquals("nova", photo(reopen(), 1))
        assertEquals(emptyList<Int>(), reopen().bad())
        assertEquals(setOf("001-boa", "002-boa", "sessao.json"), folder.list()!!.toSet())
    }

    @Test
    fun `queda entre a foto refeita entrar e a limpeza nao apaga sobra sozinha`() {
        take(1, "nova")
        half("trocando-001-boa", "uma")
        half("sobra-1-001-boa", "outra")
        assertEquals(listOf(1), reopen().bad())
        assertEquals("nova", photo(session, 1))
        assertEquals("outra", File(folder, "sobra-1-001-boa/foto.jpg").readText())
        take(1, "de novo")
        assertEquals(emptyList<Int>(), reopen().bad())
        assertEquals("de novo", photo(session, 1))
        assertEquals(setOf("001-boa", "sessao.json"), folder.list()!!.toSet())
    }

    @Test
    fun `foto nova cortada nao troca a antiga`() {
        take(1, "antiga")
        assertThrows(IllegalStateException::class.java) {
            session.record(Spot(1), good) { place ->
                File(place, "foto.jpg").writeText("cort")
                JSONObject().put("card", 1).put("files", JSONArray().put(JSONObject().put("name", "foto.jpg").put("bytes", 400)))
            }
        }
        assertEquals("antiga", photo(session, 1))
        assertEquals(emptyList<Int>(), session.bad())
    }

    @Test
    fun `foto cortada durante a troca nao apaga a antiga`() {
        take(1, "antiga")
        disk.afterMove = { if (it.name == "001-boa") File(it, "foto.jpg").writeText("n") }
        assertThrows(IllegalStateException::class.java) { take(1, "nova") }
        disk.afterMove = {}
        assertEquals(listOf(1), reopen().bad())
        assertEquals("antiga", File(folder, "trocando-001-boa/foto.jpg").readText())
        take(1, "nova")
        assertEquals("nova", photo(reopen(), 1))
    }

    @Test
    fun `com sobra ao lado a mais velha nao toma o lugar`() {
        take(1, "velha")
        assertTrue(File(folder, "001-boa").renameTo(File(folder, "trocando-001-boa")))
        // A mais nova, com o registro que não se leu, saiu do lugar, e o aplicativo fechou.
        half("sobra-1-001-boa", "mais nova")
        repeat(2) {
            assertEquals(listOf(1), reopen().bad())
            assertEquals("velha", File(folder, "trocando-001-boa/foto.jpg").readText())
            assertEquals("mais nova", File(folder, "sobra-1-001-boa/foto.jpg").readText())
        }
        take(1, "refeita")
        assertEquals("refeita", photo(reopen(), 1))
        assertEquals(setOf("001-boa", "sessao.json"), folder.list()!!.toSet())
    }

    @Test
    fun `sobra com registro que nao se le espera a pessoa`() {
        take(1, "refeita")
        half("sobra-1-001-boa", "de antes")
        File(folder, "sobra-1-001-boa/captura.json").writeText("{")
        assertEquals(listOf(1), reopen().bad())
        assertEquals("de antes", File(folder, "sobra-1-001-boa/foto.jpg").readText())
    }

    @Test
    fun `pasta que nao se le interrompe a copia`() {
        take(1, "foto")
        for (name in listOf(folder.name, "001-boa")) {
            disk.hides = { it.name == name }
            assertThrows(IllegalStateException::class.java) { session.pack(good, java.io.ByteArrayOutputStream()) {} }
        }
    }

    @Test
    fun `foto que some antes da lista interrompe a copia`() {
        take(1, "foto")
        take(2, "outra")
        assertTrue(File(folder, "002-boa/foto.jpg").delete())
        assertThrows(IllegalStateException::class.java) { session.pack(good, java.io.ByteArrayOutputStream()) {} }
    }

    @Test
    fun `registro que some interrompe a copia`() {
        take(1, "foto")
        take(2, "outra")
        assertTrue(File(folder, "002-boa/captura.json").delete())
        assertThrows(IllegalStateException::class.java) { session.pack(good, java.io.ByteArrayOutputStream()) {} }
    }

    @Test
    fun `carta com pasta que nao se le conta como problema`() {
        take(1, "foto")
        take(2, "outra")
        disk.hides = { it.name == "002-boa" }
        assertEquals(listOf(2), session.bad())
    }

    @Test
    fun `foto que some depois de listada interrompe a copia`() {
        take(1, "foto")
        disk.afterList = { if (it.name == "001-boa") assertTrue(File(it, "foto.jpg").delete()) }
        assertThrows(java.io.IOException::class.java) { session.pack(good, java.io.ByteArrayOutputStream()) {} }
    }

    @Test
    fun `marca de pulada que nao se apaga segura o apagar`() {
        take(1, "foto")
        File(folder, "001-boa.pulada").createNewFile()
        disk.keeps = { it.name == "001-boa.pulada" }
        assertThrows(IllegalStateException::class.java) { session.erase(good) }
        assertFalse(session.wasErased(good))
        assertEquals("foto", photo(session, 1))
    }

    @Test
    fun `gravada vale mais que pulada`() {
        take(1, "foto")
        File(folder, "001-boa.pulada").createNewFile()
        assertTrue(session.isTaken(1, good) && !session.isSkipped(1, good))
        session.erase(good)
        assertFalse(session.isSkipped(1, good))
    }

    @Test
    fun `apagar que deixa sobra diz que sobrou, tambem ao reabrir`() {
        take(1, "foto")
        disk.keeps = { it.name == "001-boa" }
        assertThrows(IllegalStateException::class.java) { session.erase(good) }
        assertTrue(session.hasLeftovers(good) && reopen().hasLeftovers(good))
        disk.keeps = { false }
        session.erase(good)
        assertFalse(session.hasLeftovers(good))
    }

    @Test
    fun `tempos que nao se apagam seguram a troca`() {
        take(1, "antiga")
        session.timings.writeText("medidos")
        disk.keeps = { it.name == "tempos.txt" }
        assertThrows(IllegalStateException::class.java) { take(1, "nova") }
        assertEquals("antiga", photo(session, 1))
    }

    @Test
    fun `copia so em pasta do aparelho`() {
        assertTrue(isLocal("com.android.externalstorage.documents") && isLocal("com.android.providers.downloads.documents"))
        for (owner in listOf(null, "", "com.google.android.apps.docs.storage", "com.microsoft.skydrive.content.StorageAccessProvider", "ensaio.nuvem")) {
            assertFalse("$owner", isLocal(owner))
        }
    }

    @Test
    fun `foto nova invalida os tempos`() {
        take(1, "foto")
        session.timings.writeText("medidos")
        take(2, "outra")
        assertFalse(session.timings.exists())
    }

    // ---------- cartas inéditas e fotos extras ----------

    private fun unseen() = Session.start(temp.root, Round.UNSEEN, Recipe.FULL, disk)
    private fun reopenUnseen() = Session.open(temp.root, Round.UNSEEN, disk)!!
    private val home get() = File(temp.root, "ineditas").listFiles()!!.single()

    private fun Session.shoot(spot: Spot, content: String) = record(spot, good) { place ->
        File(place, "foto.jpg").writeText(content)
        JSONObject().put("card", spot.card).put("position", spot.position)
            .put("files", JSONArray().put(JSONObject().put("name", "foto.jpg").put("bytes", content.toByteArray().size).put("rotation", 90)))
    }

    private fun Session.read(spot: Spot) = photo(spot, good).readText()
    private fun Session.names() = pack(good, java.io.ByteArrayOutputStream()) {}.map { it.name.substringAfter("/") }.toSet()

    @Test
    fun `ineditas tem os grupos pedidos`() {
        val session = unseen()
        assertEquals(listOf(10, 8, 5, 4, 5, 5), session.piles.map { it.size })
        assertEquals(37, session.cards)
        assertEquals(session.cards, session.piles.sumOf { it.size })
        assertEquals(Recipe.FULL, session.recipe(Spot(1)))
        assertEquals(Recipe.EXTRA, session.recipe(Spot(1, 2)))
        assertEquals(listOf(10, 8, 5, 4, 5, 5), reopenUnseen().piles.map { it.size })
    }

    @Test
    fun `seis fotos por carta, e as extras nao mudam o andamento`() {
        val session = unseen()
        assertNull("sem a principal não há extra", session.nextExtra(1, good))
        assertThrows(IllegalStateException::class.java) { session.shoot(Spot(1, 2), "extra") }
        session.shoot(Spot(1), "principal")
        for (position in 2..6) {
            assertEquals(Spot(1, position), session.nextExtra(1, good))
            session.shoot(Spot(1, position), "extra $position")
            assertEquals(2, session.next(good))
        }
        assertNull(session.nextExtra(1, good))
        val again = reopenUnseen()
        assertEquals((1..6).map { Spot(1, it) }, again.shotsOf(1, good))
        assertEquals(1, again.countTaken(good))
        assertEquals(5, again.countExtras(good))
        assertEquals("extra 4", again.read(Spot(1, 4)))
        assertEquals(6, again.names().count { it.endsWith("/foto.jpg") })
    }

    @Test
    fun `refazer ou apagar uma extra nao mexe nas outras`() {
        val session = unseen()
        for (position in 1..4) session.shoot(Spot(1, position), "foto $position")
        session.shoot(Spot(1, 3), "refeita")
        session.removeExtra(Spot(1, 2), good)
        for (now in listOf(session, reopenUnseen())) {
            assertEquals(listOf(1, 3, 4), now.shotsOf(1, good).map { it.position })
            assertEquals(listOf("foto 1", "refeita", "foto 4"), listOf(1, 3, 4).map { now.read(Spot(1, it)) })
            assertEquals(emptyList<Spot>(), now.damaged(good))
            assertEquals(Spot(1, 2), now.nextExtra(1, good))
        }
        session.shoot(Spot(1), "principal refeita")
        assertEquals(listOf("principal refeita", "refeita", "foto 4"), listOf(1, 3, 4).map { session.read(Spot(1, it)) })
        assertThrows(IllegalStateException::class.java) { session.removeExtra(Spot(1), good) }
        assertEquals(setOf("001-boa", "001-3-boa", "001-4-boa", "sessao.json"), home.list()!!.toSet())
    }

    @Test
    fun `extra que nao entra devolve a anterior`() {
        val session = unseen()
        session.shoot(Spot(1), "principal")
        session.shoot(Spot(1, 2), "antiga")
        disk.refuses = { from, _ -> from.name == "gravando" }
        assertThrows(IllegalStateException::class.java) { session.shoot(Spot(1, 2), "nova") }
        disk.refuses = { _, to -> to.name == "001-2-boa" }
        assertThrows(IllegalStateException::class.java) { session.shoot(Spot(1, 2), "nova") }
        disk.refuses = { _, _ -> false }
        assertEquals("antiga", reopenUnseen().read(Spot(1, 2)))
        assertEquals("principal", reopenUnseen().read(Spot(1)))
    }

    @Test
    fun `extra com problema aparece, segura a copia e pode ser apagada`() {
        val session = unseen()
        session.shoot(Spot(1), "principal")
        session.shoot(Spot(1, 2), "extra")
        session.photo(Spot(1, 2), good).writeText("ex")
        assertEquals(listOf(Spot(1, 2)), session.damaged(good))
        assertThrows(IllegalStateException::class.java) { session.names() }
        session.removeExtra(Spot(1, 2), good)
        assertEquals(emptyList<Spot>(), session.damaged(good))
        assertEquals(setOf("sessao.json", "001-boa/captura.json", "001-boa/foto.jpg"), session.names())
    }

    @Test
    fun `fechar ao apagar uma extra nao a traz de volta nem a conta`() {
        val session = unseen()
        session.shoot(Spot(1), "principal")
        session.shoot(Spot(1, 2), "extra")
        disk.keeps = { it.name.startsWith("apagando-") }
        session.removeExtra(Spot(1, 2), good)
        assertTrue(File(home, "apagando-1/foto.jpg").exists())
        assertEquals(emptyList<Spot>(), session.damaged(good))
        assertEquals(setOf("sessao.json", "001-boa/captura.json", "001-boa/foto.jpg"), session.names())
        disk.keeps = { false }
        assertEquals(listOf(Spot(1)), reopenUnseen().shotsOf(1, good))
        assertEquals(setOf("001-boa", "sessao.json"), home.list()!!.toSet())
    }

    @Test
    fun `envio no meio nao fecha nada, e foto depois dele volta a faltar enviar`() {
        val session = unseen()
        session.shoot(Spot(1), "uma")
        session.setCopied(good)
        for (now in listOf(session, reopenUnseen())) {
            assertTrue(now.wasCopied(good))
            assertEquals(2, now.next(good))
            assertEquals(0, now.half)
            assertFalse(now.isDone(good))
            assertFalse(now.isSkipped(2, good))
        }
        session.shoot(Spot(1, 2), "extra depois do envio")
        assertFalse(session.wasCopied(good) || reopenUnseen().wasCopied(good))
        assertTrue("001-2-boa/foto.jpg" in session.names())
    }

    @Test
    fun `registro que nao anota a falta de envio nao aceita a foto`() {
        val session = unseen()
        session.shoot(Spot(1), "uma")
        session.setCopied(good)
        disk.refuses = { _, to -> to.name == "sessao.json" }
        assertThrows(IllegalStateException::class.java) { session.shoot(Spot(1, 2), "extra") }
        assertTrue(session.wasCopied(good))
        assertEquals(listOf(Spot(1)), session.shotsOf(1, good))
    }

    @Test
    fun `aparelho que nao da a foto grava os quadros e anota`() {
        val luck = PhotoLuck()
        val bad = { throw OutOfMemoryError("sem memória") }
        // Com a foto oferecida, a primeira falha pede outra tentativa; uma que saia no meio zera a conta.
        assertThrows(OutOfMemoryError::class.java) { luck.take<String>(true, bad) }
        assertEquals("foto", luck.take(true) { "foto" })
        assertThrows(OutOfMemoryError::class.java) { luck.take<String>(true, bad) }
        assertNull(luck.take<String>(true, bad))
        assertEquals("sem memória", luck.error)
        assertEquals("foto", luck.take(true) { "foto" })
        assertNull(luck.error)
        assertNull("o aparelho nem oferece", PhotoLuck().take<String>(false, bad))

        val session = unseen()
        session.record(Spot(1), good) { place ->
            val files = JSONArray()
            for ((at, sharpness) in listOf(10.0, 30.0, 20.0).withIndex()) {
                val file = File(place, "ao-vivo-${at + 1}.jpg").apply { writeText("quadro ${at + 1}") }
                files.put(JSONObject().put("name", file.name).put("kind", "live").put("bytes", file.length()).put("rotation", 90).put("sharpness", sharpness))
            }
            writeStandIn(place, files)
            JSONObject().put("card", 1).put("photoError", luck.error ?: "sem foto").put("files", files)
        }
        assertEquals("quadro 2", session.read(Spot(1)))
        assertEquals(emptyList<Spot>(), session.damaged(good))
        assertEquals(90, session.rotation(Spot(1), good))
        assertTrue("001-boa/foto.jpg" in session.names())
    }

    @Test
    fun `gravacao antiga nao tem extras e nao muda ao abrir`() {
        take(1, "antiga")
        take(2, "outra")
        val before = folder.walk().filter { it.isFile }.associate { it.path to it.readText() }
        val again = reopen()
        assertNull(again.nextExtra(1, good))
        unseen().shoot(Spot(1), "inédita")
        assertEquals(before, folder.walk().filter { it.isFile }.associate { it.path to it.readText() })
    }

    // ---------- Leva 2 e a marca de proxy ----------

    private fun second() = Session.start(temp.root, Round.SECOND, Recipe.FULL, disk)
    private fun reopenSecond() = Session.open(temp.root, Round.SECOND, disk)!!
    private val leva get() = File(temp.root, "leva2").listFiles()!!.single()
    private val marks get() = File(leva, "marcas.json")

    @Test
    fun `leva 2 e uma fila de 40, com os zooms sugeridos`() {
        val session = second()
        assertEquals(listOf(40), session.piles.map { it.size })
        assertEquals(mapOf(1.0 to 20, 2.0 to 10, 3.0 to 10), (1..40).groupingBy { session.round.zoomFor(it)!! }.eachCount())
        assertEquals(listOf(1.0, 2.0, 2.0, 3.0), listOf(20, 21, 30, 31).map { session.round.zoomFor(it) })
        assertNull(Round.UNSEEN.zoomFor(1))
        assertEquals(listOf(40), reopenSecond().piles.map { it.size })
    }

    @Test
    fun `marcar e desmarcar fica no disco, e so no arquivo das marcas`() {
        val session = second()
        session.shoot(Spot(1), "uma")
        session.shoot(Spot(2), "outra")
        val others = { leva.walk().filter { it.isFile && it != marks }.associate { it.path to it.readText() } }
        val before = others()
        val size = marks.length()
        // Antes da foto, e depois dela.
        for (card in listOf(2, 40, 3)) session.setProxy(card, true)
        session.setProxy(40, false)
        for (now in listOf(session, reopenSecond())) assertEquals(listOf(2, 3), (1..40).filter(now::isProxy))
        assertEquals("só as gravadas", listOf(2), session.proxies(good))
        assertEquals("a marca mexeu em outro arquivo", before, others())
        assertEquals("o tamanho diz quantas são", size, marks.length())
        // Nem os outros arquivos falam dela.
        assertFalse(others().values.any { "proxy" in it.lowercase() || "marca" in it.lowercase() })
        session.shoot(Spot(2), "refeita")
        session.shoot(Spot(2, 2), "extra")
        assertTrue(session.isProxy(2))
    }

    @Test
    fun `marca depois do envio volta a faltar enviar, e a copia seguinte a leva`() {
        val session = second()
        session.shoot(Spot(1), "uma")
        assertTrue("sem marca nenhuma o arquivo também vai", "marcas.json" in session.names())
        session.setCopied(good)
        session.setProxy(1, false)
        assertTrue("nada mudou", session.wasCopied(good))
        session.setProxy(1, true)
        assertFalse(session.wasCopied(good) || reopenSecond().wasCopied(good))
        val copy = temp.newFile("copia.zip")
        verify(copy, session.pack(good, copy.outputStream()) {})
        java.util.zip.ZipFile(copy).use { zip ->
            val entry = zip.entries().toList().single { it.name.endsWith("/marcas.json") }
            assertEquals(marks.readText(), zip.getInputStream(entry).reader().readText())
        }
    }

    @Test
    fun `marca que nao grava nao muda o que a tela diz`() {
        val session = second()
        session.shoot(Spot(1), "uma")
        disk.refuses = { _, to -> to.name == "marcas.json" }
        assertThrows(IllegalStateException::class.java) { session.setProxy(1, true) }
        assertFalse(session.isProxy(1) || reopenSecond().isProxy(1))
        disk.refuses = { _, _ -> false }
        session.setProxy(1, true)
        assertTrue(session.isProxy(1) && reopenSecond().isProxy(1))
    }

    @Test
    fun `carta pulada nao deixa a marca para a proxima`() {
        val session = second()
        session.setProxy(1, true)
        session.setSkipped(1, good)
        assertFalse(session.isProxy(1))
        session.shoot(Spot(2), "gravada")
        session.setProxy(2, true)
        session.setSkipped(2, good)
        assertTrue("a gravada fica como estava", session.isProxy(2))
    }

    @Test
    fun `leva sem o arquivo das marcas, ou com ele estragado, nao abre por cima`() {
        second().shoot(Spot(1), "uma")
        val whole = marks.readText()
        for (bad in listOf("{", whole.replace("0", "2"), whole.replaceFirst("0", ""))) {
            marks.writeText(bad)
            assertThrows(bad, Exception::class.java) { reopenSecond() }
        }
        marks.delete()
        assertThrows(IllegalStateException::class.java) { reopenSecond() }
        marks.writeText(whole)
        assertEquals(1, reopenSecond().countTaken(good))
    }

    @Test
    fun `fechar ao criar a leva nao impede comecar`() {
        val folder = File(temp.root, "leva2/20261229-100000").apply { mkdirs() }
        for (name in listOf("marcas.json.novo", "marcas.json", "sessao.json.novo")) {
            File(folder, name).writeText("{")
            assertNull(Session.open(temp.root, Round.SECOND, disk))
        }
        File(folder, "001-boa").mkdirs()
        assertThrows(IllegalStateException::class.java) { Session.open(temp.root, Round.SECOND, disk) }
    }

    @Test
    fun `a leva 2 nao encosta nas gravacoes antigas, e elas nao tem marca`() {
        unseen().shoot(Spot(1), "inédita")
        val before = home.walk().filter { it.isFile }.associate { it.path to it.readText() }
        second().run { shoot(Spot(1), "nova"); setProxy(1, true) }
        val old = reopenUnseen()
        assertFalse(old.isProxy(1) || "marcas.json" in old.names())
        assertThrows(IllegalStateException::class.java) { old.setProxy(1, true) }
        assertEquals(before, home.walk().filter { it.isFile }.associate { it.path to it.readText() })
    }
}
