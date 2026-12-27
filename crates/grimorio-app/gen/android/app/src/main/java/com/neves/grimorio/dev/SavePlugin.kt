package com.neves.grimorio.dev

import android.app.Activity
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import android.system.StructStat
import android.widget.Toast
import androidx.activity.result.ActivityResult
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import app.tauri.plugin.PluginManager
import java.io.FileDescriptor
import java.io.FileOutputStream
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

@InvokeArg
class SaveArgs {
  lateinit var name: String
  lateinit var mime: String
  lateinit var text: String
}

/** Grava um texto onde a pessoa escolher, no "Salvar como" do Android. Não precisa de permissão. */
@TauriPlugin
class SavePlugin(activity: Activity) : Plugin(activity) {
  /**
   * Responde `true` se gravou, `false` se a pessoa desistiu, ou recusa com a frase para a tela.
   * Um pedido por vez: quem garante é o lado em Rust, que sabe a ordem deles.
   */
  @Command
  fun save(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(SaveArgs::class.java)
      val chooser = Intent(Intent.ACTION_CREATE_DOCUMENT)
        .addCategory(Intent.CATEGORY_OPENABLE)
        .setType(args.mime)
        .putExtra(Intent.EXTRA_TITLE, args.name)
      // A atividade de agora: a que criou o plugin pode ter sido refeita.
      (PluginManager.activity as MainActivity).fileChooser.launch(chooser)
      request = Request(invoke, args.text)
    } catch (error: Exception) {
      invoke.reject("O Android não abriu a tela de salvar.")
    }
  }

  private class Request(private val invoke: Invoke, val text: String) {
    private val isAnswered = AtomicBoolean()
    private val expiry = Runnable { expire() }
    val signal = CancellationSignal()

    /** O provedor pode nunca responder, e o pedido seguinte precisa poder sair. */
    fun limit() {
      clock.postDelayed(expiry, WRITE_MS)
    }

    /** Só a primeira resposta conta. Sem frase, gravou. */
    fun answer(problem: String?) {
      if (!isAnswered.compareAndSet(false, true)) return
      // Senão o texto ficaria na memória até o fim do prazo.
      clock.removeCallbacks(expiry)
      if (problem == null) invoke.resolveObject(true) else invoke.reject(problem)
    }

    fun giveUp() = invoke.resolveObject(false)

    private fun expire() {
      answer("O lugar escolhido não respondeu. Pode ter ficado lá um arquivo incompleto.")
      signal.cancel()
    }
  }

  /** O que havia no lugar escolhido antes de gravar. */
  private enum class Before { EMPTY, FILLED, UNKNOWN }

  companion object {
    private const val SETTLE_MS = 2_000L
    private const val WRITE_MS = 60_000L

    /** A unidade do espaço ocupado que o sistema informa, em qualquer disco. */
    private const val STAT_BLOCK = 512L

    /** Os provedores do próprio Android que gravam direto no aparelho ou no cartão. */
    private val LOCAL = setOf("com.android.externalstorage.documents", "com.android.providers.downloads.documents")

    /** Com estes, o arquivo não cabe ou o disco falhou. Outro erro só diz que o disco não sabe reservar. */
    private val FATAL = setOf(OsConstants.ENOSPC, OsConstants.EDQUOT, OsConstants.EFBIG, OsConstants.EIO)

    private val clock = Handler(Looper.getMainLooper())

    /** O pedido com o seletor aberto. */
    private var request: Request? = null

    /** A gravação ou a limpeza mais nova. */
    private var worker: Thread? = null

    /** Os arquivos em uso, também depois do prazo: o trabalho atrasado estragaria a gravação seguinte. */
    private val busy: MutableSet<Uri> = ConcurrentHashMap.newKeySet()

    /** A volta do seletor. Chega também à atividade que o Android refez depois de encerrar o processo. */
    fun chosen(context: Context, result: ActivityResult) {
      val file = result.data?.data.takeIf { result.resultCode == Activity.RESULT_OK }
      val files = context.contentResolver
      val request = request
      this.request = null
      if (request == null) {
        // O texto se perdeu com o processo. Do pedido só resta o arquivo que o seletor criou.
        if (file == null) return
        Toast.makeText(context, "O arquivo não foi salvo. Exporte de novo.", Toast.LENGTH_LONG).show()
        val signal = CancellationSignal()
        work(file) { if (look(files, file, signal) == Before.EMPTY) delete(files, file) }
        return
      }
      if (result.resultCode == Activity.RESULT_CANCELED) return request.giveUp()
      if (file == null) return request.answer("O Android não disse onde salvar o arquivo.")
      if (file in busy) return request.answer("Este arquivo ainda está sendo gravado. Salve com outro nome.")
      request.limit()
      work(file) { request.answer(write(files, file, request)) }
    }

    /** Só a thread da tela começa um trabalho, e por isso dois não entram no mesmo arquivo. */
    private fun work(file: Uri, job: () -> Unit) {
      val next = thread(start = false) {
        try {
          job()
        } finally {
          busy.remove(file)
        }
      }
      busy.add(file)
      worker = next
      next.start()
    }

    /** Volta quando a gravação em andamento acaba, ou quando o prazo acaba. */
    fun settle() {
      worker?.join(SETTLE_MS)
    }

    /** Grava por cima do que houver. Devolve a frase para a tela, se falhou. */
    private fun write(files: ContentResolver, file: Uri, request: Request): String? {
      val before = look(files, file, request.signal)
      // Se o que havia no arquivo já pode ter mudado.
      var isTouched = false
      try {
        val bytes = request.text.toByteArray()
        request.signal.throwIfCanceled()
        // Sem apagar ao abrir, o arquivo antigo escapa quando o novo não cabe. Numa nuvem,
        // este modo pode não existir.
        // Um arquivo de outro perfil do aparelho vem com "10@" antes do nome do provedor.
        val isLocal = file.authority?.substringAfterLast('@') in LOCAL
        var isCertain = true
        isTouched = !isLocal
        val output = files.openFileDescriptor(file, if (isLocal) "rw" else "wt", request.signal)
          ?: throw IOException("sem arquivo")
        try {
          request.signal.throwIfCanceled()
          val old = Os.fstat(output.fileDescriptor)
          // O cano de um provedor não tem disco.
          val isOnDisk = isLocal && OsConstants.S_ISREG(old.st_mode)
          if (isOnDisk) {
            try {
              isCertain = reserve(output.fileDescriptor, old, bytes.size.toLong(), request.signal)
              // Num cartão lento, separar o espaço pode passar do prazo.
              request.signal.throwIfCanceled()
            } catch (error: Exception) {
              isTouched = !restore(output.fileDescriptor, old.st_size)
              throw error
            }
          }
          isTouched = true
          FileOutputStream(output.fileDescriptor).write(bytes)
          // A sobra de um arquivo antigo maior.
          if (isOnDisk && old.st_size > bytes.size) Os.ftruncate(output.fileDescriptor, bytes.size.toLong())
          confirm(output.fileDescriptor, bytes.size.toLong())
          output.checkError()
          request.signal.throwIfCanceled()
        } catch (error: Exception) {
          // Senão o provedor toma o pedaço por arquivo inteiro.
          output.closeWithError("gravação interrompida")
          throw error
        }
        output.close()
        if (isCertain || isWhole(files, file, bytes.size.toLong(), request.signal)) return null
        return "Não deu para confirmar que o arquivo foi salvo inteiro. Confira ou salve de novo."
      } catch (error: Exception) {
        val isFull = generateSequence<Throwable>(error) { it.cause }
          .any { it is ErrnoException && (it.errno == OsConstants.ENOSPC || it.errno == OsConstants.EDQUOT) }
        val why = if (isFull) "Falta espaço para salvar o arquivo." else "O lugar escolhido não aceitou o arquivo."
        // Só sai o que estava vazio. O que já tinha conteúdo é da pessoa. Depois do
        // prazo, ela pode já ter posto outra coisa ali.
        val rest = when {
          before == Before.EMPTY && !request.signal.isCanceled && delete(files, file) -> ""
          before == Before.EMPTY && exists(files, file, request.signal) ->
            " Ficou lá um arquivo incompleto, que você pode apagar."
          before != Before.FILLED -> " Pode ter ficado lá um arquivo incompleto."
          isTouched -> " O arquivo que já existia pode ter ficado incompleto."
          else -> " O arquivo que já existia não mudou."
        }
        return why + rest
      }
    }

    /**
     * Separa no disco o espaço do arquivo inteiro antes de gravar. Sem isso, o Android junta a
     * gravação na memória, e a parte que não coube no cartão some sem erro, nem no `fsync`.
     * Recusa se não cabe. Devolve `false` se o disco não sabe separar.
     */
    private fun reserve(output: FileDescriptor, old: StructStat, size: Long, signal: CancellationSignal): Boolean {
      if (size == 0L) return true
      if (attempt(signal) { Os.posix_fallocate(output, 0, size) }) return true
      // O exFAT dos cartões grandes ocupa o espaço ao crescer. Outros só mudam o tamanho.
      if (size > old.st_size) attempt(signal) { Os.ftruncate(output, size) }
      if (holds(Os.fstat(output), size)) return true
      val disk = Os.fstatvfs(output)
      val room = disk.f_bavail * disk.f_frsize + old.st_blocks * STAT_BLOCK
      if (disk.f_blocks > 0 && room < size) throw ErrnoException("fstatvfs", OsConstants.ENOSPC)
      return false
    }

    /** Devolve `false` se o disco não sabe fazer o pedido. Um sinal do sistema só o interrompe. */
    private fun attempt(signal: CancellationSignal, call: () -> Unit): Boolean {
      while (true) {
        signal.throwIfCanceled()
        try {
          call()
          return true
        } catch (error: ErrnoException) {
          if (error.errno in FATAL) throw error
          if (error.errno != OsConstants.EINTR) return false
        }
      }
    }

    /** O conteúdo antigo ainda está lá: só o tamanho mudou. */
    private fun restore(output: FileDescriptor, size: Long): Boolean = try {
      Os.ftruncate(output, size)
      Os.fstat(output).st_size == size
    } catch (error: ErrnoException) {
      false
    }

    /** O tamanho pode vir da memória do Android. O espaço ocupado vem do disco. */
    private fun holds(stat: StructStat, size: Long) = stat.st_blocks * STAT_BLOCK >= size

    /** Abre de novo, porque só ao fechar o Android esquece o espaço que tinha anotado. */
    private fun isWhole(files: ContentResolver, file: Uri, size: Long, signal: CancellationSignal): Boolean = try {
      files.openFileDescriptor(file, "r", signal)?.use { holds(Os.fstat(it.fileDescriptor), size) } ?: false
    } catch (error: Exception) {
      false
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
    private fun look(files: ContentResolver, file: Uri, signal: CancellationSignal): Before = try {
      val said = files.query(file, arrayOf(OpenableColumns.SIZE), null, null, null, signal)?.use {
        val column = it.getColumnIndex(OpenableColumns.SIZE)
        if (column >= 0 && it.moveToFirst() && !it.isNull(column)) it.getLong(column) else null
      }
      val size = if (said == 0L) files.openFileDescriptor(file, "r", signal)?.use { it.statSize } else said
      when {
        size == null || size < 0 -> Before.UNKNOWN
        size == 0L -> Before.EMPTY
        else -> Before.FILLED
      }
    } catch (error: Exception) {
      Before.UNKNOWN
    }

    /** Só diz que sim se o provedor mostra o arquivo. */
    private fun exists(files: ContentResolver, file: Uri, signal: CancellationSignal): Boolean = try {
      files.query(file, arrayOf(OpenableColumns.SIZE), null, null, null, signal)?.use { it.moveToFirst() } ?: false
    } catch (error: Exception) {
      false
    }

    private fun delete(files: ContentResolver, file: Uri): Boolean = try {
      DocumentsContract.deleteDocument(files, file)
    } catch (error: Exception) {
      false
    }
  }
}
