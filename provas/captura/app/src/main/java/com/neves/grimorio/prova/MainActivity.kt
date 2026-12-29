package com.neves.grimorio.prova

import android.Manifest
import android.annotation.SuppressLint
import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.StatFs
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.provider.Settings
import android.text.format.Formatter
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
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
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.FilterOutputStream
import java.util.concurrent.Executors

/** As telas do Prova Captura, uma por função. Grava o que a câmera vê e não reconhece nada. */
class MainActivity : ComponentActivity() {
    private lateinit var frame: FrameLayout
    private var round = Round.PILOT
    private var session: Session? = null
    private var rig: CameraRig? = null
    private var test: Reading? = null

    /** O zoom que a pessoa escolheu. Nulo até ela escolher: a câmera começa pelo que a lente pede. */
    private var zoom: Double? = null

    /** Para onde o Voltar leva, nas telas que se abrem de mais de um lugar. */
    private var goBack: (() -> Unit)? = null

    /** Durante uma cópia, uma captura ou uma medida, o Voltar espera. */
    private var isBusy = false
    private var packing: Condition? = null

    /** Cresce a cada tela. O que ficou pronto para uma tela que já saiu não aparece por cima da nova. */
    private var screen = 0

    /** Dentro do aplicativo, onde nenhum outro lê, nem nos Androids antigos. */
    private val root by lazy { File(filesDir, "capturas") }

    private val askCamera = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) resume() else cameraDenied()
    }
    private val pickPlace = registerForActivityResult(LocalDocument()) { place ->
        val condition = packing
        packing = null
        if (place != null && condition != null) pack(condition, place)
    }

    private val askNetwork = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) tell("Pode enviar", "Toque de novo em Enviar.")
        else tell("Sem permissão", "O Android só deixa falar com o seu computador se você permitir. Sem isso, copie pelo cabo.")
    }

    /** Pede à tela de arquivos só os lugares deste aparelho. É um pedido: quem confere é o `isLocal`. */
    private class LocalDocument : ActivityResultContracts.CreateDocument("application/zip") {
        override fun createIntent(context: Context, input: String) =
            super.createIntent(context, input).putExtra(Intent.EXTRA_LOCAL_ONLY, true)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Ícones claros nas barras: as telas são todas escuras.
        val bars = SystemBarStyle.dark(Color.TRANSPARENT)
        enableEdgeToEdge(bars, bars)
        // O que uma medida interrompida deixou. Na mesma fila das medidas: nunca apaga a que está rodando.
        worker.execute {
            runCatching { Timing.clean(applicationContext) }
            runCatching { Reading.clean(applicationContext) }
        }
        frame = FrameLayout(this)
        ViewCompat.setOnApplyWindowInsetsListener(frame) { view, insets ->
            val taken = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            view.setPadding(taken.left, taken.top, taken.right, taken.bottom)
            WindowInsetsCompat.CONSUMED
        }
        setContentView(frame)
        onBackPressedDispatcher.addCallback(this) {
            if (isBusy) return@addCallback
            when (frame.tag) {
                START -> finish()
                HOME, BROKEN, READING -> start()
                else -> (goBack ?: ::home)()
            }
        }
        // Aberto de novo pela tela de arquivos: volta para a gravação que estava sendo copiada.
        packing = savedInstanceState?.getString(PACKING)?.let(Condition::of)
        savedInstanceState?.getString(ROUND)?.let(Round::valueOf)?.let { which ->
            round = which
            session = runCatching { Session.open(root, which) }.getOrNull()
        }
        if (session == null) start() else home()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        // A tela de arquivos pode derrubar esta atividade enquanto a pessoa escolhe a pasta.
        packing?.let {
            outState.putString(PACKING, it.key)
            outState.putString(ROUND, round.name)
        }
    }

    override fun onStop() {
        test?.left()
        super.onStop()
    }

    override fun onDestroy() {
        test?.stop()
        closeCamera()
        super.onDestroy()
    }

    // ---------- telas ----------

    /** A primeira tela: o ensaio ou o teste. */
    private fun start() {
        closeCamera()
        session = null
        show(START) {
            title("Prova Captura")
            text("Grava fotos das suas cartas para comparar, no computador, os jeitos de reconhecê-las. As fotos só saem daqui quando você as copia para uma pasta deste celular ou toca em Enviar pelo Wi-Fi.")
            heading("Leva 2: até ${Round.SECOND.cards} cartas")
            text("Proxies e originais misturadas, só com cartas que você nunca fotografou neste aplicativo. Nas proxies, toque em $PROXY_OFF. Dá para parar e continuar outro dia. As fotos das outras gravações ficam como estão.")
            button("Abrir a Leva 2", isMain = true) { open(Round.SECOND) }
            heading("Cartas inéditas: até ${Round.UNSEEN.cards} cartas")
            text("Só cartas que você nunca fotografou neste aplicativo, em grupos. Pule o que não tiver. De cada uma dá para tirar até ${Round.UNSEEN.positions} fotos, em posições diferentes. As fotos das outras gravações ficam como estão.")
            button("Abrir as cartas inéditas") { open(Round.UNSEEN) }
            heading("O leitor neste celular")
            text("O leitor de cartas roda neste celular, em ${Reading.CARDS} fotos que já estão nele, e o aplicativo anota quanto demorou e o que leu. Leva uns 10 minutos. Não usa internet nem mexe nas fotos.")
            button("Testar o leitor") { askRead() }
            if (Session.reading(root).exists()) button("Ver o resultado do leitor") { reading() }
            heading("Mesa clara: até ${Round.LIGHT.cards} capturas")
            text("Quatro cartas em cima de algo claro e três trocas de carta com a mão.")
            button("Abrir a mesa clara") { open(Round.LIGHT) }
            heading("Fotos novas: até ${Round.FRESH.cards} cartas")
            text("Só os tipos de carta que faltaram, em grupos. Pule o que não tiver. As fotos do ensaio e do teste ficam como estão.")
            button("Abrir as fotos novas") { open(Round.FRESH) }
            for (which in listOf(Round.PILOT, Round.TEST)) {
                heading("${which.title}: ${which.cards} cartas")
                text(if (which == Round.PILOT) "Uns 5 minutos, para conferir as fotos antes do teste." else "Duas metades de uns 20 minutos. Dá para parar e continuar outro dia.")
                button("Abrir o ${which.title.lowercase()}") { open(which) }
            }
            text("O aplicativo tem permissão de rede, que o Android não limita à sua casa. Ele só a usa quando você toca em Enviar, e só para o computador que você escolher.")
            text("Cada gravação fica separada das outras. Não desinstale este aplicativo antes de copiar: desinstalar apaga as fotos.")
        }
    }

    /** Passa a trabalhar no ensaio ou no teste. */
    private fun open(which: Round) {
        round = which
        session = null
        show(HOME) { title("Abrindo...") }
        work({ Session.open(root, which) }, onError = { broken(which, it) }) {
            session = it
            home()
        }
    }

    /** Há fotos, e o registro delas não abre. Começar por cima esconderia as fotos, então não se oferece. */
    private fun broken(which: Round, error: Throwable) = show(BROKEN) {
        title(if (which.inGroups) "As fotos não abriram" else "O ${which.title.lowercase()} não abriu")
        text("As fotos continuam guardadas, mas o registro delas não abre. Não apague nem desinstale nada: mande esta frase para quem fez o aplicativo.")
        text(error.message ?: error.toString())
        button("Tentar de novo", isMain = true) { open(which) }
        button("Voltar ao começo") { start() }
    }

    /** O que a tela da gravação mostra, lido do disco fora da thread da tela. */
    private class Half(session: Session, val condition: Condition) {
        val isErased = session.wasErased(condition)
        val isCopied = session.wasCopied(condition)
        val count = session.countTaken(condition)
        val extras = session.countExtras(condition)
        val skipped = (1..session.cards).filter { session.isSkipped(it, condition) }
        // Uma pasta que não se lê não esconde a tela: a carta dela aparece com problema.
        val bytes = runCatching { session.bytes(condition) }.getOrDefault(0L)
        val isDone = session.isDone(condition)
        val finished = session.finished(condition)
        val left = session.cards - count - skipped.size
        val damaged = session.damaged(condition)
        val hasLeftovers = session.hasLeftovers(condition)
    }

    private fun home() {
        closeCamera()
        val session = session ?: return beginning()
        show(HOME) { title("Abrindo...") }
        val mine = screen
        work({ Triple(session.half, session.conditions.map { Half(session, it) }, session.timings.exists()) }) { (half, halves, isMeasured) ->
            if (mine == screen) home(session, half, halves, isMeasured)
        }
    }

    private fun beginning() = show(HOME) {
        title("${round.title}: ${if (round.inGroups) "até " else ""}${round.cards} cartas")
        // O teste guarda tudo: o que não for gravado agora não se recupera depois.
        val recipe = if (round == Round.PILOT) Recipe.SMALL else Recipe.FULL
        space(recipe, round.cards)
        val small = Recipe.SMALL.bytes * round.cards
        if (!round.inGroups && recipe == Recipe.FULL && lack(Recipe.FULL.bytes * round.cards) > 0 && lack(small) <= 0) {
            text("ATENÇÃO: para guardar as fotos inteiras faltam ${size(lack(Recipe.FULL.bytes * round.cards))}. Se puder, libere e toque em Começar.")
            text("Sem liberar, só cabe a versão menor (${size(small)}). Ela não guarda a foto original, e algumas comparações não vão poder ser feitas.")
            button("Começar", isMain = true) { begin(Recipe.FULL) }
            button("Começar na versão menor") {
                ask("Gravar na versão menor?", "A foto original de cada carta não fica guardada, e isso não se conserta depois.", "Versão menor") { begin(Recipe.SMALL) }
            }
        } else {
            button("Começar", isMain = true) { begin(recipe) }
        }
        button("Voltar ao começo") { start() }
    }

    private fun home(session: Session, half: Int, halves: List<Half>, isMeasured: Boolean) = show(HOME) {
        title("${round.title}: ${if (round.inGroups) "até " else ""}${round.cards} cartas")
        val now = halves.getOrNull(half)
        when {
            half == 2 && round.inGroups -> text(
                when {
                    halves.all { it.count == 0 } && round.isSingle -> "Todas as cartas foram puladas. Para gravar uma, toque em Rever as fotos."
                    halves.all { it.count == 0 } -> "Todos os grupos foram pulados. Para gravar uma carta, toque em Rever as fotos."
                    halves.all { it.isCopied } -> "${readyOf(round)}. Tudo já foi copiado para o computador."
                    else -> "${readyOf(round)}. Falta copiar para o computador."
                },
            )
            half == 2 && round == Round.PILOT -> text("O ensaio está pronto. Copie para o computador e espere o ok antes do teste.")
            half == 2 -> text("As duas metades estão prontas. Falta copiar para o computador.")
            else -> {
                val left = now?.left ?: session.cards
                val name = if (round.halves == 1) "" else if (half == 0) "Primeira metade: " else "Segunda metade: "
                text(name + if (left == 0) "falta rever as fotos." else "faltam ${if (round.inGroups) "até " else ""}$left cartas.")
                if (left > 0) space(session.recipe, left)
                button("Continuar", isMain = true) { resume() }
            }
        }
        for (one in halves) half(session, one)
        if (!round.inGroups && halves.any { it.count > 0 }) {
            heading("Tempos deste celular")
            text(if (isMeasured) "Já medidos. O resultado vai junto na cópia." else "Leva uns 5 minutos, com a câmera virada para uma carta. Faça antes de copiar: o resultado vai junto.")
            button("Medir tempos") { measure(session) }
            if (isMeasured) button("Ver o resultado") { timings(session) }
        }
        // Nas gravações em grupos nada se apaga por aqui: uma carta ruim se refaz em Rever as fotos.
        if (!round.inGroups) button("Apagar tudo e recomeçar") { askEraseAll(session, halves) }
        button("Voltar ao começo") { start() }
    }

    private fun readyOf(round: Round) = when (round) {
        Round.SECOND -> "A Leva 2 está pronta"
        Round.UNSEEN -> "As cartas inéditas estão prontas"
        Round.FRESH -> "As fotos novas estão prontas"
        else -> "A mesa clara está pronta"
    }

    /** As gravações em grupos não têm metades nem situações: o grupo já diz como a carta passa. */
    private fun nameOf(condition: Condition) = if (round.inGroups) round.title else condition.title

    /** Uma metade: quanto tem, rever, copiar e apagar. */
    private fun Column.half(session: Session, half: Half) {
        val condition = half.condition
        heading(nameOf(condition))
        if (half.hasLeftovers) {
            text("ATENÇÃO: você mandou apagar esta metade, e sobraram fotos no celular.")
            button("Apagar o que sobrou") { work({ session.erase(condition) }) { home() } }
            return
        }
        if (half.isErased) {
            text(if (half.isCopied) "Feita, copiada e apagada deste celular." else "Feita e apagada deste celular, sem cópia.")
            return
        }
        val skipped = if (half.skipped.isEmpty()) "" else " Puladas: ${half.skipped.joinToString()}."
        text((if (half.count == 0) "Nada gravado ainda." else "${half.count} cartas gravadas, ${if (half.extras > 0) "com mais ${half.extras} ${if (half.extras == 1) "foto em outra posição" else "fotos em outras posições"}, " else ""}${size(half.bytes)}.") + skipped + if (half.isCopied) " Já copiada." else if (half.count > 0) " ${unsent(session)}" else "")
        if (half.damaged.isNotEmpty()) {
            text("ATENÇÃO: cartas com problema na foto: ${half.damaged.joinToString()}.")
            button("Refazer as cartas com problema") { repair(session, condition, half.damaged) }
        }
        if (half.count > 0) {
            button("Enviar pelo Wi-Fi") { chooseComputer(session, condition) }
            button("Preparar para copiar") { choosePlace(session, condition) }
        }
        if (session.round.isSingle) {
            if (half.count + half.skipped.size > 0) button("Rever as fotos") { review(session, condition, session.piles.single()) }
        } else if (half.finished.isNotEmpty()) button("Rever as fotos") { choosePile(session, condition, half.finished) }
        // Pela metade não se apaga sozinha: as cartas que faltam contariam como feitas.
        if (session.round.halves > 1 && half.isDone && half.count > 0 && half.damaged.isEmpty()) {
            button("Apagar esta metade") {
                val warning = if (half.isCopied) "Confira antes se o arquivo abre no computador." else "ATENÇÃO: esta metade ainda não foi copiada. As fotos se perdem."
                ask("Apagar esta metade?", warning, "Apagar") {
                    work({ session.erase(condition) }, onError = {
                        home()
                        failed(it)
                    }) { home() }
                }
            }
        }
    }

    private fun askEraseAll(session: Session, halves: List<Half>) {
        val lost = halves.filter { it.count > 0 && !it.isCopied }.joinToString(" e ") { it.condition.title.lowercase() }
        val warning = if (lost.isEmpty()) "" else "ATENÇÃO: ainda não foi copiado: $lost. Essas fotos se perdem. "
        ask("Apagar tudo?", warning + "Apaga só as fotos do ${round.title.lowercase()} neste aplicativo. O que você já copiou para outra pasta continua lá.", "Apagar tudo") {
            work({
                Timing.clean(this)
                session.eraseAll()
            }, onError = {
                failed(it)
                start()
            }) {
                this.session = null
                home()
            }
        }
    }

    private fun unsent(session: Session) = if (session.round.hasMarks) "Há fotos ou marcas ainda não enviadas." else "Há fotos ainda não enviadas."

    private fun Column.space(recipe: Recipe, cards: Int) {
        text("Espaço livre: ${size(free())}. O que falta ${if (round.halves == 1) "" else "desta metade "}ocupa cerca de ${size(recipe.bytes * cards)}.")
    }

    private fun begin(recipe: Recipe) {
        if (!hasSpace(need(recipe, round.cards))) return
        work({ Session.start(root, round, recipe) }) {
            session = it
            resume()
        }
    }

    /** Segue de onde parou: a revisão que ficou aberta, a segunda condição, a pilha e a carta. */
    private fun resume() {
        val session = session ?: return home()
        if (session.half == 2) return home()
        val condition = session.condition(session.half) ?: return chooseCondition(session)
        session.pendingReview(condition)?.let { return review(session, condition, it) }
        val card = session.next(condition) ?: return home()
        if (!hasSpace(need(session.recipe, session.cards - card + 1))) {
            // A tela do pulo não tem botões: ninguém fica nela.
            if (frame.tag == SKIPPING) home()
            return
        }
        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            return askCamera.launch(Manifest.permission.CAMERA)
        }
        val (pile, at) = session.place(card)
        if (at == 1) pileIntro(session, condition, pile, card) else capture(session, condition, Spot(card), isRedo = false)
    }

    private fun cameraDenied() = show("denied") {
        title("Sem a câmera não dá para gravar")
        text("Se o Android não perguntar mais, abra os ajustes, entre em Permissões e libere a câmera.")
        button("Tentar de novo", isMain = true) { resume() }
        button("Abrir os ajustes") {
            startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
        }
        button("Voltar") { home() }
    }

    private fun chooseCondition(session: Session) = show("condition") {
        title("Segunda metade")
        text("Agora as mesmas ${session.cards} cartas, na mesma ordem, na situação ruim que mais acontece com você. Qual é?")
        for (condition in Condition.entries - Condition.GOOD) {
            button(condition.title) { work({ session.second = condition }) { resume() } }
        }
        button("Voltar") { home() }
    }

    private fun pileIntro(session: Session, condition: Condition, pile: Pile, card: Int) = show("pile") {
        closeCamera()
        if (!session.round.isSingle) text("${if (session.round.inGroups) "Grupo" else "Pilha"} ${session.piles.indexOf(pile) + 1} de ${session.piles.size} · ${nameOf(condition)}")
        title("${pile.title}: ${if (session.round.inGroups) "até " else ""}${pile.size} cartas")
        text(pile.hint)
        if (session.round.isSingle) {
            text("Se a carta for proxy, toque em $PROXY_OFF, antes ou depois de capturar. Se marcar errado, toque de novo.")
            text("Se tiver menos cartas, pare quando quiser: envie o que já tirou.")
        } else if (condition == Condition.GOOD) {
            text(if (session.round.inGroups) "Se tiver menos, grave as que tiver e toque em Pular o resto do grupo." + if (session.round == Round.UNSEEN) " Só vale carta que você nunca fotografou neste aplicativo." else "" else "Se não tiver tantas, use o botão Pular.")
        } else {
            text("Na mesma ordem da primeira metade.")
            val skipped = session.cardsOf(pile).filter { session.isSkipped(it, Condition.GOOD) }
            if (skipped.isNotEmpty()) text("Na primeira metade você pulou: ${skipped.joinToString()}. Pule as mesmas.")
        }
        button("Abrir a câmera", isMain = true) { capture(session, condition, Spot(card), isRedo = false) }
        if (session.round.inGroups && !session.round.isSingle) button("Pular o grupo") { skipGroup(session, condition, pile) }
        // Toque errado na escolha: dá para voltar atrás enquanto não há nada gravado.
        if (condition != Condition.GOOD && card == 1) button("Escolher outra situação") { chooseCondition(session) }
        button("Voltar") { home() }
    }

    /** Numa tela sem botões: um segundo toque pularia também o grupo seguinte. */
    private fun skipGroup(session: Session, condition: Condition, pile: Pile) {
        closeCamera()
        show(SKIPPING) { title("Pulando o grupo...") }
        isBusy = true
        work({ session.skipRest(pile, condition); settle() }, onError = {
            isBusy = false
            home()
            failed(it)
        }) {
            isBusy = false
            if (session.cardsOf(pile).any { session.isTaken(it, condition) }) review(session, condition, pile) else resume()
        }
    }

    /**
     * A câmera. `first` é a foto que vem agora; com `isChoosing`, a carta dela já tem foto, e a tela
     * abre na escolha entre mais uma e a próxima. `isRedo`: uma foto só, e de volta à revisão.
     */
    @SuppressLint("ClickableViewAccessibility")
    private fun capture(session: Session, condition: Condition, first: Spot, isRedo: Boolean, isChoosing: Boolean = false) {
        closeCamera()
        val desk = Desk(first)
        val preview = PreviewView(this).apply { scaleType = PreviewView.ScaleType.FIT_CENTER }
        val screen = CaptureScreen(this, preview)
        lateinit var rig: CameraRig
        rig = CameraRig(this, preview, zoom) { isTooClose ->
            screen.hint.text = if (rig.zoom.ratio < 2 && 2.0 in rig.zooms) "Perto demais para focar. Toque em 2x e afaste um pouco." else "Afaste um pouco."
            screen.hint.visibility = if (isTooClose) View.VISIBLE else View.INVISIBLE
        }
        this.rig = rig
        show("capture", screen)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        val mayHaveMore = session.round.positions > 1
        var isAsking = false

        fun label() {
            val spot = desk.card
            val (pile, at) = session.place(spot.card)
            screen.counter.text = "Carta ${spot.card} de ${session.cards}" + if (spot.isExtra) ", foto ${spot.position}" else ""
            screen.pile.text = when {
                session.round.isSingle -> zoomHint(session, spot.card)
                session.round.inGroups -> "${pile.title}, $at de ${pile.size}"
                else -> "${pile.title}, $at de ${pile.size} · ${nameOf(condition)}"
            }
            screen.showProxy(session.isProxy(spot.card))
            val hasPhotos = session.hasPhotos(condition)
            screen.sent.text = when {
                !hasPhotos -> ""
                session.wasCopied(condition) -> "Tudo o que você tirou já foi copiado."
                else -> unsent(session)
            }
            screen.send.isEnabled = hasPhotos
        }

        fun zooms() {
            screen.showZooms(rig.zooms, rig.zoom.ratio) { ratio ->
                if (isBusy) return@showZooms
                zoom = ratio
                rig.setZoom(ratio)
                zooms()
                if (session.round.isSingle) screen.pile.text = zoomHint(session, desk.card.card)
            }
        }

        fun ready(message: String, spot: Spot = desk.card) {
            isBusy = false
            isAsking = false
            val card = spot.card
            desk.release(spot)
            label()
            screen.choose(false)
            val wasSkipped = condition != Condition.GOOD && session.isSkipped(card, Condition.GOOD)
            screen.status.text = if (wasSkipped) "$message A carta $card foi pulada na primeira metade: pule também." else message
            screen.shoot.isEnabled = true
            // Numa extra, o Pular só desiste dela: a carta já está gravada.
            screen.skip.text = if (spot.isExtra) "Desistir" else "Pular"
            screen.skip.isEnabled = !isRedo
            screen.skipGroup.isEnabled = true
            screen.proxy.isEnabled = true
            screen.enableZooms(true)
            screen.back.isEnabled = !isRedo && !spot.isExtra && card > 1 && (session.isTaken(card - 1, condition) || session.isSkipped(card - 1, condition))
        }

        /** A carta tem foto: mais uma, ou a próxima. */
        fun choose(message: String, card: Int) {
            isBusy = false
            isAsking = true
            desk.release(Spot(card))
            label()
            val more = session.nextExtra(card, condition)
            val count = session.shotsOf(card, condition).size
            screen.counter.text = "Carta $card de ${session.cards}: $count ${if (count == 1) "foto" else "fotos"}"
            screen.status.text = if (more == null) "$message Esta carta já tem ${session.round.positions} fotos, que é o máximo." else "$message Se quiser, tire outra desta carta: ${more.idea}, por exemplo."
            screen.another.isEnabled = more != null
            screen.next.isEnabled = true
            screen.skipGroup.isEnabled = true
            screen.proxy.isEnabled = true
            screen.enableZooms(true)
            screen.choose(true)
        }

        fun wait(message: String) {
            isBusy = true
            screen.status.text = message
            for (button in listOf(screen.shoot, screen.skip, screen.back, screen.skipGroup, screen.proxy, screen.send, screen.another, screen.next)) button.isEnabled = false
            screen.enableZooms(false)
        }

        /** Um toque num dos botões: leva a foto da tela, e trava os outros até acabar. */
        fun onTap(button: View, message: String, act: (Spot) -> Unit) = button.setOnClickListener {
            val spot = desk.take() ?: return@setOnClickListener
            wait(message)
            act(spot)
        }

        /** A próxima carta, ou a revisão, se a pilha acabou. */
        fun advance(card: Int, message: String) {
            val pile = session.place(card).first
            val next = session.next(condition)
            if (isRedo || next == null || session.place(next).first !== pile) {
                isBusy = false
                review(session, condition, pile)
                return
            }
            ready(message, Spot(next))
        }

        if (session.round.inGroups && !session.round.isSingle && !isRedo) screen.skipGroup.visibility = View.VISIBLE
        if (session.round.hasMarks) screen.proxy.visibility = View.VISIBLE
        label()
        wait("Abrindo a câmera...")
        work({ session.describe(rig.open()) }, onError = { cameraFailed(it) }) {
            zooms()
            if (isChoosing) return@work choose("A câmera voltou para a mesma carta.", first.card)
            ready(
                when {
                    first.isExtra -> extraHint(first)
                    session.recipe(first) == Recipe.TILT -> "Carta na moldura. Toque em Capturar e incline devagar."
                    session.recipe(first) == Recipe.SWAP -> "Uma carta na moldura e outra do lado. Toque em Capturar e troque uma pela outra."
                    else -> "Ponha a carta inteira dentro da moldura, em pé, e toque em Capturar."
                },
            )
        }

        preview.setOnTouchListener { _, event ->
            if (event.action == MotionEvent.ACTION_UP && !isBusy) rig.focus(event.x, event.y)
            true
        }
        onTap(screen.shoot, "Gravando. Não mexa na carta.") { spot ->
            val card = spot.card
            val recipe = session.recipe(spot)
            if (recipe == Recipe.TILT) screen.status.text = "Gravando. Incline a carta devagar, de um lado para o outro."
            if (recipe == Recipe.SWAP) screen.status.text = "Gravando. Troque a carta agora, com a mão."
            if (free() < RESERVE) {
                isBusy = false
                return@onTap full(session, condition)
            }
            work({
                val shot = rig.shoot(recipe)
                session.record(spot, condition) { folder -> ShotWriter(recipe).write(folder, spot, session.place(card).first, condition, shot) }
            }, onError = { ready("Não gravou a carta $spot: ${it.message}. Deixe a mesma carta e tente de novo.") }) {
                screen.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                if (mayHaveMore && !isRedo) choose("Gravada.", card) else advance(card, "Gravada. Pode trocar a carta.")
            }
        }
        onTap(screen.another, "Um instante...") { spot ->
            // Para um segundo toque no mesmo lugar não gravar antes de a pessoa mexer na carta.
            work({ session.nextExtra(spot.card, condition).also { settle() } }, onError = { choose("Não deu: ${it.message}.", spot.card) }) { more ->
                if (more == null) choose("", spot.card) else ready(extraHint(more), more)
            }
        }
        onTap(screen.next, "Um instante...") { spot ->
            work({ settle() }) { advance(spot.card, "Ponha a próxima carta na moldura e toque em Capturar.") }
        }
        onTap(screen.send, "Conferindo as fotos...") { spot ->
            val wasAsking = isAsking
            chooseComputer(session, condition, back = { capture(session, condition, spot, isRedo, isChoosing = wasAsking) }) {
                if (wasAsking) choose("Nada foi enviado.", spot.card) else ready("Nada foi enviado. Toque em Capturar para seguir.", spot)
            }
        }
        onTap(screen.proxy, "Um instante...") { spot ->
            val wasAsking = isAsking
            val isProxy = !session.isProxy(spot.card)
            fun back(message: String) = if (wasAsking) choose(message, spot.card) else ready(message, spot)
            work({ session.setProxy(spot.card, isProxy) }, onError = { back("A marca não mudou: ${it.message}.") }) {
                back(if (isProxy) "Carta ${spot.card} marcada como proxy." else "Carta ${spot.card} sem marca.")
            }
        }
        onTap(screen.skip, "Um instante...") { spot ->
            val card = spot.card
            if (spot.isExtra) return@onTap work({ settle() }) { choose("As fotos que já havia continuam.", card) }
            val wasTaken = session.isTaken(card, condition)
            work({ session.setSkipped(card, condition); settle() }, onError = { ready("Não pulou a carta $card: ${it.message}") }) {
                advance(card, if (wasTaken) "A carta $card ficou como estava." else "Carta $card pulada. Se foi sem querer, toque em Voltar uma.")
            }
        }
        onTap(screen.skipGroup, "Pulando o resto do grupo...") { spot -> skipGroup(session, condition, session.place(spot.card).first) }
        onTap(screen.back, "Voltando...") { spot ->
            val before = spot.card - 1
            val wasSkipped = session.isSkipped(before, condition)
            work({ if (wasSkipped) session.unskip(before, condition); settle() }, onError = { ready("Não voltou: ${it.message}") }) {
                when {
                    wasSkipped -> ready("A carta $before não está mais pulada.", Spot(before))
                    mayHaveMore -> choose("Para refazer uma foto, use Rever as fotos.", before)
                    else -> ready("Para refazer a carta $before, toque em Capturar. Para deixar como está, toque em Pular.", Spot(before))
                }
            }
        }
    }

    /** O zoom sugerido, entre os que este aparelho tem. É só sugestão. */
    private fun zoomHint(session: Session, card: Int): String {
        val rig = rig ?: return ""
        val wanted = session.round.zoomFor(card) ?: return ""
        val best = rig.zooms.last { it <= maxOf(wanted, 1.0) }
        return "Zoom sugerido: ${best.toInt()}x" + if (best == rig.zoom.ratio) "" else ". Toque em ${best.toInt()}x, se der"
    }

    private fun extraHint(spot: Spot) = "Foto ${spot.position} da mesma carta: ${spot.idea}, por exemplo. Toque em Capturar."

    // ---------- rever ----------

    private fun choosePile(session: Session, condition: Condition, piles: List<Pile>) = show("piles") {
        title("Rever as fotos")
        text(nameOf(condition))
        for (pile in piles) button(pile.title) { review(session, condition, pile) }
        button("Voltar") { home() }
    }

    private fun review(session: Session, condition: Condition, pile: Pile) {
        closeCamera()
        val pictures = ArrayList<Pair<Int, ImageView>>()
        show("review") {
            val cards = session.cardsOf(pile)
            // Só a fila única se abre antes de acabar.
            val isReady = cards.all { session.isTaken(it, condition) || session.isSkipped(it, condition) }
            title("${pile.title}: " + if (session.round.isSingle) "as suas fotos" else if (session.round.inGroups) "grupo pronto" else "pilha pronta")
            text("Toque numa foto para ver de perto e, se saiu cortada ou tremida, refazer." + if (session.round.positions > 1) " Ali também se tiram outras fotos da mesma carta." else "")
            val isLast = session.next(condition) == null
            button(
                when {
                    !isReady -> "Continuar"
                    session.round == Round.SECOND -> "Terminar a Leva 2"
                    !isLast -> if (session.round.inGroups) "Próximo grupo" else "Próxima pilha"
                    session.round == Round.FRESH -> "Terminar as fotos novas"
                    session.round == Round.LIGHT -> "Terminar a mesa clara"
                    session.round == Round.UNSEEN -> "Terminar as cartas inéditas"
                    session.round == Round.PILOT -> "Terminar o ensaio"
                    else -> "Terminar esta metade"
                },
                isMain = true,
            ) {
                if (!isReady) return@button resume()
                work({ session.setReviewed(pile, condition) }) {
                    // Pode haver outra revisão pendente: só termina quando não há nenhuma.
                    if (session.isDone(condition)) halfDone(session, condition) else resume()
                }
            }
            if (session.hasPhotos(condition)) {
                button("Enviar o que já tirei") { chooseComputer(session, condition, back = { review(session, condition, pile) }) }
                text(if (session.wasCopied(condition)) "Tudo o que você tirou já foi copiado." else unsent(session))
            }
            val more = session.cardsOf(pile).associateWith { session.shotsOf(it, condition).size }.filterValues { it > 1 }
            if (more.isNotEmpty()) text("Com mais de uma foto: " + more.entries.joinToString { (card, count) -> "carta $card, $count fotos" } + ".")
            if (session.round.hasMarks) {
                val proxies = session.proxies(condition)
                text(if (proxies.isEmpty()) "Nenhuma carta marcada como proxy." else "Marcadas como proxy: ${proxies.joinToString()}.")
                text("Para mudar a marca, toque na foto.")
            }
            for (row in cards.filter { isReady || session.isTaken(it, condition) || session.isSkipped(it, condition) }.chunked(3)) {
                row(row.map { card ->
                    if (session.isTaken(card, condition)) {
                        ImageView(this@MainActivity).apply {
                            contentDescription = "Carta $card"
                            adjustViewBounds = true
                            minimumHeight = 200
                            setOnClickListener { look(session, condition, pile, Spot(card)) }
                            pictures += card to this
                        }
                    } else {
                        action("Carta $card, pulada. Gravar") { capture(session, condition, Spot(card), isRedo = true) }
                    }
                })
            }
        }
        val mine = screen
        for ((card, view) in pictures) {
            // Foto que não abre fica vazia aqui e aparece para refazer na hora de copiar.
            work({ if (mine == screen) picture(session, condition, Spot(card), 360) else null }, onError = {}) { view.setImageBitmap(it) }
        }
    }

    /** Uma foto grande, a mesma que vai para o computador, e as outras da mesma carta. */
    private fun look(session: Session, condition: Condition, pile: Pile, spot: Spot) {
        lateinit var view: ImageView
        val card = spot.card
        val others = session.shotsOf(card, condition) - spot
        val more = session.nextExtra(card, condition)
        show("look") {
            title(if (spot.isExtra || others.isNotEmpty()) "Carta $card, foto ${spot.position}" else "Carta $card")
            if (session.round.hasMarks) {
                val isProxy = session.isProxy(card)
                text(if (isProxy) "Esta carta está marcada como proxy." else "Esta carta está sem marca.")
                button(if (isProxy) "Tirar a marca de proxy" else PROXY_OFF) {
                    work({ session.setProxy(card, !isProxy) }) { look(session, condition, pile, spot) }
                }
            }
            button(if (spot.isExtra || others.isNotEmpty()) "Refazer esta foto" else "Refazer esta carta") { capture(session, condition, spot, isRedo = true) }
            if (spot.isExtra) {
                button("Apagar esta foto") { askRemove(session, condition, spot) { look(session, condition, pile, Spot(card)) } }
            }
            for (other in others) button("Ver a foto ${other.position}") { look(session, condition, pile, other) }
            if (more != null) button("Outra foto desta carta") { capture(session, condition, more, isRedo = true) }
            button("Voltar às fotos", isMain = true) { review(session, condition, pile) }
            view = image("Foto da carta $card")
        }
        goBack = { review(session, condition, pile) }
        val mine = screen
        work({ picture(session, condition, spot, 1400) }) { if (mine == screen) view.setImageBitmap(it) }
    }

    private fun askRemove(session: Session, condition: Condition, spot: Spot, done: () -> Unit) =
        ask("Apagar a foto ${spot.position} da carta ${spot.card}?", "As outras fotos desta carta ficam como estão.", "Apagar") {
            work({ session.removeExtra(spot, condition) }) { done() }
        }

    private fun picture(session: Session, condition: Condition, spot: Spot, width: Int): Bitmap {
        val file = session.photo(spot, condition).path
        val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file, options)
        options.inSampleSize = (minOf(options.outWidth, options.outHeight) / width).coerceAtLeast(1)
        options.inJustDecodeBounds = false
        return checkNotNull(BitmapFactory.decodeFile(file, options)) { "a foto da carta $spot não abre. Refaça essa foto" }
            .upright(session.rotation(spot, condition))
    }

    private fun halfDone(session: Session, condition: Condition) = if (session.round.inGroups) home() else show("half") {
        val isPilot = session.round == Round.PILOT
        title(if (isPilot) "Ensaio pronto" else if (condition == Condition.GOOD) "Primeira metade pronta" else "Segunda metade pronta")
        text("Primeiro meça os tempos, depois copie para o computador. " + if (isPilot) "Espere o ok antes de fazer o teste." else "Depois de copiar, você pode apagar esta metade e ganhar o espaço de volta.")
        val measures = !session.timings.exists()
        if (measures) button("Medir tempos", isMain = true) { measure(session) }
        button("Preparar para copiar", isMain = !measures) { choosePlace(session, condition) }
        if (!isPilot && condition == Condition.GOOD) button("Seguir para a segunda metade") { resume() }
        button("Parar por agora") { home() }
    }

    // ---------- medir ----------

    private fun measure(session: Session) {
        val preview = PreviewView(this)
        lateinit var status: TextView
        show("measuring") {
            title("Medindo")
            text("Deixe o celular parado, com uma carta inteira aparecendo na imagem abaixo. Não feche o aplicativo.")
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
            failed(it)
        }) {
            isBusy = false
            closeCamera()
            timings(session)
        }
    }

    private fun askRead() = show(READING) {
        title("Testar o leitor")
        text("Comece com o celular frio: sem uso pesado nos últimos 10 minutos, e fora do carregador.")
        text("Leva uns 10 minutos. Deixe o celular parado, com esta tela aberta, e não abra outro aplicativo.")
        button("Começar o teste", isMain = true) { read() }
        button("Voltar ao começo") { start() }
    }

    private fun read() {
        lateinit var status: TextView
        show(READING) {
            title("Testando o leitor")
            text("Deixe o celular parado, com esta tela aberta.")
            status = text("Preparando...")
            button("Parar o teste") {
                status.text = "Parando..."
                test?.stop()
            }
        }
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        isBusy = true
        val test = Reading(this, root) { step -> runOnUiThread { status.text = "Agora: $step" } }.also { this.test = it }
        work({ test.run() }, onError = {
            isBusy = false
            this.test = null
            start()
            if (it.message != Reading.STOPPED) failed(it)
        }) {
            isBusy = false
            this.test = null
            reading()
        }
    }

    private fun reading() {
        val result = runCatching { Session.reading(root).readText() }.getOrElse { return failed(it) }
        show(READING) {
            title("O que o leitor fez")
            text("Toque em Copiar resultado e cole na conversa. Se gravar a mesa clara, ele também vai junto com as fotos dela.")
            copyButton("leitor", result)
            button("Voltar ao começo") { start() }
            text(result)
        }
    }

    private fun Column.copyButton(label: String, content: String) = button("Copiar resultado") {
        getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText(label, content))
        Toast.makeText(this@MainActivity, "Copiado", Toast.LENGTH_SHORT).show()
    }

    private fun timings(session: Session) {
        val result = runCatching { session.timings.readText() }.getOrElse { return failed(it) }
        show("timings") {
            title("Tempos deste celular")
            button("Preparar para copiar as fotos", isMain = true) { choosePlace(session, session.conditions.last { !session.wasErased(it) }) }
            copyButton("tempos", result)
            button("Voltar") { home() }
            text(result)
        }
    }

    private fun full(session: Session, condition: Condition) {
        closeCamera()
        val left = session.next(condition)?.let { session.cards - it + 1 } ?: 1
        show("full") {
            title("Pouco espaço no celular")
            text("O que já foi gravado está guardado. Para as $left cartas que faltam, libere ${size(session.recipe.bytes * left + RESERVE - free())}.")
            text((if (round.inGroups) "Libere espaço" else "Copie e apague a metade pronta, ou libere espaço,") + " e toque em Continuar na tela anterior." + keepOthers())
            button("Voltar", isMain = true) { home() }
        }
    }

    private fun cameraFailed(error: Throwable) {
        isBusy = false
        closeCamera()
        show("failed") {
            title("A câmera não abriu")
            text(error.message ?: error.toString())
            text("Feche outros aplicativos que usem a câmera e tente de novo.")
            button("Tentar de novo", isMain = true) { resume() }
            button("Voltar") { home() }
        }
    }

    // ---------- copiar ----------

    private fun choosePlace(session: Session, condition: Condition) {
        work({ session.damaged(condition) to session.bytes(condition) }) { (damaged, need) ->
            if (damaged.isNotEmpty()) return@work repair(session, condition, damaged)
            if (free() < need + COPY_MARGIN) {
                return@work tell("Falta espaço para a cópia", "A cópia ocupa ${size(need)}, e há ${size(free())} livres. Libere ${size(need + COPY_MARGIN - free())}." + keepOthers())
            }
            packing = condition
            val name = "prova-captura-${session.round.key}" + (if (session.round.halves > 1) "-${condition.key}" else "") + ".zip"
            runCatching { pickPlace.launch(name) }.onFailure {
                packing = null
                failed(it)
            }
        }
    }

    /** Uma captura sem um arquivo, ou com ele cortado, não serve no computador: refaz antes de copiar. */
    private fun repair(session: Session, condition: Condition, damaged: List<Spot>) = show("repair") {
        title("Refaça antes de copiar")
        text("Estas cartas ficaram com foto faltando ou cortada. Grave cada uma de novo.")
        for (spot in damaged) {
            // Sem a principal, a extra não se refaz: primeiro a carta.
            if (!spot.isExtra || session.isTaken(spot.card, condition)) {
                button("Refazer a carta $spot, ${session.place(spot.card).first.title}") { capture(session, condition, spot, isRedo = true) }
            }
            if (spot.isExtra) button("Apagar a foto ${spot.position} da carta ${spot.card}") { askRemove(session, condition, spot) { home() } }
        }
        button("Voltar") { home() }
    }

    private class Copied(val name: String, val trouble: String?)

    private fun pack(condition: Condition, place: Uri) {
        val session = session ?: return tell("A cópia não começou", "Abra de novo e toque em Preparar para copiar.")
        if (!isLocal(place.authority)) {
            runCatching { DocumentsContract.deleteDocument(contentResolver, place) }
            return tell("Escolha uma pasta deste celular", "Esse lugar é de outro aplicativo ou da nuvem, e as fotos só podem ficar no aparelho. Nada foi copiado. Escolha Download.")
        }
        lateinit var status: TextView
        show("packing") {
            title("Copiando")
            status = text("Não feche o aplicativo.")
        }
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        isBusy = true
        work({
            val total = session.bytes(condition).coerceAtLeast(1)
            var shown = ""
            fun progress(what: String, done: Long) {
                val now = "$what: ${(done * 100 / total).coerceAtMost(100)}%. Não feche o aplicativo."
                if (now == shown) return
                shown = now
                runOnUiThread { status.text = now }
            }
            val list = checkNotNull(contentResolver.openFileDescriptor(place, "w")) { "não consegui escrever nessa pasta" }.use { file ->
                val out = object : FilterOutputStream(FileOutputStream(file.fileDescriptor)) {
                    override fun write(bytes: ByteArray, from: Int, length: Int) = out.write(bytes, from, length)

                    // Quem fecha é o Android, depois de os bytes chegarem ao disco.
                    override fun close() = flush()
                }
                session.pack(condition, out) { progress("Copiando", it) }.also { file.fileDescriptor.sync() }
            }
            checkNotNull(contentResolver.openFileDescriptor(place, "r")) { "não consegui ler a cópia" }.use { file ->
                Session.verify(FileInputStream(file.fileDescriptor).channel, list) { progress("Conferindo", it) }
            }
            // A cópia está boa daqui em diante. Se só a anotação falhar, ela fica.
            Copied(runCatching { nameOf(place) }.getOrDefault(NEWEST), runCatching { session.setCopied(condition) }.exceptionOrNull()?.let { it.message ?: it.toString() })
        }, onError = { error ->
            isBusy = false
            // Cópia pela metade engana: melhor não deixar nenhuma.
            val isGone = runCatching { DocumentsContract.deleteDocument(contentResolver, place) }.getOrDefault(false)
            home()
            tell("A cópia não terminou", "${error.message ?: error}. As fotos continuam no aplicativo." + if (isGone) "" else " Apague da pasta o arquivo que ficou pela metade.")
        }) { copied ->
            isBusy = false
            show("packed") {
                title("Cópia pronta e conferida")
                text("Está na pasta que você escolheu, com o nome:")
                heading(copied.name)
                if (copied.trouble != null) text("A cópia está boa, mas o aplicativo não conseguiu anotar que ela foi feita (${copied.trouble}). Ele vai continuar dizendo que falta copiar.")
                text("Ligue o celular ao computador pelo cabo e copie esse arquivo. Depois do ok, apague o arquivo da pasta: o aplicativo não apaga por você.")
                button("Voltar", isMain = true) { home() }
            }
        }
    }

    // ---------- enviar ----------

    /**
     * A câmera procura o QR que o programa do computador mostra. Depois do envio, volta para `back`.
     * Se nem começar, quem chamou continua na tela, e `stay` a destrava.
     */
    private fun chooseComputer(session: Session, condition: Condition, back: () -> Unit = ::home, stay: () -> Unit = {}) {
        // Do Android 17 em diante, falar com a rede de casa pede licença.
        if (Build.VERSION.SDK_INT >= 37 && checkSelfPermission(LOCAL_NETWORK) != PackageManager.PERMISSION_GRANTED) {
            stay()
            return askNetwork.launch(LOCAL_NETWORK)
        }
        val wifi = HomeNetwork(this)
        val mine = screen
        work({
            wifi.find()
            session.damaged(condition)
        }, onError = {
            if (mine == screen) stay()
            tell("Não dá para enviar agora", it.message ?: it.toString())
        }) { damaged ->
            // A pessoa saiu desta tela enquanto se conferia.
            if (mine != screen) return@work
            isBusy = false
            if (damaged.isEmpty()) scan(session, condition, wifi, back) else repair(session, condition, damaged)
        }
    }

    private fun scan(session: Session, condition: Condition, wifi: HomeNetwork, back: () -> Unit) {
        closeCamera()
        val preview = PreviewView(this)
        lateinit var status: TextView
        show("scan") {
            title("Aponte para o computador")
            text("No computador, abra o Receber fotos. Aponte a câmera para o quadrado que aparece lá, de perto, até ele ocupar metade da imagem.")
            view(preview, 380)
            status = text("Abrindo a câmera...")
            // Sair com a câmera ainda abrindo a deixaria ligada, sem dono.
            button("Voltar") { if (!isBusy) back() }
        }
        goBack = back
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        val mine = screen
        val rig = CameraRig(this, preview).also { this.rig = it }
        isBusy = true
        work({
            rig.open()
            QrReader()
        }, onError = {
            isBusy = false
            back()
            failed(it)
        }) { reader ->
            isBusy = false
            if (mine != screen) return@work
            status.text = "Procurando o quadrado..."
            rig.watch { image ->
                val text = reader.read(image) ?: return@watch
                val invite = runCatching { Invite.read(text) }
                runOnUiThread {
                    // Dois quadros podem ler o mesmo QR: o primeiro troca a tela, e o segundo não vale.
                    if (mine == screen) invite.fold({ send(session, condition, wifi, it, back) }) { status.text = it.message }
                }
            }
        }
    }

    private fun send(session: Session, condition: Condition, wifi: HomeNetwork, invite: Invite, back: () -> Unit) {
        closeCamera()
        lateinit var status: TextView
        show("sending") {
            title("Enviando")
            status = text("Ligando para o computador ${invite.address.hostAddress}...")
        }
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        isBusy = true
        work({
            val total = session.bytes(condition).coerceAtLeast(1)
            var shown = -1L
            val name = Sender(invite) { wifi.connect(invite) }.send(total) { out ->
                session.pack(condition, out) { done ->
                    val percent = (done * 100 / total).coerceAtMost(100)
                    if (percent != shown) runOnUiThread { status.text = if (percent < 100) "Enviando: $percent%. Não feche o aplicativo." else "O computador está conferindo as fotos. Não feche o aplicativo." }
                    shown = percent
                }
            }
            // Chegou e foi conferida no computador. Só daqui em diante ela conta como copiada.
            Copied(name, runCatching { session.setCopied(condition) }.exceptionOrNull()?.let { it.message ?: it.toString() })
        }, onError = { error ->
            isBusy = false
            back()
            tell("O envio não terminou", "${error.message ?: error}. As fotos continuam no aplicativo. Para tentar de novo, toque em Enviar e aponte para o quadrado que está agora no computador.")
        }) { sent ->
            isBusy = false
            show("sent") {
                title("As fotos chegaram ao computador")
                text("Ele conferiu tudo e guardou com o nome:")
                heading(sent.name)
                if (sent.trouble != null) text("O envio está bom, mas o aplicativo não conseguiu anotar que ele foi feito (${sent.trouble}). Ele vai continuar dizendo que falta copiar.")
                button("Voltar", isMain = true) { back() }
            }
            goBack = back
        }
    }

    /** O nome que o arquivo recebeu: com outro igual na pasta, o Android acrescenta um número. */
    private fun nameOf(place: Uri): String =
        contentResolver.query(place, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { row -> if (row.moveToFirst()) row.getString(0) else null } ?: NEWEST

    // ---------- apoio ----------

    private fun show(name: String, fill: Column.() -> Unit) {
        val column = Column(this)
        column.fill()
        show(name, column.scroll)
    }

    private fun show(name: String, view: View) {
        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        screen++
        goBack = null
        frame.removeAllViews()
        frame.tag = name
        frame.addView(view)
        frame.requestApplyInsets()
    }

    private fun closeCamera() {
        rig?.release()
        rig = null
    }

    /** Faz fora da thread da tela e volta para ela. Se a tela já fechou, o fim não interessa mais. */
    private fun <T> work(job: () -> T, onError: (Throwable) -> Unit = { failed(it) }, done: (T) -> Unit) {
        worker.execute {
            val result = runCatching(job)
            runOnUiThread {
                if (isDestroyed) return@runOnUiThread
                result.fold(done, onError)
            }
        }
    }

    /** A carta da tela vai mudar: um toque dado antes de a pessoa ver o número novo não pode valer para ele. */
    private fun settle() = Thread.sleep(SETTLE_MS)

    private fun free() = StatFs(filesDir.path).availableBytes

    /** Quanto falta liberar para gravar isto e ainda sobrar a folga. */
    private fun lack(need: Long) = need + RESERVE - free()

    private fun hasSpace(need: Long): Boolean {
        val lack = lack(need)
        if (lack <= 0) return true
        tell("Falta espaço", "Preciso de ${size(need)} para o que falta, mais ${size(RESERVE)} de folga. Libere ${size(lack)} e tente de novo." + keepOthers())
        return false
    }

    /** O que tem de caber para começar. Em grupos ninguém sabe quantas serão: basta a próxima. */
    private fun need(recipe: Recipe, cards: Int) = recipe.bytes * if (round.inGroups) 1 else cards

    /** Quem grava em grupos tem as do teste no celular, e elas não são espaço a liberar. */
    private fun keepOthers() = if (round.inGroups) " Não apague as fotos do teste para isso." else ""

    private fun size(bytes: Long) = Formatter.formatShortFileSize(this, bytes)

    private fun failed(error: Throwable) = tell("Não deu certo", error.message ?: error.toString())

    private fun tell(title: String, message: String) {
        AlertDialog.Builder(this).setTitle(title).setMessage(message).setPositiveButton("Entendi", null).show()
    }

    private fun ask(title: String, message: String, yes: String, act: () -> Unit) {
        AlertDialog.Builder(this).setTitle(title).setMessage(message).setNegativeButton("Cancelar", null)
            .setPositiveButton(yes) { _, _ -> act() }.show()
    }

    private companion object {
        /**
         * Uma fila só no processo inteiro: se a tela for refeita no meio de uma gravação, a nova
         * espera a gravação acabar antes de abrir a sessão.
         */
        val worker = Executors.newSingleThreadExecutor()

        const val START = "start"
        const val HOME = "home"
        const val BROKEN = "broken"
        const val READING = "reading"
        const val SKIPPING = "skipping"
        const val ROUND = "round"
        const val PACKING = "packing"
        const val LOCAL_NETWORK = "android.permission.ACCESS_LOCAL_NETWORK"
        const val NEWEST = "o prova-captura mais novo da pasta"

        const val SETTLE_MS = 1_000L

        /** O que o teste nunca ocupa, para o celular não ficar sem espaço. */
        const val RESERVE = 1_000_000_000L
        const val COPY_MARGIN = 200_000_000L
    }
}
