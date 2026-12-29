package com.neves.grimorio.prova

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Matrix
import android.graphics.Paint
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.camera.view.PreviewView

private const val ACCENT = 0xFFFFD54A.toInt()
const val PROXY_OFF = "É proxy"
const val PROXY_ON = "Marcada: proxy"

private fun Context.dp(value: Int) = (value * resources.displayMetrics.density).toInt()

private fun Context.words(content: String, size: Float) = TextView(this).apply {
    text = content
    textSize = size
    setTextColor(Color.WHITE)
}

private fun Context.action(content: String, isMain: Boolean) = Button(this).apply {
    text = content
    isAllCaps = false
    textSize = 17f
    minHeight = dp(56)
    if (isMain) {
        backgroundTintList = android.content.res.ColorStateList(
            arrayOf(intArrayOf(android.R.attr.state_enabled), intArrayOf()),
            intArrayOf(ACCENT, Color.DKGRAY),
        )
        setTextColor(Color.BLACK)
    }
}

/** Uma tela de texto e botões, de cima para baixo. */
class Column(private val context: Context) {
    private val column = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        val side = context.dp(20)
        setPadding(side, side, side, side)
    }
    val scroll = ScrollView(context).apply { addView(column) }

    private fun <T : View> add(view: T, top: Int): T {
        column.addView(view, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = context.dp(top) })
        return view
    }

    fun title(content: String) = add(context.words(content, 26f), 4)
    fun heading(content: String) = add(context.words(content, 20f).apply { setTextColor(ACCENT) }, 28)
    fun text(content: String) = add(context.words(content, 17f), 12)

    fun button(content: String, isMain: Boolean = false, act: () -> Unit) =
        add(context.action(content, isMain).apply { setOnClickListener { act() } }, 12)

    fun view(view: View, height: Int) = column.addView(view, LinearLayout.LayoutParams(MATCH_PARENT, context.dp(height)).apply { topMargin = context.dp(12) })

    fun action(content: String, act: () -> Unit): View = context.action(content, isMain = false).apply { setOnClickListener { act() } }

    fun image(description: String) = add(ImageView(context).apply {
        contentDescription = description
        adjustViewBounds = true
    }, 12)

    /** Até três lado a lado, do mesmo tamanho. */
    fun row(views: List<View>) {
        val row = LinearLayout(context)
        for (at in 0 until 3) {
            row.addView(views.getOrNull(at) ?: View(context), LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f).apply { setMargins(4, 4, 4, 4) })
        }
        add(row, 4)
    }
}

/** A câmera no meio, com a moldura, e os botões embaixo, ao alcance do polegar. */
@SuppressLint("ViewConstructor")
class CaptureScreen(context: Context, preview: PreviewView) : LinearLayout(context) {
    val counter = context.words("", 24f)
    val pile = context.words("", 15f)
    val status = context.words("", 17f).apply {
        gravity = Gravity.CENTER
        minLines = 2
    }
    val shoot = context.action("Capturar", isMain = true)
    val back = context.action("Voltar uma", isMain = false)
    val skip = context.action("Pular", isMain = false)

    /** Só nas gravações em grupos, onde qualquer um pode ficar pela metade. */
    val skipGroup = context.action("Pular o resto do grupo", isMain = false).apply {
        visibility = GONE
        textSize = 14f
    }
    val send = context.action("Enviar o que já tirei", isMain = false).apply { textSize = 14f }

    /** Só na gravação que tem marcas. Fica à mão antes e depois da foto. */
    val proxy = context.action("", isMain = false).apply { visibility = GONE }

    fun showProxy(isMarked: Boolean) {
        proxy.text = if (isMarked) PROXY_ON else PROXY_OFF
        proxy.setTextColor(if (isMarked) ACCENT else Color.WHITE)
    }

    /** Se há fotos que ainda não saíram daqui. */
    val sent = context.words("", 14f)

    /** No lugar dos botões de gravar, depois de uma foto, quando a carta pode ter mais. */
    val another = context.action("Outra foto desta carta", isMain = false)
    val next = context.action("Próxima carta", isMain = true)

    /** Por cima da imagem, no alto: aparece e some sem mexer no resto. */
    val hint = context.words("", 17f).apply {
        setBackgroundColor(0xCC000000.toInt())
        gravity = Gravity.CENTER
        visibility = INVISIBLE
        val pad = context.dp(8)
        setPadding(pad, pad, pad, pad)
    }
    private val zooms = LinearLayout(context)
    private val shooting = LinearLayout(context)
    private val choosing = LinearLayout(context).apply { visibility = GONE }

    /** Depois da foto, a escolha entre mais uma desta carta e a próxima. */
    fun choose(isChoosing: Boolean) {
        shooting.visibility = if (isChoosing) GONE else VISIBLE
        choosing.visibility = if (isChoosing) VISIBLE else GONE
    }

    /** Um botão para cada zoom que o aparelho alcança. Com um só, nenhum aparece. */
    fun showZooms(choices: List<Double>, now: Double, pick: (Double) -> Unit) {
        zooms.removeAllViews()
        if (choices.size < 2) return
        for (ratio in choices) {
            val button = context.action("${ratio.toInt()}x", isMain = ratio == now).apply {
                minHeight = context.dp(40)
                minimumHeight = context.dp(40)
                contentDescription = "Zoom ${ratio.toInt()}x" + if (ratio == now) ", em uso" else ""
                isEnabled = areZoomsOn
                setOnClickListener { pick(ratio) }
            }
            zooms.addView(button, LayoutParams(context.dp(68), context.dp(46)))
        }
    }

    private var areZoomsOn = true

    fun enableZooms(isOn: Boolean) {
        areZoomsOn = isOn
        for (at in 0 until zooms.childCount) zooms.getChildAt(at).isEnabled = isOn
    }

    init {
        orientation = VERTICAL
        val side = context.dp(8)
        // A imagem vai de ponta a ponta; só os textos e os botões têm margem.
        fun inset(top: Int = 0) = LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { setMargins(side, top, side, 0) }
        addView(counter, inset())
        addView(pile, inset())
        addView(sent, inset())
        val camera = FrameLayout(context).apply {
            addView(preview, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            addView(GuideView(context), FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            addView(hint, FrameLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT, Gravity.TOP))
            // Na faixa que sobra embaixo da moldura: fora da imagem, eles a encolheriam.
            addView(zooms, FrameLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT, Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL))
        }
        addView(camera, LayoutParams(MATCH_PARENT, 0, 1f).apply { topMargin = side / 2 })
        addView(status, inset())
        shooting.addView(back, LayoutParams(0, WRAP_CONTENT, 1f))
        shooting.addView(shoot, LayoutParams(0, WRAP_CONTENT, 2f))
        shooting.addView(skip, LayoutParams(0, WRAP_CONTENT, 1f))
        addView(shooting, inset())
        choosing.addView(another, LayoutParams(0, MATCH_PARENT, 1f))
        choosing.addView(next, LayoutParams(0, MATCH_PARENT, 1f))
        addView(choosing, inset())
        val last = LinearLayout(context)
        last.addView(send, LayoutParams(0, MATCH_PARENT, 1f))
        last.addView(skipGroup, LayoutParams(0, MATCH_PARENT, 1f))
        last.addView(proxy, LayoutParams(0, MATCH_PARENT, 1f))
        addView(last, inset().apply { bottomMargin = side / 2 })
    }
}

/** A moldura por cima da imagem da câmera, que é 3:4 e fica inteira e centrada na área. */
private class GuideView(context: Context) : View(context) {
    private val line = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        color = ACCENT
        strokeWidth = context.dp(3).toFloat()
    }

    override fun onDraw(canvas: Canvas) {
        val imageHeight = minOf(height.toFloat(), width * 4 / 3f)
        val imageWidth = imageHeight * 3 / 4
        val tall = (Guide.HEIGHT * imageHeight).toFloat()
        val wide = (Guide.width(imageWidth.toInt(), imageHeight.toInt()) * imageWidth).toFloat()
        val left = (width - wide) / 2
        val top = (height - tall) / 2
        val round = context.dp(8).toFloat()
        canvas.drawRoundRect(left, top, left + wide, top + tall, round, round, line)
    }
}

fun Bitmap.upright(rotation: Int): Bitmap =
    if (rotation == 0) this else Bitmap.createBitmap(this, 0, 0, width, height, Matrix().apply { postRotate(rotation.toFloat()) }, true)
