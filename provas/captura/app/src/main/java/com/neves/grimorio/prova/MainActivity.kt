package com.neves.grimorio.prova

import android.Manifest
import android.annotation.SuppressLint
import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.os.StatFs
import android.provider.DocumentsContract
import android.provider.Settings
import android.text.format.Formatter
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.TextView
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.addCallback
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.view.PreviewView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.io.File
import java.util.concurrent.Executors

/** As telas do Prova Captura, uma por função. Grava o que a câmera vê e não reconhece nada. */
class MainActivity : ComponentActivity() {
    private val worker = Executors.newSingleThreadExecutor()
    private lateinit var frame: FrameLayout
    private var round = Round.PILOT
    private var session: Session? = null
    private var rig: CameraRig? = null

    /** Durante uma cópia ou uma captura, o Voltar espera. */
    private var isBusy = false
    private var packing: Condition? = null

    private val root by lazy { File(checkNotNull(getExternalFilesDir(null)) { "sem pasta para gravar" }, "capturas") }

    private val askCamera = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) resume() else cameraDenied()
    }
    private val pickPlace = registerForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { place ->
        val condition = packing
        packing = null
        if (place != null && condition != null) pack(condition, place)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Ícones claros nas barras: as telas são todas escuras.
        val bars = SystemBarStyle.dark(Color.TRANSPARENT)
        enableEdgeToEdge(bars, bars)
        frame = FrameLayout(this)
        ViewCompat.setOnApplyWindowInsetsListener(frame) { view, insets ->
            val taken = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            view.setPadding(taken.left, taken.top, taken.right, taken.bottom)
            WindowInsetsCompat.CONSUMED
        }
        setContentView(frame)
        // Aberto de novo pela tela de arquivos: volta para a gravação que estava sendo copiada.
        packing = savedInstanceState?.getString(PACKING)?.let(Condition::of)
        savedInstanceState?.getString(ROUND)?.let(Round::valueOf)?.let(::choose)
        onBackPressedDispatcher.addCallback(this) {
            if (isBusy) return@addCallback
            when (frame.tag) {
                START -> finish()
                HOME -> start()
                else -> home()
            }
        }
        if (packing == null) start() else home()
    }

    /** Passa a trabalhar no ensaio ou no teste. */
    private fun choose(which: Round) {
        round = which
        session = null
        guarded { session = Session.open(root, which) }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        // A tela de arquivos pode derrubar esta atividade enquanto a pessoa escolhe a pasta.
        packing?.let {
            outState.putString(PACKING, it.key)
            outState.putString(ROUND, round.name)
        }
    }

    override fun onDestroy() {
        closeCamera()
        worker.shutdown()
        super.onDestroy()
    }

    // ---------- telas ----------

    /** A primeira tela: o ensaio ou o teste. */
    private fun start() {
        closeCamera()
        session = null
        show(START) {
            title("Prova Captura")
            text("Grava fotos das suas cartas para comparar, no computador, os jeitos de reconhecê-las. Nada sai deste celular: o aplicativo não tem acesso à internet.")
            for (which in Round.entries) {
                heading("${which.title}: ${which.cards} cartas")
                text(if (which == Round.PILOT) "Uns 3 minutos. Faça primeiro, copie para o computador e espere o ok." else "Duas metades de uns 20 minutos. Dá para parar e continuar outro dia.")
                button("Abrir o ${which.title.lowercase()}", isMain = which == Round.PILOT) {
                    choose(which)
                    home()
                }
            }
            text("As fotos do ensaio e do teste ficam separadas. Não desinstale este aplicativo antes de copiar: desinstalar apaga as fotos.")
        }
    }

    private fun home() {
        closeCamera()
        val session = session
        show(HOME) {
            title("${round.title}: ${round.cards} cartas")
            if (session == null) {
                space(Recipe.SMALL, round.cards)
                button("Começar", isMain = true) { begin(Recipe.SMALL) }
                if (round == Round.TEST) button("Começar na versão completa (${size(Recipe.FULL.bytes * round.cards)} por metade)") { begin(Recipe.FULL) }
                button("Voltar ao começo") { start() }
                return@show
            }
            val half = session.half
            if (half == 2) {
                text(if (round == Round.PILOT) "O ensaio está pronto. Copie para o computador e espere o ok antes do teste." else "As duas metades estão prontas. Falta copiar para o computador.")
            } else if (round == Round.PILOT) {
                val left = session.cards - (session.next(Condition.GOOD) ?: 1) + 1
                text("Faltam $left cartas.")
                space(session.recipe, left)
                button("Continuar", isMain = true) { resume() }
            } else {
                val condition = session.condition(half)
                val left = condition?.let { c -> session.next(c)?.let { next -> session.cards - next + 1 } } ?: session.cards
                text(if (half == 0) "Primeira metade: faltam $left cartas." else "Segunda metade: faltam $left cartas.")
                space(session.recipe, left)
                button("Continuar", isMain = true) { resume() }
            }
            for (condition in listOfNotNull(Condition.GOOD, session.second)) half(session, condition)
            if (session.sample(1).isNotEmpty()) {
                heading("Tempos deste celular")
                text(if (session.timings.exists()) "Já medidos. O resultado vai junto na cópia." else "Leva uns 3 minutos, com o celular parado na mesa. Faça antes de copiar: o resultado vai junto.")
                button("Medir tempos") { measure(session) }
                if (session.timings.exists()) button("Ver o resultado") { timings(session) }
            }
            button("Apagar tudo e recomeçar") {
                ask("Apagar tudo?", "Apaga só as fotos do ${round.title.lowercase()} neste aplicativo. O que você já copiou para outra pasta continua lá.", "Apagar tudo") {
                    session.eraseAll()
                    this@MainActivity.session = null
                    home()
                }
            }
            button("Voltar ao começo") { start() }
        }
    }

    /** Uma metade na primeira tela: quanto tem, copiar e apagar. */
    private fun Column.half(session: Session, condition: Condition) {
        heading(condition.title)
        if (session.wasErased(condition)) {
            text("Feita, copiada e apagada deste celular.")
            return
        }
        val count = session.countTaken(condition)
        if (count == 0) {
            text("Nada gravado ainda.")
            return
        }
        val copied = session.wasCopied(condition)
        text("$count cartas gravadas, ${size(session.bytes(condition))}." + if (copied) " Já copiada." else "")
        button("Preparar para copiar") { choosePlace(session, condition) }
        // Pela metade não se apaga sozinha: as cartas que faltam contariam como feitas.
        if (session.round.halves > 1 && session.next(condition) == null) {
            button("Apagar esta metade") {
                val warning = if (copied) "Confira antes se o arquivo abre no computador." else "ATENÇÃO: esta metade ainda não foi copiada. As fotos se perdem."
                ask("Apagar esta metade?", warning, "Apagar") {
                    work({ session.erase(condition) }) { home() }
                }
            }
        }
    }

    private fun Column.space(recipe: Recipe, cards: Int) {
        val free = free()
        val need = recipe.bytes * cards
        text("Espaço livre: ${size(free)}. O que falta desta metade ocupa cerca de ${size(need)}.")
    }

    private fun begin(recipe: Recipe) {
        if (!hasSpace(recipe.bytes * round.cards)) return
        guarded { session = Session.start(root, round, recipe) }
        if (session != null) resume()
    }

    /** Segue de onde parou: permissão, escolha da segunda condição, pilha e carta. */
    private fun resume() {
        val session = session ?: return home()
        if (session.half == 2) return home()
        val condition = session.condition(session.half) ?: return chooseCondition(session)
        val card = session.next(condition) ?: return home()
        if (!hasSpace(session.recipe.bytes * (session.cards - card + 1))) return
        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            return askCamera.launch(Manifest.permission.CAMERA)
        }
        val (pile, at) = session.place(card)
        if (at == 1) pileIntro(session, condition, pile, card) else capture(session, condition, card, isRedo = false)
    }

    private fun cameraDenied() = show("denied") {
        title("Sem a câmera não dá para gravar")
        text("Se o Android não perguntar mais, abra os ajustes, entre em Permissões e libere a câmera.")
        button("Tentar de novo", isMain = true) { resume() }
        button("Abrir os ajustes") {
            startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
        }
        button("Voltar ao começo") { home() }
    }

    private fun chooseCondition(session: Session) = show("condition") {
        title("Segunda metade")
        text("Agora as mesmas ${session.cards} cartas, na mesma ordem, na situação ruim que mais acontece com você. Qual é?")
        for (condition in Condition.entries - Condition.GOOD) {
            button(condition.title) {
                session.second = condition
                resume()
            }
        }
        button("Voltar ao começo") { home() }
    }

    private fun pileIntro(session: Session, condition: Condition, pile: Pile, card: Int) = show("pile") {
        closeCamera()
        text("Pilha ${session.piles.indexOf(pile) + 1} de ${session.piles.size} · ${condition.title}")
        title("${pile.title}: ${pile.size} cartas")
        text(pile.hint)
        text("Se não tiver tantas, use o botão Pular.")
        if (condition != Condition.GOOD) text("Na mesma ordem da primeira metade.")
        button("Abrir a câmera", isMain = true) { capture(session, condition, card, isRedo = false) }
        // Toque errado na escolha: dá para voltar atrás enquanto não há nada gravado.
        if (condition != Condition.GOOD && card == 1) button("Escolher outra situação") { chooseCondition(session) }
        button("Voltar ao começo") { home() }
    }

    @SuppressLint("ClickableViewAccessibility")
    private fun capture(session: Session, condition: Condition, first: Int, isRedo: Boolean) {
        closeCamera()
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        var card = first
        val preview = PreviewView(this).apply { scaleType = PreviewView.ScaleType.FIT_CENTER }
        val rig = CameraRig(this, preview).also { this.rig = it }

        val screen = CaptureScreen(this, preview)
        frame.removeAllViews()
        frame.tag = "capture"
        frame.addView(screen)
        frame.requestApplyInsets()

        fun label() {
            val (pile, at) = session.place(card)
            screen.counter.text = "Carta $card de ${session.cards}"
            screen.pile.text = "${pile.title}, $at de ${pile.size} · ${condition.title}"
        }

        fun ready(message: String) {
            isBusy = false
            screen.status.text = message
            screen.shoot.isEnabled = true
            screen.skip.isEnabled = !isRedo
            screen.redo.isEnabled = !isRedo && card > 1 && session.isTaken(card - 1, condition)
        }

        fun wait(message: String) {
            isBusy = true
            screen.status.text = message
            for (button in listOf(screen.shoot, screen.skip, screen.redo)) button.isEnabled = false
        }

        /** A próxima carta, ou a revisão, se a pilha acabou. */
        fun advance(message: String) {
            val pile = session.place(card).first
            val next = session.next(condition)
            if (isRedo || next == null || session.place(next).first !== pile) {
                isBusy = false
                review(session, condition, pile)
                return
            }
            card = next
            label()
            ready(message)
        }

        label()
        wait("Abrindo a câmera...")
        work({ session.describe(rig.open()) }, onError = { cameraFailed(it) }) {
            ready("Ponha a carta inteira dentro da moldura, em pé, e toque em Capturar.")
        }

        preview.setOnTouchListener { _, event ->
            if (event.action == MotionEvent.ACTION_UP && !isBusy) rig.focus(event.x, event.y)
            true
        }
        screen.shoot.setOnClickListener {
            if (free() < RESERVE) {
                closeCamera()
                full()
                return@setOnClickListener
            }
            wait("Gravando. Não mexa na carta.")
            work({
                val shot = rig.shoot(session.recipe)
                // As fotos já estão na memória: daqui em diante a carta pode sair.
                runOnUiThread {
                    screen.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                    screen.status.text = "Pode trocar a carta."
                }
                val pile = session.place(card).first
                session.record(card, condition) { folder -> ShotWriter(session.recipe).write(folder, card, pile, condition, shot) }
            }, onError = { ready("Não gravou: ${it.message}. Tente de novo.") }) {
                advance("Gravada.")
            }
        }
        screen.skip.setOnClickListener {
            guarded { session.skip(card, condition) }
            advance("Pulada.")
        }
        screen.redo.setOnClickListener {
            card -= 1
            label()
            ready("Regravando a carta anterior.")
        }
    }

    private fun review(session: Session, condition: Condition, pile: Pile) = show("review") {
        closeCamera()
        title("${pile.title}: pilha pronta")
        text("Toque na foto que saiu fora da moldura para regravar aquela carta.")
        val next = session.next(condition)
        button(if (next == null && session.round == Round.PILOT) "Terminar o ensaio" else if (next == null) "Terminar esta metade" else "Próxima pilha", isMain = true) {
            if (next == null) halfDone(session, condition) else resume()
        }
        for (row in session.cardsOf(pile).chunked(3)) {
            row(row.map { card ->
                val file = session.thumbnail(card, condition)
                if (file == null) {
                    label("$card: pulada")
                } else {
                    ImageView(this@MainActivity).apply {
                        contentDescription = "Carta $card"
                        adjustViewBounds = true
                        setImageBitmap(BitmapFactory.decodeFile(file.path, BitmapFactory.Options().apply { inSampleSize = 4 }).upright(session.rotation(card, condition)))
                        setOnClickListener {
                            ask("Regravar a carta $card?", "A foto de agora só sai quando a nova estiver gravada.", "Regravar") {
                                capture(session, condition, card, isRedo = true)
                            }
                        }
                    }
                }
            })
        }
    }

    private fun halfDone(session: Session, condition: Condition) = show("half") {
        val isPilot = session.round == Round.PILOT
        title(if (isPilot) "Ensaio pronto" else if (condition == Condition.GOOD) "Primeira metade pronta" else "Segunda metade pronta")
        text(if (isPilot) "Meça os tempos, copie para o computador e espere o ok antes de fazer o teste." else "Agora copie para o computador. Depois de copiar, você pode apagar esta metade e ganhar o espaço de volta.")
        button("Preparar para copiar", isMain = true) { choosePlace(session, condition) }
        if (!isPilot && condition == Condition.GOOD) button("Seguir para a segunda metade") { resume() } else if (!session.timings.exists()) button("Medir tempos antes de copiar") { measure(session) }
        button("Parar por agora") { home() }
    }

    // ---------- medir ----------

    private fun measure(session: Session) {
        val preview = PreviewView(this)
        lateinit var status: TextView
        show("measuring") {
            title("Medindo")
            text("Deixe o celular parado na mesa, com a câmera virada para uma carta se puder. Não feche o aplicativo.")
            status = text("Abrindo a câmera...")
            view(preview, 300)
        }
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        val rig = CameraRig(this, preview).also { this.rig = it }
        isBusy = true
        work({
            rig.open()
            Timing(this, session, rig) { step -> runOnUiThread { status.text = "Agora: $step" } }.run()
        }, onError = {
            isBusy = false
            home()
            tell("A medida não terminou", it.message ?: it.toString())
        }) {
            isBusy = false
            closeCamera()
            timings(session)
        }
    }

    private fun timings(session: Session) = show("timings") {
        val result = session.timings.readText()
        title("Tempos deste celular")
        button("Copiar resultado", isMain = true) {
            getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("tempos", result))
            Toast.makeText(this@MainActivity, "Copiado", Toast.LENGTH_SHORT).show()
        }
        button("Voltar ao começo") { home() }
        text(result)
    }

    private fun full() = show("full") {
        title("Pouco espaço no celular")
        text("Restam ${size(free())}, e o aplicativo deixa ${size(RESERVE)} de folga. O que já foi gravado está guardado.")
        text("Copie e apague a metade pronta, ou libere espaço, e toque em Continuar na primeira tela.")
        button("Voltar ao começo", isMain = true) { home() }
    }

    private fun cameraFailed(error: Throwable) {
        closeCamera()
        show("failed") {
            title("A câmera não abriu")
            text(error.message ?: error.toString())
            text("Feche outros aplicativos que usem a câmera e tente de novo.")
            button("Tentar de novo", isMain = true) { resume() }
            button("Voltar ao começo") { home() }
        }
    }

    // ---------- copiar ----------

    private fun choosePlace(session: Session, condition: Condition) {
        val need = session.bytes(condition)
        if (free() < need + COPY_MARGIN) {
            return tell("Falta espaço para a cópia", "A cópia ocupa ${size(need)}, e há ${size(free())} livres. Libere ${size(need + COPY_MARGIN - free())}.")
        }
        packing = condition
        runCatching { pickPlace.launch(fileName(session, condition)) }.onFailure {
            packing = null
            tell("Não abriu a tela de arquivos", it.message ?: it.toString())
        }
    }

    private fun fileName(session: Session, condition: Condition) =
        "prova-captura-${session.round.key}" + (if (session.round.halves > 1) "-${condition.key}" else "") + ".zip"

    private fun pack(condition: Condition, place: Uri) {
        val session = session ?: return
        val total = session.bytes(condition).coerceAtLeast(1)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        lateinit var status: TextView
        show("packing") {
            title("Copiando")
            status = text("Não feche o aplicativo.")
        }
        isBusy = true
        var shown = -1
        fun progress(what: String, done: Long) {
            val percent = (done * 100 / total).toInt().coerceAtMost(100)
            if (percent == shown) return
            shown = percent
            runOnUiThread { status.text = "$what: $percent%. Não feche o aplicativo." }
        }
        work({
            val count = checkNotNull(contentResolver.openOutputStream(place, "w")) { "não consegui escrever nessa pasta" }
                .use { out -> session.pack(condition, out) { progress("Copiando", it) } }
            checkNotNull(contentResolver.openInputStream(place)) { "não consegui ler a cópia" }
                .use { copy -> session.verify(copy, count) { progress("Conferindo", it) } }
            session.markCopied(condition)
        }, onError = { error ->
            isBusy = false
            // Cópia pela metade engana: melhor não deixar nenhuma.
            runCatching { DocumentsContract.deleteDocument(contentResolver, place) }
            home()
            tell("A cópia não terminou", "${error.message ?: error}. As fotos continuam no aplicativo.")
        }) {
            isBusy = false
            show("packed") {
                title("Cópia pronta e conferida")
                text("Está na pasta que você escolheu, com o nome ${fileName(session, condition)}.")
                text("Ligue o celular ao computador pelo cabo e copie esse arquivo. Depois apague o arquivo da pasta: o aplicativo não apaga por você.")
                button("Voltar ao começo", isMain = true) { home() }
            }
        }
    }

    // ---------- apoio ----------

    private fun show(name: String, fill: Column.() -> Unit) {
        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        val column = Column(this)
        column.fill()
        frame.removeAllViews()
        frame.tag = name
        frame.addView(column.scroll)
        frame.requestApplyInsets()
    }

    private fun closeCamera() {
        rig?.release()
        rig = null
    }

    /** Faz fora da thread da tela e volta para ela. Se a tela já fechou, o fim não interessa mais. */
    private fun work(job: () -> Unit, onError: (Throwable) -> Unit = { tell("Não deu certo", it.message ?: it.toString()) }, done: () -> Unit) {
        worker.execute {
            val result = runCatching(job)
            runOnUiThread {
                if (isDestroyed) return@runOnUiThread
                result.fold({ done() }, onError)
            }
        }
    }

    private fun guarded(job: () -> Unit) {
        runCatching(job).onFailure { tell("Não deu certo", it.message ?: it.toString()) }
    }

    private fun free() = StatFs(checkNotNull(getExternalFilesDir(null)).path).availableBytes

    private fun hasSpace(need: Long): Boolean {
        val lack = need + RESERVE - free()
        if (lack <= 0) return true
        tell("Falta espaço", "Preciso de ${size(need)} para esta metade, mais ${size(RESERVE)} de folga. Libere ${size(lack)} e tente de novo.")
        return false
    }

    private fun size(bytes: Long) = Formatter.formatShortFileSize(this, bytes)

    private fun tell(title: String, message: String) {
        AlertDialog.Builder(this).setTitle(title).setMessage(message).setPositiveButton("Entendi", null).show()
    }

    private fun ask(title: String, message: String, yes: String, act: () -> Unit) {
        AlertDialog.Builder(this).setTitle(title).setMessage(message).setNegativeButton("Cancelar", null)
            .setPositiveButton(yes) { _, _ -> act() }.show()
    }

    private companion object {
        const val START = "start"
        const val HOME = "home"
        const val ROUND = "round"
        const val PACKING = "packing"

        /** O que o teste nunca ocupa, para o celular não ficar sem espaço. */
        const val RESERVE = 1_000_000_000L
        const val COPY_MARGIN = 200_000_000L
    }
}
