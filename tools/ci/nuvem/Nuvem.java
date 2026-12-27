package ensaio.nuvem;

import android.database.Cursor;
import android.database.MatrixCursor;
import android.os.CancellationSignal;
import android.os.ParcelFileDescriptor;
import android.provider.DocumentsContract.Document;
import android.provider.DocumentsContract.Root;
import android.provider.DocumentsProvider;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * Um provedor que não tem o arquivo no aparelho, como o de uma nuvem. Cinco jeitos de entregar:
 * por um cano, com o tamanho ou sem ele, baixando a cada abertura para um arquivo novo, baixando
 * uma vez só, para um arquivo que fica guardado, e nunca, como a nuvem que não responde.
 *
 * Também aceita criar arquivo. O nome diz o que acontece ao gravar: "recusa" não abre, "surda" abre
 * um cano que ninguém lê, "corta" para de ler no meio, e os outros chegam inteiros. O que chegou
 * fica em `files/`, onde o roteiro confere. A "Nuvem lenta" só começa a ler depois de 15 segundos: o
 * que passa do que cabe no cano, 64 kB, espera.
 *
 * O arquivo que já está em `files/` sai dele mesmo, ou por um cano se o nome começa por "cano-". Com
 * "sem-tamanho" no nome, a nuvem não diz quantos bytes ele tem.
 */
public class Nuvem extends DocumentsProvider {
  static final int SIZE = 20 * 1024 * 1024;
  static final String[] NAMES = {"cano.db", "cano-sem-tamanho.db", "baixado.db", "guardado.db", "travado.db"};

  @Override
  public boolean onCreate() {
    return true;
  }

  @Override
  public Cursor queryRoots(String[] projection) {
    MatrixCursor roots = new MatrixCursor(new String[] {
      Root.COLUMN_ROOT_ID, Root.COLUMN_DOCUMENT_ID, Root.COLUMN_TITLE, Root.COLUMN_FLAGS, Root.COLUMN_ICON});
    roots.addRow(new Object[] {"raiz", "raiz", "Nuvem de ensaio", Root.FLAG_SUPPORTS_CREATE, android.R.drawable.ic_menu_upload});
    roots.addRow(new Object[] {"lenta", "lenta", "Nuvem lenta", Root.FLAG_SUPPORTS_CREATE, android.R.drawable.ic_menu_upload});
    return roots;
  }

  private static MatrixCursor table() {
    return new MatrixCursor(new String[] {
      Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE,
      Document.COLUMN_SIZE, Document.COLUMN_FLAGS, Document.COLUMN_LAST_MODIFIED});
  }

  private File made(String id) {
    return new File(getContext().getFilesDir(), id);
  }

  private void add(MatrixCursor table, String id) {
    if (made(id).exists()) {
      table.addRow(new Object[] {id, id, "text/csv", id.contains("sem-tamanho") ? null : (Object) made(id).length(),
        Document.FLAG_SUPPORTS_WRITE | Document.FLAG_SUPPORTS_DELETE, 1700000000000L});
      return;
    }
    boolean isFolder = id.equals("raiz") || id.equals("lenta");
    Object size = isFolder || id.contains("sem-tamanho") ? null : (Object) SIZE;
    table.addRow(new Object[] {
      id, isFolder ? "Pasta " + id : id, isFolder ? Document.MIME_TYPE_DIR : "application/octet-stream", size,
      isFolder ? Document.FLAG_DIR_SUPPORTS_CREATE : 0, 1700000000000L});
  }

  @Override
  public Cursor queryDocument(String id, String[] projection) {
    MatrixCursor table = table();
    add(table, id);
    return table;
  }

  @Override
  public Cursor queryChildDocuments(String parent, String[] projection, String order) {
    MatrixCursor table = table();
    for (String name : NAMES) add(table, name);
    for (String name : getContext().getFilesDir().list()) add(table, name);
    return table;
  }

  @Override
  public String createDocument(String parent, String mime, String asked) throws FileNotFoundException {
    String name = parent.equals("lenta") ? "lenta-" + asked : asked;
    try {
      if (!made(name).createNewFile()) throw new IOException("já existe");
      return name;
    } catch (IOException error) {
      throw new FileNotFoundException(error.toString());
    }
  }

  @Override
  public void deleteDocument(String id) throws FileNotFoundException {
    android.util.Log.i("Nuvem", "apagou " + id);
    if (!made(id).delete()) throw new FileNotFoundException(id);
  }

  /** O cano por onde o arquivo chega. */
  private ParcelFileDescriptor receive(String id) throws IOException {
    ParcelFileDescriptor[] pipe = ParcelFileDescriptor.createReliablePipe();
    new Thread(() -> {
      try {
        if (id.startsWith("surda")) Thread.sleep(600_000);
        if (id.startsWith("lenta")) Thread.sleep(15_000);
        byte[] part = new byte[4096];
        try (InputStream in = new ParcelFileDescriptor.AutoCloseInputStream(pipe[0]);
            FileOutputStream out = new FileOutputStream(made(id))) {
          for (int size = in.read(part); size > 0; size = in.read(part)) {
            out.write(part, 0, size);
            if (id.startsWith("corta")) return;
          }
        }
      } catch (IOException | InterruptedException error) {
        android.util.Log.i("Nuvem", "parou " + id + ": " + error);
      }
    }).start();
    return pipe[1];
  }

  /** O arquivo que há, por um cano. */
  private ParcelFileDescriptor pour(String id) throws IOException {
    ParcelFileDescriptor[] pipe = ParcelFileDescriptor.createPipe();
    new Thread(() -> {
      try (OutputStream out = new ParcelFileDescriptor.AutoCloseOutputStream(pipe[1])) {
        java.nio.file.Files.copy(made(id).toPath(), out);
      } catch (IOException error) {
        android.util.Log.i("Nuvem", "parou " + id + ": " + error);
      }
    }).start();
    return pipe[0];
  }

  /** O byte da posição `at`. O roteiro refaz a mesma conta. */
  static byte at(int at) {
    return (byte) (at * 31 + (at >> 12));
  }

  /** Vinte megabytes em uns dois segundos. */
  private static void send(OutputStream out) throws IOException, InterruptedException {
    byte[] part = new byte[1024 * 1024];
    for (int begin = 0; begin < SIZE; begin += part.length) {
      for (int i = 0; i < part.length; i++) part[i] = at(begin + i);
      out.write(part);
      Thread.sleep(100);
    }
  }

  @Override
  public ParcelFileDescriptor openDocument(String id, String mode, CancellationSignal signal) throws FileNotFoundException {
    android.util.Log.i("Nuvem", "abriu " + id);
    try {
      if (made(id).exists()) {
        if (!mode.contains("w")) return id.startsWith("cano-") ? pour(id) : ParcelFileDescriptor.open(made(id), ParcelFileDescriptor.MODE_READ_ONLY);
        if (id.startsWith("recusa")) throw new FileNotFoundException("recusado");
        return receive(id);
      }
      if (id.equals("baixado.db")) {
        File file = File.createTempFile("baixado", null, getContext().getCacheDir());
        try (FileOutputStream out = new FileOutputStream(file)) {
          send(out);
        }
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY);
      }
      if (id.equals("guardado.db")) {
        File file = new File(getContext().getCacheDir(), id);
        synchronized (NAMES) {
          if (!file.exists()) {
            try (FileOutputStream out = new FileOutputStream(file)) {
              send(out);
            }
          }
        }
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY);
      }
      if (id.equals("travado.db")) {
        while (signal == null || !signal.isCanceled()) Thread.sleep(500);
        throw new FileNotFoundException("desistiram de " + id);
      }
      ParcelFileDescriptor[] pipe = ParcelFileDescriptor.createPipe();
      new Thread(() -> {
        try (OutputStream out = new ParcelFileDescriptor.AutoCloseOutputStream(pipe[1])) {
          send(out);
        } catch (IOException | InterruptedException error) {
          android.util.Log.i("Nuvem", "parou " + id + ": " + error);
        }
      }).start();
      return pipe[0];
    } catch (IOException | InterruptedException error) {
      throw new FileNotFoundException(error.toString());
    }
  }
}
