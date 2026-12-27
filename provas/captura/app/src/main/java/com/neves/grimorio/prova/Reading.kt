package com.neves.grimorio.prova

import android.content.Context
import android.graphics.BitmapFactory
import android.os.Build
import org.json.JSONObject
import org.opencv.android.OpenCVLoader
import org.opencv.android.Utils
import org.opencv.core.Core
import org.opencv.core.Mat
import org.opencv.imgproc.Imgproc
import java.io.File
import java.io.OutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Roda neste aparelho o leitor inteiro, com um motor e com o outro, nas mesmas fotos: primeiro com
 * o celular frio, depois de uns minutos de uso. Só lê as fotos. Saem tempos e textos.
 */
class Reading(private val context: Context, private val root: File, private val tell: (String) -> Unit) {
    private val report = StringBuilder()
    private val work = File(context.noBackupFilesDir, FOLDER)
    private val texts = LinkedHashMap<String, List<String>>()

    @Volatile private var isStopped = false
    @Volatile private var hasLeft = false
    @Volatile private var tool: Process? = null

    /** A tela saiu da frente: o Android pode segurar o aplicativo, e a medida dessa hora não vale. */
    fun left() {
        hasLeft = true
    }

    /** Para no passo em que está. O que já foi medido fica guardado. */
    fun stop() {
        isStopped = true
        tool?.destroyForcibly()
    }

    fun run(): String {
        check(OpenCVLoader.initLocal()) { "o OpenCV não carregou" }
        work.deleteRecursively()
        check(work.mkdirs()) { "não consegui criar a pasta da medida" }
        try {
            line("PROVA CAPTURA, LEITOR")
            line("${Build.MANUFACTURER} ${Build.MODEL} · Android ${Build.VERSION.RELEASE} · ${Runtime.getRuntime().availableProcessors()} núcleos · ${BuildConfig.VERSION_NAME}")
            for (name in MODELS) context.assets.open("modelos/$name").use { from -> File(work, name).outputStream().use(from::copyTo) }
            line("fotos: ${frames().joinToString(" ")}")
            // Ida e volta (A B C C B A): se o celular esquentar no caminho, o atraso cai igual em todos.
            val turns = RUNNERS + RUNNERS.reversed()
            turns.forEach { measure("frio", it, 0) }
            // Também de ida e volta: quem vem depois pega o celular mais quente.
            val pair = listOf(RUNNERS.first(), RUNNERS.last())
            (pair + pair.reversed()).forEach { measure("uso", it, USE_S) }
            turns.forEach { measure("depois do uso", it, 0) }
            compare()
            line("Tempos em ms. primeira=até o nome/quadro inteiro. nome e inteiro=mediana/9 em 10/pior, sem a primeira. cada quadro=até o nome/quadro inteiro. partes=achar a carta+linhas do nome+nome+linhas do rodapé+rodapé.")
            line("O tract pede larguras fixas: completa o recorte até um múltiplo de 160 e, numa largura nova, prepara o plano dentro do tempo daquele quadro (planos_novos). Por isso ele também pode ler um texto um pouco diferente.")
            save("")
            return report.toString()
        } finally {
            work.deleteRecursively()
        }
    }

    private fun measure(phase: String, runner: Runner, seconds: Int) {
        check(!isStopped) { STOPPED }
        val name = "$phase, ${runner.name}"
        tell(name)
        hasLeft = false
        val before = "${warmth(context)}, ${heat(context)}"
        val result = runCatching {
            val said = runTool(context, work, runner.program, *MODELS.map { File(work, it).path }.toTypedArray(), File(work, FRAMES).path, "${runner.threads}", "$seconds") {
                tool = it
                // O Parar pode ter chegado antes de o programa existir.
                if (isStopped) it.destroyForcibly()
            }.lines()
            val read = said.filter { it.startsWith("texto ") }
            // O motor tem de ler sempre o mesmo; se mudar entre uma vez e outra, a comparação mostra.
            if (read.isNotEmpty()) texts[name + if (name in texts) ", volta" else ""] = read
            said.filterNot { it.startsWith("texto ") }.reversed().joinToString("\n    ")
        }
        check(!isStopped) { STOPPED }
        line("$name: calor=$before ${if (hasLeft) "A TELA SAIU, não vale. " else ""}${result.getOrElse { "NÃO RODOU, ${it.message ?: it}" }}")
        save("INCOMPLETO: o teste não chegou ao fim.\n")
    }

    /** A cada passo, ao lado e com troca de nome: uma queda perde só a medida em curso. */
    private fun save(ending: String) {
        val place = Session.reading(root)
        val draft = File(place.path + ".novo")
        draft.writeSynced { it.write((report.toString() + ending).toByteArray()) }
        check(draft.renameTo(place)) { "não consegui guardar o resultado" }
    }

    /** Os textos do primeiro, e onde algum dos outros leu diferente. */
    private fun compare() {
        val (first, expected) = texts.entries.firstOrNull() ?: return
        line("textos de $first:")
        expected.forEach(::line)
        var differ = 0
        for ((name, read) in texts) {
            for (one in read - expected.toSet()) {
                differ++
                line("DIFERENTE em $name: $one")
            }
        }
        line("textos diferentes entre as ${texts.size} leituras: $differ")
    }

    private fun line(content: String) {
        report.append(content).append('\n')
    }

    /** Escreve os quadros abertos, em pé e em cor, e diz de que capturas vieram. */
    private fun frames(): List<String> {
        val used = ArrayList<String>()
        File(work, FRAMES).outputStream().buffered(1 shl 16).use { out ->
            for (round in listOf(Round.TEST, Round.FRESH, Round.PILOT, Round.LIGHT)) {
                if (used.size == CARDS) break
                // Uma gravação que não abre não impede o teste com as outras.
                val session = runCatching { Session.open(root, round) }.getOrNull() ?: continue
                // Pede de sobra: a captura que não abre dá lugar à seguinte.
                for ((folder, record) in session.sample(2 * CARDS)) {
                    if (used.size == CARDS) break
                    val name = "${round.key}/${folder.name}"
                    if (runCatching { write(folder, record, out) }.getOrDefault(false)) used += name else line("não abriu: $name")
                }
            }
        }
        check(used.isNotEmpty()) { "não há fotos neste celular para o leitor ler" }
        return used
    }

    private fun write(folder: File, record: JSONObject, out: OutputStream): Boolean {
        val files = record.getJSONArray("files")
        val entry = (0 until files.length()).map(files::getJSONObject).firstOrNull { it.getString("name") == LIVE } ?: return false
        val bitmap = BitmapFactory.decodeFile(File(folder, LIVE).path) ?: return false
        val color = Mat()
        Utils.bitmapToMat(bitmap, color)
        bitmap.recycle()
        Imgproc.cvtColor(color, color, Imgproc.COLOR_RGBA2BGR)
        val upright = Mat()
        when (entry.getInt("rotation")) {
            90 -> Core.rotate(color, upright, Core.ROTATE_90_CLOCKWISE)
            180 -> Core.rotate(color, upright, Core.ROTATE_180)
            270 -> Core.rotate(color, upright, Core.ROTATE_90_COUNTERCLOCKWISE)
            else -> color.copyTo(upright)
        }
        color.release()
        val bytes = ByteArray(upright.cols() * upright.rows() * 3)
        upright.get(0, 0, bytes)
        out.write(ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putInt(upright.cols()).putInt(upright.rows()).array())
        out.write(bytes)
        upright.release()
        return true
    }

    private class Runner(val name: String, val program: String, val threads: Int)

    companion object {
        /** Quantas capturas o teste lê. */
        const val CARDS = 12
        const val STOPPED = "o teste foi parado"

        /** Os quadros abertos não ficam no aparelho: se o aplicativo fechou no meio, saem ao abrir de novo. */
        fun clean(context: Context) = File(context.noBackupFilesDir, FOLDER).deleteRecursively()

        private const val FOLDER = "leitura"
        private const val USE_S = 45
        private const val LIVE = "ao-vivo-2.jpg"
        private const val FRAMES = "quadros.bin"
        private val MODELS = listOf("achar.onnx", "leitor.onnx", "letras.txt")

        // O nome e o rodapé andam juntos: são duas filas, e a conta de threads é de cada uma.
        private val RUNNERS = listOf(
            Runner("rten, 2 threads", "libleitura.so", 1),
            Runner("rten, 4 threads", "libleitura.so", 2),
            Runner("tract, 2 threads", "libleitura_tract.so", 1),
        )
    }
}
