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
import java.io.OutputStream;

/**
 * Um provedor que não tem o arquivo no aparelho, como o de uma nuvem. Cinco jeitos de entregar:
 * por um cano, com o tamanho ou sem ele, baixando a cada abertura para um arquivo novo, baixando
 * uma vez só, para um arquivo que fica guardado, e nunca, como a nuvem que não responde.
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
    roots.addRow(new Object[] {"raiz", "raiz", "Nuvem de ensaio", 0, android.R.drawable.ic_menu_upload});
    return roots;
  }

  private static MatrixCursor table() {
    return new MatrixCursor(new String[] {
      Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE,
      Document.COLUMN_SIZE, Document.COLUMN_FLAGS, Document.COLUMN_LAST_MODIFIED});
  }

  private static void add(MatrixCursor table, String id) {
    boolean isFolder = id.equals("raiz");
    Object size = isFolder || id.contains("sem-tamanho") ? null : (Object) SIZE;
    table.addRow(new Object[] {
      id, isFolder ? "Nuvem" : id, isFolder ? Document.MIME_TYPE_DIR : "application/octet-stream", size, 0, 1700000000000L});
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
    return table;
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
