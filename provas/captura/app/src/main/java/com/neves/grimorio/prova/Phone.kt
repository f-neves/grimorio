package com.neves.grimorio.prova

import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import android.os.Build
import android.os.PowerManager
import java.io.File
import java.util.concurrent.TimeUnit

/** Roda um dos medidores do APK, num processo só dele, e devolve o que ele escreveu. */
fun runTool(context: Context, work: File, program: String, vararg args: String, more: Map<String, String> = emptyMap(), onStart: (Process) -> Unit = {}): String {
    val output = File(work, "saida.txt")
    val process = ProcessBuilder(File(context.applicationInfo.nativeLibraryDir, program).path, *args)
        .redirectErrorStream(true).redirectOutput(output)
        .apply { environment() += more }
        .start()
    onStart(process)
    if (!process.waitFor(240, TimeUnit.SECONDS)) {
        process.destroyForcibly()
        error("passou de 4 minutos. Até ali: ${output.readText().trim().takeLast(500)}")
    }
    val text = output.readText().trim()
    check(process.exitValue() == 0) { text.ifEmpty { "saída ${process.exitValue()}" } }
    return text
}

/** O aviso de calor do Android: é por ele que o celular segura a velocidade. */
fun heat(context: Context): String {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return "este Android não informa"
    val status = context.getSystemService(PowerManager::class.java).currentThermalStatus
    return listOf("nenhum", "leve", "moderado", "alto", "crítico", "emergência", "desligando").getOrElse(status) { "$status" }
}

/** Em graus, a da bateria: a única que todo aparelho informa. */
fun warmth(context: Context): String {
    val state = context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
    val tenths = state?.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, Int.MIN_VALUE) ?: Int.MIN_VALUE
    val plugged = state?.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) ?: 0
    return (if (tenths == Int.MIN_VALUE) "?" else "%.1f".format(tenths / 10.0)) + "°C" + if (plugged != 0) " no carregador" else ""
}
