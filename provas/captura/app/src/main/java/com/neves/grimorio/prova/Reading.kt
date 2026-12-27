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
    private val work = File(context.noBackupFilesDir, "leitura")
    private val texts = LinkedHashMap<String, List<String>>()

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
            for (runner in listOf(RUNNERS.first(), RUNNERS.last())) measure("uso", runner, USE_S)
            turns.forEach { measure("depois do uso", it, 0) }
            compare()
            line("Tempos em ms. primeira=até o nome/quadro inteiro. nome e inteiro=mediana/9 em 10/pior, sem a primeira. cada quadro=até o nome/quadro inteiro. partes=achar a carta+linhas do nome+nome+linhas do rodapé+rodapé.")
            return report.toString().also { text -> Session.reading(root).writeSynced { it.write(text.toByteArray()) } }
        } finally {
            work.deleteRecursively()
        }
    }

    private fun measure(phase: String, runner: Runner, seconds: Int) {
        val name = "$phase, ${runner.name}"
        tell(name)
        val before = "${warmth(context)}, ${heat(context)}"
        val result = runCatching {
            val said = runTool(context, work, runner.program, *MODELS.map { File(work, it).path }.toTypedArray(), File(work, FRAMES).path, "${runner.threads}", "$seconds").lines()
            val read = said.filter { it.startsWith("texto ") }
            // O motor tem de ler sempre o mesmo; se mudar entre uma vez e outra, a comparação mostra.
            if (read.isNotEmpty()) texts[name + if (name in texts) ", volta" else ""] = read
            said.filterNot { it.startsWith("texto ") }.reversed().joinToString("\n    ")
        }
        line("$name: calor=$before ${result.getOrElse { "NÃO RODOU, ${it.message ?: it}" }}")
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
                for ((folder, record) in session.sample(CARDS - used.size)) if (write(folder, record, out)) used += "${round.key}/${folder.name}"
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
        private const val USE_S = 90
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
