package com.neves.grimorio.dev

import android.annotation.SuppressLint
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.Socket
import java.net.SocketAddress
import java.nio.ByteBuffer
import java.security.MessageDigest
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.Base64
import java.util.Timer
import java.util.zip.CRC32
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509TrustManager
import kotlin.concurrent.schedule

/** O envio não deu. O nome é o de um `SendFault` do Rust, e a tela tem a frase de cada um. */
open class SendFault(val name: String) : Exception(name)

/**
 * Um envio das imagens guardadas ao computador do QR. O certificado tem de ser o do QR, e o computador
 * tem de aceitar o código antes de sair o primeiro byte de imagem. Nada se apaga daqui. A conversa, em
 * TLS 1.3:
 *
 *     celular:    GRIMORIO-IMAGENS1 <código> <tamanho aproximado>\n
 *     computador: OK\n, ou NO <full ou other> <motivo>\n
 *     celular:    um zip em pedaços [4 bytes de tamanho][conteúdo], um tamanho 0, o total (8 bytes) e o SHA-256
 *     computador: OK <SHA-256 do que recebeu> <quantas imagens>\n, só depois de conferir tudo e guardar
 */
class Sender(private val address: SocketAddress, private val host: String, private val port: Int, seal: String, private val code: String) {
  private val seal = Seal(Base64.getUrlDecoder().decode(seal))

  private enum class Stage { CHECK, CONNECT, TALK, WHOLE }

  /** Até onde se chegou: é o que diz o que um erro quer dizer. */
  private var stage = Stage.CHECK

  /** Quando desistir, se nada andar até lá. Nenhuma leitura ou escrita passa disto. */
  @Volatile private var closeAt = 0L
  private val lock = Any()
  private var plain: Socket? = null
  private var stopped: String? = null

  /** Para o envio, de qualquer thread. `why` é o `SendFault` que ele dá, se ainda não tinha saído tudo. */
  fun stop(why: String) = synchronized(lock) {
    if (stopped == null) stopped = why
    runCatching { plain?.close() }
    Unit
  }

  /**
   * Manda a imagem e a nota de cada `ids`, e devolve quantas imagens o computador guardou. `open` dá uma
   * conexão por ligar, já presa à rede de casa. `progress` ouve quantos bytes já saíram, e de quantos.
   */
  fun send(folder: File, ids: List<String>, open: () -> Socket, progress: (Long, Long) -> Unit): Int {
    val watch = Timer(true)
    try {
      val files = ids.flatMap { id -> listOf("jpg", "json").map { Piece(File(folder, "$id.$it")) } }
      stage = Stage.CONNECT
      allow(30)
      val socket = open()
      synchronized(lock) {
        plain = socket
        if (stopped != null) throw IOException()
      }
      watch.schedule(1_000, 1_000) { if (System.nanoTime() - closeAt > 0) runCatching { socket.close() } }
      socket.connect(address, CONNECT_MS)
      stage = Stage.TALK
      val count = talk(secure(socket), files, progress)
      if (count != ids.size) throw IOException()
      return count
    } catch (fault: SendFault) {
      throw fault
    } catch (error: Throwable) {
      throw SendFault(synchronized(lock) { nameOf(stopped) })
    } finally {
      watch.cancel()
      synchronized(lock) { runCatching { plain?.close() } }
    }
  }

  private fun nameOf(stopped: String?) = when {
    // O computador já pode ter tudo.
    stage == Stage.WHOLE -> "Unsure"
    stopped != null -> stopped
    seal.isOther -> "NotTheOne"
    stage == Stage.CHECK -> "Unreadable"
    stage == Stage.CONNECT -> "NotFound"
    else -> "Dropped"
  }

  private fun allow(seconds: Long) {
    closeAt = System.nanoTime() + seconds * 1_000_000_000
  }

  private fun secure(plain: Socket): SSLSocket {
    val context = SSLContext.getInstance("TLSv1.3").apply { init(null, arrayOf(seal), null) }
    val socket = context.socketFactory.createSocket(plain, host, port, true) as SSLSocket
    socket.enabledProtocols = arrayOf("TLSv1.3")
    socket.startHandshake()
    return socket
  }

  private fun talk(socket: SSLSocket, files: List<Piece>, progress: (Long, Long) -> Unit): Int {
    val out = socket.outputStream
    val total = files.sumOf { it.size }
    out.write("GRIMORIO-IMAGENS1 $code $total\n".toByteArray())
    out.flush()
    if (answer(socket.inputStream) != "OK") throw IOException()
    val sum = try {
      val parts = Parts(out)
      pack(files, parts) { progress(it, total) }
      parts.finish()
    } catch (error: IOException) {
      // O computador pode ter dito por que parou.
      allow(5)
      runCatching { answer(socket.inputStream) }.exceptionOrNull().let { if (it is SendFault) throw it }
      throw error
    }
    allow(120)
    val said = answer(socket.inputStream)
    // Sem a soma do que saiu, não é a confirmação.
    if (!said.startsWith("OK $sum ")) throw IOException()
    return said.removePrefix("OK $sum ").toInt()
  }

  private fun pack(files: List<Piece>, out: OutputStream, progress: (Long) -> Unit) {
    val bytes = ByteArray(1 shl 16)
    var done = 0L
    // Sem fechar: o fim do zip não é o fim da conversa.
    val zip = ZipOutputStream(out)
    for (piece in files) {
      zip.putNextEntry(piece.entry())
      piece.file.inputStream().use {
        while (true) {
          val count = it.read(bytes)
          if (count < 0) break
          zip.write(bytes, 0, count)
          done += count
          progress(done)
        }
      }
      // Se o arquivo mudou desde a conferência, falha aqui.
      zip.closeEntry()
    }
    zip.finish()
  }

  private fun answer(input: InputStream): String {
    val bytes = ByteArrayOutputStream()
    while (true) {
      val byte = input.read()
      if (byte < 0) throw IOException()
      if (byte == '\n'.code) break
      bytes.write(byte)
      if (bytes.size() > 500) throw IOException()
    }
    val line = String(bytes.toByteArray(), Charsets.UTF_8)
    if (line.startsWith("NO full ")) throw SendFault("ComputerFull")
    if (line.startsWith("NO ")) throw SendFault("Refused")
    return line
  }

  /** Um arquivo, lido inteiro uma vez antes de ligar: o que não se lê não pode parar o envio no meio. */
  private class Piece(val file: File) {
    val size: Long
    private val sum = CRC32()

    init {
      val bytes = ByteArray(1 shl 16)
      var total = 0L
      file.inputStream().use {
        while (true) {
          val count = it.read(bytes)
          if (count < 0) break
          sum.update(bytes, 0, count)
          total += count
        }
      }
      size = total
    }

    /** Sem comprimir: é JPEG. */
    fun entry() = ZipEntry(file.name).also {
      it.method = ZipEntry.STORED
      it.size = size
      it.crc = sum.value
    }
  }

  /** Manda em pedaços com o tamanho na frente. */
  private inner class Parts(private val out: OutputStream) : OutputStream() {
    private val digest = MessageDigest.getInstance("SHA-256")
    private val buffer = ByteBuffer.allocate(4 + (1 shl 16))
    private var total = 0L

    init {
      buffer.position(4)
    }

    override fun write(byte: Int) = write(byteArrayOf(byte.toByte()), 0, 1)

    override fun write(bytes: ByteArray, from: Int, length: Int) {
      var at = from
      while (at < from + length) {
        val count = minOf(buffer.remaining(), from + length - at)
        buffer.put(bytes, at, count)
        at += count
        if (!buffer.hasRemaining()) push()
      }
    }

    private fun push() {
      val length = buffer.position() - 4
      if (length == 0) return
      buffer.putInt(0, length)
      digest.update(buffer.array(), 4, length)
      out.write(buffer.array(), 0, 4 + length)
      total += length
      buffer.position(4)
      allow(30)
    }

    /** Fecha o envio e devolve a soma do que saiu. */
    fun finish(): String {
      push()
      val sum = digest.digest()
      stage = Stage.WHOLE
      out.write(ByteBuffer.allocate(4 + 8 + 32).putInt(0).putLong(total).put(sum).array())
      out.flush()
      return sum.joinToString("") { "%02x".format(it) }
    }
  }

  /** Só o certificado cuja impressão digital veio no QR. Nenhum outro, nem os que o Android conhece. */
  @SuppressLint("CustomX509TrustManager")
  private class Seal(private val seal: ByteArray) : X509TrustManager {
    /** Quem respondeu mostrou outro certificado. */
    @Volatile var isOther = false

    override fun checkServerTrusted(chain: Array<X509Certificate>, kind: String) {
      val found = MessageDigest.getInstance("SHA-256").digest(chain[0].encoded)
      if (MessageDigest.isEqual(found, seal)) return
      isOther = true
      throw CertificateException()
    }

    override fun checkClientTrusted(chain: Array<X509Certificate>, kind: String) = throw CertificateException()
    override fun getAcceptedIssuers() = emptyArray<X509Certificate>()
  }

  private companion object {
    const val CONNECT_MS = 10_000
  }
}
