package com.neves.grimorio.prova

import android.annotation.SuppressLint
import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.ByteBuffer
import java.security.MessageDigest
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.Base64
import java.util.Timer
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLException
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509TrustManager
import kotlin.concurrent.schedule

/** O que o QR do computador diz: onde ele está, a impressão digital do certificado e o código deste envio. */
class Invite(val address: InetAddress, val port: Int, val seal: ByteArray, val code: String) {
    companion object {
        private val SHAPE = Regex("""PROVA-CAPTURA:1:(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3}):(\d{1,5}):([\w-]{43}):([\w-]{22})""")

        /** Falha com uma frase para a pessoa se o QR não é o nosso, ou se manda para fora de casa. */
        fun read(text: String): Invite {
            val parts = checkNotNull(SHAPE.matchEntire(text)) { "Este QR não é o do programa que recebe as fotos." }.groupValues
            val numbers = parts.subList(1, 5).map(String::toInt)
            val port = parts[5].toInt()
            check(isHome(numbers) && port in 1..65535) { "O endereço deste QR não é de uma rede de casa. Nada foi enviado." }
            // Dos quatro números, e não de um nome: não há o que perguntar à internet.
            val address = InetAddress.getByAddress(ByteArray(4) { numbers[it].toByte() })
            return Invite(address, port, Base64.getUrlDecoder().decode(parts[6]), parts[7])
        }

        /** As três faixas que nunca saem para a internet. */
        fun isHome(numbers: List<Int>) = numbers.all { it in 0..255 } &&
            (numbers[0] == 10 || (numbers[0] == 172 && numbers[1] in 16..31) || (numbers[0] == 192 && numbers[1] == 168))
    }
}

/**
 * Um envio: a conversa está descrita no `recebe.py`. O certificado tem de ser o do QR, e o computador
 * tem de aceitar o código antes de sair o primeiro byte de foto.
 */
class Sender(private val invite: Invite, private val connect: () -> Socket) {
    /** Quando desistir, se nada andar até lá. Nenhuma leitura ou escrita passa disto. */
    @Volatile private var closeAt = 0L

    private fun allow(seconds: Long) {
        closeAt = System.nanoTime() + seconds * 1_000_000_000
    }

    /** Devolve o nome que o computador deu ao arquivo, depois de ele conferir tudo. */
    fun send(expected: Long, write: (OutputStream) -> Unit): String = connect().use { plain ->
        allow(30)
        val watch = Timer(true)
        watch.schedule(1_000, 1_000) { if (System.nanoTime() - closeAt > 0) runCatching { plain.close() } }
        try {
            send(secure(plain), expected, write)
        } finally {
            watch.cancel()
        }
    }

    private fun secure(plain: Socket): SSLSocket {
        val context = SSLContext.getInstance("TLSv1.3").apply { init(null, arrayOf(Seal(invite.seal)), null) }
        val socket = context.socketFactory.createSocket(plain, invite.address.hostAddress, invite.port, true) as SSLSocket
        socket.enabledProtocols = arrayOf("TLSv1.3")
        try {
            socket.startHandshake()
        } catch (e: SSLException) {
            throw IOException("quem respondeu não é o computador do QR. Nada foi enviado", e)
        }
        return socket
    }

    private fun send(socket: SSLSocket, expected: Long, write: (OutputStream) -> Unit): String {
        val out = socket.outputStream
        out.write("GRIMORIO1 ${invite.code} $expected\n".toByteArray())
        out.flush()
        if (answer(socket.inputStream) != "OK") throw IOException("não entendi a resposta do computador")
        val sum = try {
            val parts = Parts(out)
            write(parts)
            parts.finish()
        } catch (e: IOException) {
            // O computador pode ter dito por que parou.
            allow(5)
            val reason = runCatching { answer(socket.inputStream) }.exceptionOrNull()
            throw if (reason is Refused) reason else IOException("a conexão com o computador caiu", e)
        }
        // Ele ainda confere foto por foto. A resposta que vale traz a soma do que ele recebeu.
        allow(600)
        val name = answer(socket.inputStream).removePrefix("OK $sum ")
        if (!NAME.matches(name)) throw IOException("o computador não confirmou o que recebeu")
        return name
    }

    class Refused(reason: String) : IOException(reason)

    private fun answer(input: InputStream): String {
        val bytes = ByteArrayOutputStream()
        while (true) {
            val byte = input.read()
            if (byte < 0) throw IOException("o computador fechou a conexão")
            if (byte == '\n'.code) break
            bytes.write(byte)
            if (bytes.size() > 500) throw IOException("não entendi a resposta do computador")
        }
        val line = String(bytes.toByteArray(), Charsets.UTF_8)
        if (line.startsWith("NO ")) throw Refused("o computador recusou: ${line.substring(3)}")
        if (line != "OK" && !line.startsWith("OK ")) throw IOException("não entendi a resposta do computador")
        return line
    }

    /** Manda em pedaços com o tamanho na frente. Fechar não fecha a conexão: falta o fim e a resposta. */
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
            out.write(ByteBuffer.allocate(4 + 8 + 32).putInt(0).putLong(total).put(sum).array())
            out.flush()
            return sum.joinToString("") { "%02x".format(it) }
        }
    }

    /** Só o certificado cuja impressão digital veio no QR. Nenhum outro, nem os que o Android conhece. */
    @SuppressLint("CustomX509TrustManager")
    private class Seal(private val seal: ByteArray) : X509TrustManager {
        override fun checkServerTrusted(chain: Array<X509Certificate>, authType: String) {
            val found = MessageDigest.getInstance("SHA-256").digest(chain[0].encoded)
            if (!MessageDigest.isEqual(found, seal)) throw CertificateException("este não é o computador do QR")
        }

        override fun checkClientTrusted(chain: Array<X509Certificate>, authType: String) = throw CertificateException("aqui só se liga para o computador")
        override fun getAcceptedIssuers() = emptyArray<X509Certificate>()
    }

    private companion object {
        val NAME = Regex("""prova-captura-wifi-[\w-]+\.zip""")
    }
}

/** A rede de casa, e só ela: a conexão nasce presa ao Wi-Fi, e os dados móveis não servem de saída. */
class HomeNetwork(context: Context) {
    private val manager = context.getSystemService(ConnectivityManager::class.java)

    /** O Wi-Fi ligado, ou uma frase para a pessoa. */
    @Suppress("DEPRECATION") // A lista de agora é o que se quer, e não avisos de mudança.
    fun find(): Network {
        check(Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) { "O envio pelo Wi-Fi precisa do Android 10 ou mais novo. Use o cabo." }
        val networks = manager.allNetworks.mapNotNull { network -> manager.getNetworkCapabilities(network)?.let { network to it } }
        check(networks.none { it.second.hasTransport(NetworkCapabilities.TRANSPORT_VPN) }) { "Há uma VPN ligada neste celular. Desligue-a para enviar." }
        return checkNotNull(networks.firstOrNull { it.second.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) }) {
            "O Wi-Fi está desligado ou sem rede. Ligue-o na mesma rede do computador. As fotos nunca vão pelos dados móveis."
        }.first
    }

    /** Liga para o computador do QR, se ele estiver nesta mesma rede, sem passar por roteador nenhum. */
    fun connect(invite: Invite): Socket {
        val network = find()
        val routes = manager.getLinkProperties(network)?.routes.orEmpty()
        // A rota mais estreita é a que o Android usa. Ela tem de ser direta.
        val route = routes.filter { it.matches(invite.address) }.maxByOrNull { it.destination.prefixLength }
        val isNear = route != null && !route.isDefaultRoute && route.gateway.let { it == null || it.isAnyLocalAddress }
        check(isNear) { "O computador do QR não está na mesma rede Wi-Fi deste celular." }
        val socket = network.socketFactory.createSocket()
        try {
            socket.connect(InetSocketAddress(invite.address, invite.port), 10_000)
        } catch (e: IOException) {
            socket.close()
            throw IOException("não achei o computador. Confira se a janela do QR está aberta e se o Windows deixou o Python receber conexões em redes privadas", e)
        }
        return socket
    }
}
