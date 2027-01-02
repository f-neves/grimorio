package com.neves.grimorio.dev

import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.File
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.file.Files
import java.security.KeyStore
import java.security.MessageDigest
import java.util.Base64
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicBoolean
import java.util.zip.ZipInputStream
import javax.net.ssl.KeyManagerFactory
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLServerSocket
import javax.net.ssl.SSLSocket
import kotlin.concurrent.thread
import org.junit.AfterClass
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** O envio contra um computador de mentira, nesta máquina, com imagens inventadas. */
class SenderTest {
  /** O que o computador ouviu e como respondeu. */
  private class Talk(val socket: SSLSocket) {
    val input = DataInputStream(socket.inputStream)
    val line = generateSequence { input.read().takeIf { it > 0 && it != '\n'.code } }.map { it.toChar() }.joinToString("")
    lateinit var data: ByteArray

    fun say(text: String) = socket.outputStream.run { write("$text\n".toByteArray()); flush() }

    /** Recebe tudo, e devolve a soma. */
    fun take(): String {
      val all = ByteArrayOutputStream()
      while (true) {
        val length = input.readInt()
        if (length == 0) break
        all.write(ByteArray(length).also(input::readFully))
      }
      data = all.toByteArray()
      val sum = MessageDigest.getInstance("SHA-256").digest(data)
      assertEquals(data.size.toLong(), input.readLong())
      assertTrue(sum.contentEquals(ByteArray(32).also(input::readFully)))
      return sum.joinToString("") { "%02x".format(it) }
    }
  }

  /** Um envio. Devolve quantas chegaram, ou o nome da falha. */
  private fun send(
    ids: List<String> = listOf("a", "b"),
    seal: String = SEAL,
    act: (Sender) -> Unit = {},
    progress: (Long, Long) -> Unit = { _, _ -> },
    computer: (Talk) -> Unit,
  ): String {
    val server = CONTEXT.serverSocketFactory.createServerSocket(0, 1, HOME) as SSLServerSocket
    val side = thread(isDaemon = true) { runCatching { (server.accept() as SSLSocket).use { computer(Talk(it)) } } }
    try {
      val sender = Sender(InetSocketAddress(HOME, server.localPort), "127.0.0.1", server.localPort, seal, "codigo")
      act(sender)
      return try {
        sender.send(FOLDER, ids, { Socket() }, progress).toString()
      } catch (fault: SendFault) {
        fault.name
      }
    } finally {
      // O que o computador ouviu só se confere depois de ele acabar.
      server.close()
      side.join(5_000)
    }
  }

  @Test
  fun everythingArrives() {
    var line = ""
    val found = mutableMapOf<String, ByteArray>()
    var last = 0L to 1L
    val answer = send(progress = { sent, total -> last = sent to total }) { talk ->
      line = talk.line
      talk.say("OK")
      val sum = talk.take()
      ZipInputStream(talk.data.inputStream()).use { zip -> while (true) found[(zip.nextEntry ?: break).name] = zip.readBytes() }
      talk.say("OK $sum 2")
    }
    assertEquals("2", answer)
    val files = FOLDER.listFiles()!!.filter { it.name[0] in "ab" }
    val total = files.sumOf { it.length() }
    assertEquals("GRIMORIO-IMAGENS1 codigo $total", line)
    assertEquals(total to total, last)
    assertEquals(files.map { it.name }.toSet(), found.keys)
    files.forEach { assertTrue(it.name, it.readBytes().contentEquals(found[it.name])) }
  }

  @Test
  fun anotherCertificateGetsNothing() {
    val isHeard = AtomicBoolean()
    val other = Base64.getUrlEncoder().withoutPadding().encodeToString(ByteArray(32))
    assertEquals("NotTheOne", send(seal = other) { isHeard.set(it.line.isNotEmpty()) })
    assertEquals(false, isHeard.get())
  }

  @Test
  fun theComputerSaysNo() {
    assertEquals("Refused", send { it.say("NO other o código não é o deste QR") })
    assertEquals("ComputerFull", send { it.say("NO full falta espaço") })
    assertEquals("Refused", send { it.say("OK"); it.take(); it.say("NO other estragada") })
    assertEquals("ComputerFull", send { it.say("OK"); it.input.readInt(); it.say("NO full o disco encheu"); it.input.readBytes() })
  }

  @Test
  fun aFallBeforeTheEndIsNotAFallAfterIt() {
    assertEquals("Dropped", send { })
    assertEquals("Dropped", send { it.say("OK"); it.input.readInt() })
    assertEquals("Unsure", send { it.say("OK"); it.take() })
    // A soma e a conta têm de ser as do que saiu.
    assertEquals("Unsure", send { it.say("OK"); it.take(); it.say("OK ${"0".repeat(64)} 2") })
    assertEquals("Unsure", send { it.say("OK"); val sum = it.take(); it.say("OK $sum 1") })
    assertEquals("Unsure", send { it.say("OK"); it.take(); it.say("2") })
  }

  @Test
  fun stoppingAlwaysAnswers() {
    assertEquals("Stopped", send(act = { it.stop("Stopped"); it.stop("Dropped") }) { })
    lateinit var own: Sender
    assertEquals("Dropped", send(act = { own = it }) { own.stop("Dropped"); Thread.sleep(500) })
    assertEquals("Unsure", send(act = { own = it }) { it.say("OK"); it.take(); own.stop("Stopped"); Thread.sleep(500) })
  }

  @Test
  fun whatCannotBeReadStopsBeforeTheComputerKnows() {
    val isCalled = CountDownLatch(1)
    assertEquals("Unreadable", send(ids = listOf("a", "sumiu")) { isCalled.countDown() })
    assertEquals(1, isCalled.count)
  }

  @Test
  fun nobodyThere() {
    val port = Socket().use { it.bind(InetSocketAddress(HOME, 0)); it.localPort }
    val sender = Sender(InetSocketAddress(HOME, port), "127.0.0.1", port, SEAL, "codigo")
    val fault = runCatching { sender.send(FOLDER, listOf("a"), { Socket() }) { _, _ -> } }.exceptionOrNull()
    assertEquals("NotFound", (fault as SendFault).name)
  }

  companion object {
    private val HOME = InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1))
    private val FOLDER: File = Files.createTempDirectory("grimorio-envio").toFile().apply {
      for ((at, id) in listOf("a", "b").withIndex()) {
        File(this, "$id.jpg").writeBytes(ByteArray(3_000_000 + at) { (it * 31 + at).toByte() })
        File(this, "$id.json").writeText("""{"why":"Doubt"}""")
      }
    }

    /** Um certificado feito agora: nenhuma chave fica no repositório. */
    private val KEYS: KeyStore = File(FOLDER, "chaves.p12").let { file ->
      val tool = File(System.getProperty("java.home"), "bin/keytool").path
      val made = ProcessBuilder(
        tool, "-genkeypair", "-alias", "um", "-keyalg", "EC", "-groupname", "secp256r1", "-dname", "CN=Grimorio",
        "-storetype", "PKCS12", "-keystore", file.path, "-storepass", PASS, "-keypass", PASS,
      ).redirectErrorStream(true).start()
      val said = made.inputStream.bufferedReader().readText()
      check(made.waitFor() == 0) { said }
      KeyStore.getInstance("PKCS12").apply { file.inputStream().use { load(it, PASS.toCharArray()) } }
    }
    private const val PASS = "de-teste"
    private val SEAL: String = MessageDigest.getInstance("SHA-256").digest(KEYS.getCertificate("um").encoded)
      .let { Base64.getUrlEncoder().withoutPadding().encodeToString(it) }
    private val CONTEXT: SSLContext = SSLContext.getInstance("TLSv1.3").apply {
      val keys = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm()).apply { init(KEYS, PASS.toCharArray()) }
      init(keys.keyManagers, null, null)
    }

    @AfterClass
    @JvmStatic
    fun clean() {
      FOLDER.deleteRecursively()
    }
  }
}
