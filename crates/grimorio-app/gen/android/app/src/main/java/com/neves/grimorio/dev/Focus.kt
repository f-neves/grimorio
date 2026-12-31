package com.neves.grimorio.dev

/** Quanto o foco se perdeu desde que a câmera abriu, e quanto levou para voltar. Só conta. */
class Focus {
  private var frames = 0
  private var focused = 0
  private var losses = 0
  private val returns = ArrayList<Long>()
  private var lostAt: Long? = null
  private var hasFocused = false

  /** Um quadro, com o estado do foco como o Android o escreve. Procurar é estar sem foco. */
  @Synchronized
  fun see(state: Int?, atMs: Long) {
    val isFocused = when (state) {
      PASSIVE_FOCUSED, FOCUSED_LOCKED -> true
      PASSIVE_SCAN, ACTIVE_SCAN, NOT_FOCUSED_LOCKED, PASSIVE_UNFOCUSED -> false
      // Parado, ou a lente não diz.
      else -> return
    }
    frames++
    if (isFocused) {
      focused++
      hasFocused = true
      lostAt?.let { if (returns.size < KEPT) returns.add(atMs - it) }
      lostAt = null
    } else if (hasFocused && lostAt == null) {
      // A procura da abertura não é perda.
      losses++
      lostAt = atMs
    }
  }

  @Synchronized
  fun count() = Count(frames, focused, losses, returns.sorted())

  /** As voltas vêm da mais curta à mais longa, em milissegundos. */
  data class Count(val frames: Int, val focused: Int, val losses: Int, val returns: List<Long>)

  private companion object {
    // Os de `CaptureResult.CONTROL_AF_STATE`.
    const val PASSIVE_SCAN = 1
    const val PASSIVE_FOCUSED = 2
    const val ACTIVE_SCAN = 3
    const val FOCUSED_LOCKED = 4
    const val NOT_FOCUSED_LOCKED = 5
    const val PASSIVE_UNFOCUSED = 6
    const val KEPT = 2000
  }
}
