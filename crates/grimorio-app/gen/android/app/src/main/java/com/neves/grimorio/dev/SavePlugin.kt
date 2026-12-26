package com.neves.grimorio.dev

import android.app.Activity
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import android.widget.Toast
import androidx.activity.result.ActivityResult
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import java.io.FileDescriptor
import java.io.FileOutputStream
import java.io.IOException
import kotlin.concurrent.thread

@InvokeArg
class SaveArgs {
  lateinit var name: String
  lateinit var mime: String
  lateinit var text: String
}

/** Grava um texto onde a pessoa escolher, no "Salvar como" do Android. Não precisa de permissão. */
@TauriPlugin
class SavePlugin(private val activity: Activity) : Plugin(activity) {
  /** Responde `true` se gravou, `false` se a pessoa desistiu, ou recusa com a frase para a tela. */
  @Command
  fun save(invoke: Invoke) {
    if (pending != null) return invoke.reject("Já há um arquivo sendo salvo.")
    try {
      val args = invoke.parseArgs(SaveArgs::class.java)
      val request = Intent(Intent.ACTION_CREATE_DOCUMENT)
        .addCategory(Intent.CATEGORY_OPENABLE)
        .setType(args.mime)
        .putExtra(Intent.EXTRA_TITLE, args.name)
      (activity as MainActivity).fileChooser.launch(request)
      pending = Pending(invoke, args.text)
    } catch (error: Exception) {
      invoke.reject("O Android não abriu a tela de salvar.")
    }
  }

  private class Pending(val invoke: Invoke, val text: String)

  /** O que havia no lugar escolhido antes de gravar. */
  private enum class Before { EMPTY, FILLED, UNKNOWN }

  companion object {
    private const val SETTLE_MS = 2_000L

    /** Do pedido até a resposta: um de cada vez. */
    @Volatile
    private var pending: Pending? = null

    @Volatile
    private var writer: Thread? = null

    /** A volta do seletor. Chega também à atividade que o Android refez depois de encerrar o processo. */
    fun chosen(context: Context, result: ActivityResult) {
      val file = result.data?.data.takeIf { result.resultCode == Activity.RESULT_OK }
      val files = context.contentResolver
      val request = pending
      if (request == null) {
        // O texto se perdeu com o processo. Do pedido só resta o arquivo que o seletor criou.
        if (file == null) return
        Toast.makeText(context, "O arquivo não foi salvo. Exporte de novo.", Toast.LENGTH_LONG).show()
        thread { if (look(files, file) == Before.EMPTY) delete(files, file) }
        return
      }
      if (file == null) {
        pending = null
        request.invoke.resolveObject(false)
        return
      }
      writer = thread {
        val problem = write(files, file, request.text)
        pending = null
        if (problem == null) request.invoke.resolveObject(true) else request.invoke.reject(problem)
      }
    }

    /** Volta quando a gravação em andamento acaba, ou quando o prazo acaba. */
    fun settle() {
      writer?.join(SETTLE_MS)
    }

    /** Grava por cima do que houver. Devolve a frase para a tela, se falhou. */
    private fun write(files: ContentResolver, file: Uri, text: String): String? {
      val before = look(files, file)
      var isOpen = false
      try {
        val bytes = text.toByteArray()
        val output = files.openFileDescriptor(file, "wt") ?: throw IOException("sem arquivo")
        output.use {
          isOpen = true
          FileOutputStream(it.fileDescriptor).write(bytes)
          confirm(it.fileDescriptor, bytes.size.toLong())
        }
        return null
      } catch (error: Exception) {
        val isFull = generateSequence<Throwable>(error) { it.cause }
          .any { it is ErrnoException && it.errno == OsConstants.ENOSPC }
        val why = if (isFull) "Falta espaço para salvar o arquivo." else "O lugar escolhido não aceitou o arquivo."
        // Só sai o que o seletor acabou de criar. O que já tinha conteúdo é da pessoa.
        val rest = when (before) {
          Before.EMPTY -> if (delete(files, file)) "" else " Ficou lá um arquivo incompleto, que você pode apagar."
          // Sem abrir, ele nem foi tocado.
          Before.FILLED -> if (isOpen) " O arquivo que já existia ficou incompleto." else ""
          Before.UNKNOWN -> " Pode ter ficado lá um arquivo incompleto."
        }
        return why + rest
      }
    }

    /** O erro de disco pode só aparecer aqui, e o `close` do Android não o conta. */
    private fun confirm(output: FileDescriptor, size: Long) {
      // O cano de um provedor não tem disco nem tamanho para conferir.
      val stat = Os.fstat(output)
      if (!OsConstants.S_ISREG(stat.st_mode)) return
      try {
        Os.fsync(output)
      } catch (error: ErrnoException) {
        // Há sistema de arquivos que não sabe fazer isto.
        if (error.errno != OsConstants.EINVAL && error.errno != OsConstants.ENOSYS) throw error
      }
      if (Os.fstat(output).st_size != size) throw IOException("tamanho diferente do pedido")
    }

    /** O tamanho que o provedor diz pode estar velho: o zero só vale se o arquivo o confirma. */
    private fun look(files: ContentResolver, file: Uri): Before = try {
      val said = files.query(file, arrayOf(OpenableColumns.SIZE), null, null, null)?.use {
        val column = it.getColumnIndex(OpenableColumns.SIZE)
        if (column >= 0 && it.moveToFirst() && !it.isNull(column)) it.getLong(column) else null
      }
      val size = if (said == 0L) files.openFileDescriptor(file, "r")?.use { it.statSize } else said
      when {
        size == null || size < 0 -> Before.UNKNOWN
        size == 0L -> Before.EMPTY
        else -> Before.FILLED
      }
    } catch (error: Exception) {
      Before.UNKNOWN
    }

    private fun delete(files: ContentResolver, file: Uri): Boolean = try {
      DocumentsContract.deleteDocument(files, file)
    } catch (error: Exception) {
      false
    }
  }
}
