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

    /** Só nas fotos novas, onde qualquer grupo pode ficar pela metade. */
    val skipGroup = context.action("Pular o resto do grupo", isMain = false).apply { visibility = GONE }

    init {
        orientation = VERTICAL
        val side = context.dp(12)
        setPadding(side, side, side, side)
        addView(counter)
        addView(pile)
        val camera = FrameLayout(context).apply {
            addView(preview, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            addView(GuideView(context), FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        }
        addView(camera, LayoutParams(MATCH_PARENT, 0, 1f).apply { topMargin = side })
        addView(status, LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = side })
        val row = LinearLayout(context)
        row.addView(back, LayoutParams(0, WRAP_CONTENT, 1f))
        row.addView(shoot, LayoutParams(0, WRAP_CONTENT, 2f))
        row.addView(skip, LayoutParams(0, WRAP_CONTENT, 1f))
        addView(row, LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = side })
        addView(skipGroup, LayoutParams(MATCH_PARENT, WRAP_CONTENT))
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
