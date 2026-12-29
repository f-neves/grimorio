package com.neves.grimorio.dev

import androidx.camera.core.ImageProxy

/** A passagem do quadro da câmera para o Rust (`grimorio-frame`). Os pontos são copiados. */
object FrameLink {
  private val planes = Array(3) { ByteArray(0) }
  private val sizes = IntArray(10)

  /** Só a thread dos quadros chama. Devolve se o leitor recebeu: ocupado, ele larga o quadro. */
  fun send(image: ImageProxy): Boolean {
    val start = System.nanoTime()
    sizes[0] = image.width
    sizes[1] = image.height
    sizes[2] = image.imageInfo.rotationDegrees
    image.planes.forEachIndexed { at, plane ->
      val points = plane.buffer
      points.rewind()
      // O tamanho só muda quando a câmera abre de outro jeito.
      if (planes[at].size != points.remaining()) planes[at] = ByteArray(points.remaining())
      points.get(planes[at])
      sizes[3 + 2 * at] = plane.rowStride
      sizes[4 + 2 * at] = plane.pixelStride
    }
    sizes[9] = ((System.nanoTime() - start) / 1000).toInt()
    return push(sizes, planes[0], planes[1], planes[2])
  }

  /** O nome e a ordem são os que o Rust exporta. */
  @JvmStatic
  private external fun push(sizes: IntArray, light: ByteArray, blue: ByteArray, red: ByteArray): Boolean
}