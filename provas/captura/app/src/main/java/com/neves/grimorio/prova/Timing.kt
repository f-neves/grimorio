package com.neves.grimorio.prova

import android.content.Context
import android.graphics.BitmapFactory
import android.os.Build
import android.os.PowerManager
import androidx.camera.core.ImageProxy
import org.json.JSONObject
import org.opencv.android.OpenCVLoader
import org.opencv.android.Utils
import org.opencv.core.Core
import org.opencv.core.CvType
import org.opencv.core.Mat
import org.opencv.core.Point
import org.opencv.core.Size
import org.opencv.imgproc.Imgproc
import java.io.File
import java.io.OutputStream
import java.util.concurrent.TimeUnit

/**
 * Mede neste aparelho o que o produto faria: achar a carta, recortar, ler e procurar a arte.
 * Sai só número. Uma medida que falha diz por quê e não derruba as outras.
 */
class Timing(private val context: Context, private val session: Session, private val rig: CameraRig, private val tell: (String) -> Unit) {
    private val report = StringBuilder()
    private val work = File(context.noBackupFilesDir, "medida")

    fun run(): String {
        check(OpenCVLoader.initLocal()) { "o OpenCV não carregou" }
        work.deleteRecursively()
        check(work.mkdirs()) { "não consegui criar a pasta da medida" }
        try {
            line("PROVA CAPTURA, TEMPOS")
            line("${Build.MANUFACTURER} ${Build.MODEL} · Android ${Build.VERSION.RELEASE} · ${Runtime.getRuntime().availableProcessors()} núcleos · ${BuildConfig.VERSION_NAME}")
            line("calor antes: ${heat()}")
            measure("Câmera com busca do contorno") { stream() }
            measure("Contorno e recortes") { crops() }
            for ((name, model) in listOf("Leitor (small)" to "leitor", "Leitor (tiny)" to "leitor-pequeno")) {
                for (threads in THREADS) measure("$name, rten, $threads thread(s), por linha") { net(RTEN, model, STRIPS, STRIP, 40, threads) }
                measure("$name, tract, 1 thread, por linha") { net(TRACT, model, STRIPS, STRIP, 40, 1) }
            }
            for (threads in THREADS) measure("Rede da arte, rten, $threads thread(s)") { net(RTEN, "arte", CARDS, CARD, 20, threads) }
            measure("Rede da arte, tract, 1 thread") { net(TRACT, "arte", CARDS, CARD, 20, 1) }
            for (vectors in listOf(49_423, 100_000)) measure("Busca em $vectors artes") { meter(RTEN, 1, "busca", "$vectors", "30") }
            line("calor depois: ${heat()}")
            line("Tempos em ms. pico_kb é a memória só daquele passo.")
            return report.toString().also { session.timings.writeText(it) }
        } finally {
            work.deleteRecursively()
        }
    }

    private fun measure(name: String, job: () -> String) {
        tell(name)
        line("$name: " + runCatching(job).getOrElse { "NÃO RODOU, ${it.message ?: it}" })
    }

    private fun line(content: String) {
        report.append(content).append('\n')
    }

    private fun stream(): String {
        val times = ArrayList<Double>()
        val start = System.nanoTime()
        val count = rig.stream(STREAM_MS) { image -> times += took { CardFinder.findCard(upright(image)) } }
        return "%.1f quadros/s, ".format((count * 1e9) / (System.nanoTime() - start)) + summary(times)
    }

    private fun crops(): String {
        val sample = session.sample(20)
        check(sample.isNotEmpty()) { "não há captura" }
        val find = sortedMapOf<String, ArrayList<Double>>()
        val strip = ArrayList<Double>()
        val whole = ArrayList<Double>()
        var found = 0
        File(work, STRIPS).outputStream().buffered().use { strips ->
            File(work, CARDS).outputStream().buffered().use { cards ->
                for ((folder, record) in sample) {
                    for (name in listOf("ao-vivo-1.jpg", "alta-1.jpg")) {
                        val gray = open(folder, record, name) ?: continue
                        var quad: List<Point>? = null
                        find.getOrPut("${gray.cols()}x${gray.rows()}", ::ArrayList) += took { quad = CardFinder.findCard(gray) }
                        if (quad != null) found++
                        // Sem contorno, vale a imagem inteira: o tempo do recorte é o mesmo.
                        val corners = quad ?: listOf(Point(0.0, 0.0), Point(gray.cols().toDouble(), 0.0), Point(gray.cols().toDouble(), gray.rows().toDouble()), Point(0.0, gray.rows().toDouble()))
                        for ((x, y, w, h) in BANDS) strip += took { write(CardFinder.part(gray, corners, x, y, w, h, STRIP), strips) }
                        whole += took { write(CardFinder.part(gray, corners, 0.0, 0.0, 1.0, 1.0, CARD), cards) }
                        gray.release()
                    }
                }
            }
        }
        return "achou $found de ${find.values.sumOf { it.size }}" +
            find.entries.joinToString("") { (size, times) -> "\n  contorno em $size: ${summary(times)}" } +
            "\n  uma faixa de texto: ${summary(strip)}\n  a carta inteira: ${summary(whole)}"
    }

    private fun net(engine: String, model: String, inputs: String, size: Size, laps: Int, threads: Int): String {
        val file = File(work, "$model.onnx")
        if (!file.exists()) context.assets.open("modelos/$model.onnx").use { from -> file.outputStream().use(from::copyTo) }
        return meter(engine, threads, "rede", file.path, File(work, inputs).path, "${size.height.toInt()}", "${size.width.toInt()}", "$laps")
    }

    private fun meter(engine: String, threads: Int, vararg args: String): String {
        val program = File(context.applicationInfo.nativeLibraryDir, engine).path
        val output = File(work, "saida.txt")
        val process = ProcessBuilder(program, *args).redirectErrorStream(true).redirectOutput(output)
            // O rten não olha o RAYON_NUM_THREADS. O medidor diz quantas threads houve de fato.
            .apply { environment()["RTEN_NUM_THREADS"] = "$threads" }
            .start()
        if (!process.waitFor(120, TimeUnit.SECONDS)) {
            process.destroyForcibly()
            error("passou de 2 minutos")
        }
        val text = output.readText().trim()
        check(process.exitValue() == 0) { text.ifEmpty { "saída ${process.exitValue()}" } }
        return text
    }

    /** Um arquivo da captura, em cinza e em pé. */
    private fun open(folder: File, record: JSONObject, name: String): Mat? {
        val files = record.getJSONArray("files")
        val entry = (0 until files.length()).map(files::getJSONObject).firstOrNull { it.getString("name") == name } ?: return null
        val bitmap = BitmapFactory.decodeFile(File(folder, name).path) ?: return null
        val color = Mat()
        Utils.bitmapToMat(bitmap, color)
        bitmap.recycle()
        Imgproc.cvtColor(color, color, Imgproc.COLOR_RGBA2GRAY)
        return turn(color, entry.getInt("rotation"))
    }

    private fun upright(image: ImageProxy): Mat {
        val plane = image.planes[0]
        return turn(Mat(image.height, image.width, CvType.CV_8UC1, plane.buffer, plane.rowStride.toLong()), image.imageInfo.rotationDegrees)
    }

    private fun turn(from: Mat, rotation: Int): Mat {
        val out = Mat()
        when (rotation) {
            90 -> Core.rotate(from, out, Core.ROTATE_90_CLOCKWISE)
            180 -> Core.rotate(from, out, Core.ROTATE_180)
            270 -> Core.rotate(from, out, Core.ROTATE_90_COUNTERCLOCKWISE)
            else -> from.copyTo(out)
        }
        from.release()
        return out
    }

    /** As redes pedem três canais. Em cinza, os três são iguais. */
    private fun write(gray: Mat, out: OutputStream) {
        val bytes = ByteArray(gray.total().toInt())
        gray.get(0, 0, bytes)
        gray.release()
        repeat(3) { out.write(bytes) }
    }

    private fun heat(): String {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return "este Android não informa"
        val status = context.getSystemService(PowerManager::class.java).currentThermalStatus
        return listOf("nenhum", "leve", "moderado", "alto", "crítico", "emergência", "desligando").getOrElse(status) { "$status" }
    }

    private inline fun took(job: () -> Unit): Double {
        val start = System.nanoTime()
        job()
        return (System.nanoTime() - start) / 1e6
    }

    private fun summary(times: List<Double>): String {
        if (times.isEmpty()) return "nenhuma vez"
        val sorted = times.sorted()
        return "mediana=%.1f pior=%.1f vezes=%d".format(sorted[sorted.size / 2], sorted.last(), sorted.size)
    }

    private companion object {
        const val STREAM_MS = 30_000L
        const val RTEN = "libmedidor.so"
        const val TRACT = "libmedidor_tract.so"
        const val STRIPS = "faixas.bin"
        const val CARDS = "cartas.bin"

        // O que cada rede pede, largura por altura.
        val STRIP = Size(320.0, 48.0)
        val CARD = Size(320.0, 448.0)

        // Uma, e quantas o leitor poderia usar sem disputar com a câmera.
        val THREADS = listOf(1, 4)

        // Nome e as duas linhas do rodapé, em fração da carta: esquerda, topo, largura e altura.
        val BANDS = listOf(listOf(0.04, 0.03, 0.72, 0.075), listOf(0.04, 0.925, 0.30, 0.022), listOf(0.04, 0.945, 0.30, 0.022))
    }
}
