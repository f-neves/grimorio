package com.neves.grimorio.prova

import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.net.InetAddress
import java.net.Socket
import java.util.Base64
import java.util.concurrent.TimeUnit
import java.util.zip.ZipFile

/** O envio do aplicativo contra o `recebe.py` de verdade. Pede PYTHON, com cryptography e segno. */
class SendTest {
    @get:Rule val temp = TemporaryFolder()
    private val inbox by lazy { temp.newFolder("chegada") }
    private lateinit var server: Process
    private val lines by lazy { server.inputStream.bufferedReader() }

    @Before
    fun start() {
        val python = System.getenv("PYTHON")
        assumeTrue("sem PYTHON", python != null)
        server = ProcessBuilder(python, "../recebe.py", inbox.path, "--ip", "127.0.0.1", "--linhas").redirectError(ProcessBuilder.Redirect.INHERIT).start()
    }

    @After
    fun stop() {
        if (::server.isInitialized) server.destroyForcibly()
    }

    /** Espera um acontecimento do computador e devolve o texto dele. */
    private fun event(kind: String): String {
        while (true) {
            val line = checkNotNull(lines.readLine()) { "o programa fechou sem dizer $kind" }
            if (line.startsWith("$kind ")) return line.substringAfter(' ')
        }
    }

    /** O convite, sem a conferência do endereço: aqui o computador é a própria máquina. */
    private fun invite(text: String = event("CONVITE"), seal: (ByteArray) -> ByteArray = { it }, code: String? = null): Invite {
        val parts = text.split(":")
        return Invite(InetAddress.getByName(parts[2]), parts[3].toInt(), seal(Base64.getUrlDecoder().decode(parts[4])), code ?: parts[5])
    }

    private fun sender(invite: Invite) = Sender(invite) { Socket(invite.address, invite.port) }

    private fun session() = Session.start(temp.root, Round.PILOT, Recipe.SMALL).also { session ->
        for (card in 1..3) session.record(Spot(card), Condition.GOOD) { place ->
            val photo = ByteArray(400_000) { (it * card % 251).toByte() }
            File(place, "foto.jpg").writeBytes(photo)
            JSONObject().put("files", JSONArray().put(JSONObject().put("name", "foto.jpg").put("bytes", photo.size)))
        }
    }

    private fun Session.send(invite: Invite) = sender(invite).send(bytes(Condition.GOOD)) { out -> pack(Condition.GOOD, out) {} }

    @Test
    fun `chega inteiro, e o programa fecha`() {
        val session = session()
        val name = session.send(invite())
        assertEquals(listOf(name), inbox.list()!!.toList())
        ZipFile(File(inbox, name)).use { zip ->
            for (card in 1..3) {
                val entry = zip.entries().toList().single { it.name.endsWith("/00$card-boa/foto.jpg") }
                assertArrayEquals(session.photo(Spot(card), Condition.GOOD).readBytes(), zip.getInputStream(entry).readBytes())
            }
        }
        assertTrue(server.waitFor(10, TimeUnit.SECONDS))
    }

    @Test
    fun `a leva 2 chega com o arquivo das marcas, igual`() {
        val session = Session.start(temp.root, Round.SECOND, Recipe.FULL)
        session.record(Spot(1), Condition.GOOD) { place ->
            File(place, "foto.jpg").writeText("foto")
            JSONObject().put("files", JSONArray().put(JSONObject().put("name", "foto.jpg").put("bytes", 4)))
        }
        session.setProxy(1, true)
        val name = session.send(invite())
        val saved = File(temp.root, "leva2").walk().single { it.name == "marcas.json" }.readBytes()
        ZipFile(File(inbox, name)).use { zip ->
            assertArrayEquals(saved, zip.getInputStream(zip.entries().toList().single { it.name.endsWith("/marcas.json") }).readBytes())
        }
    }

    /** Tenta enviar com um convite que não vale, e confere que não se chegou a pedir as fotos. */
    private fun assertNothingSent(invite: Invite): Throwable {
        var isAsked = false
        val error = assertThrows(IOException::class.java) { sender(invite).send(1000) { isAsked = true } }
        assertFalse("saíram bytes de foto", isAsked)
        assertEquals(emptyList<String>(), inbox.list()!!.toList())
        return error
    }

    @Test
    fun `certificado de outro computador nao recebe um byte`() {
        val text = event("CONVITE")
        assertNothingSent(invite(text, seal = { it.clone().also { seal -> seal[31] = (seal[31] + 1).toByte() } }))
        // Nem o código saiu: ele ainda vale para quem tem o QR certo.
        session().send(invite(text))
    }

    @Test
    fun `codigo errado nao recebe um byte`() {
        val error = assertNothingSent(invite(code = "A".repeat(22)))
        assertTrue(error.message!!, error.message!!.contains("o código não é o deste QR"))
    }

    @Test
    fun `codigo usado nao vale de novo`() {
        val first = invite()
        session().send(first)
        val before = inbox.list()!!.toList()
        assertTrue(server.waitFor(10, TimeUnit.SECONDS))
        var isAsked = false
        assertThrows(IOException::class.java) { sender(first).send(1000) { isAsked = true } }
        assertFalse(isAsked)
        assertEquals(before, inbox.list()!!.toList())
    }

    @Test
    fun `queda no meio nao deixa nada, e o QR novo recebe`() {
        val session = session()
        assertThrows(IOException::class.java) {
            sender(invite()).send(1_000_000) { out ->
                out.write(ByteArray(300_000))
                throw IOException("o Wi-Fi caiu")
            }
        }
        val next = event("CONVITE")
        assertEquals(emptyList<String>(), inbox.list()!!.toList())
        session.send(invite(next))
        assertEquals(1, inbox.list()!!.size)
    }

    @Test
    fun `arquivo que nao e do aplicativo e recusado com o motivo`() {
        val error = assertThrows(Sender.Refused::class.java) { sender(invite()).send(100_000) { it.write(ByteArray(100_000)) } }
        assertTrue(error.message!!, error.message!!.contains("estragado"))
        event("CONVITE")
        assertEquals(emptyList<String>(), inbox.list()!!.toList())
    }

    @Test
    fun `QR so com endereco de casa`() {
        fun text(address: String, port: String = "50000") = "PROVA-CAPTURA:1:$address:$port:${"A".repeat(43)}:${"b".repeat(22)}"
        for (address in listOf("192.168.0.10", "10.1.2.3", "172.16.0.1", "172.31.9.9")) assertEquals(address, Invite.read(text(address)).address.hostAddress)
        val outside = listOf("8.8.8.8", "172.32.0.1", "192.169.0.1", "100.64.0.1", "127.0.0.1", "169.254.1.1", "0.0.0.0", "10.0.0.256")
        for (address in outside) assertThrows(address, IllegalStateException::class.java) { Invite.read(text(address)) }
        for (bad in listOf("", "https://exemplo.com", text("casa.local"), text("192.168.0.10", "0"), text("192.168.0.10", "70000"), text("192.168.0.10") + "x", text("192.168.0.10") + "\n")) {
            assertThrows(bad, IllegalStateException::class.java) { Invite.read(bad) }
        }
    }
}
