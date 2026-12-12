// The Storage Access Framework side of the shared-folder vault mode (BRIEF section 4): list a
// picked tree, copy a document to a file, copy a file into the tree, delete a document. Rust
// (src/android/saf.rs) calls these through MainActivity on its own thread; the planning of what to
// copy is in delu-sync (shared.rs). Android cannot watch a tree, so the app rescans on open.
package app.delu.pad;

import android.content.ContentResolver;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.provider.DocumentsContract;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

final class Saf {
    private Saf() {}

    private static final String[] COLS = {
        DocumentsContract.Document.COLUMN_DOCUMENT_ID,
        DocumentsContract.Document.COLUMN_DISPLAY_NAME,
        DocumentsContract.Document.COLUMN_MIME_TYPE,
        DocumentsContract.Document.COLUMN_LAST_MODIFIED,
        DocumentsContract.Document.COLUMN_SIZE,
    };
    /** Folders other tools keep in a synced folder; they are not notes. */
    private static final Set<String> SKIP = new HashSet<>(Arrays.asList(".git", ".stfolder", ".stversions", ".trash", ".thumbnails"));
    private static final int MAX_ENTRIES = 50_000;
    private static final long MAX_BYTES = 64L << 20;

    /** Keeps access to the picked tree across restarts (read and write). */
    static void persist(Context c, Uri tree) {
        try {
            c.getContentResolver().takePersistableUriPermission(tree,
                android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION | android.content.Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
        } catch (RuntimeException ignored) {
            // not persistable (an old provider): the tree works until the process ends
        }
    }

    static String rootName(Context c, String treeUri) {
        Uri tree = Uri.parse(treeUri);
        Uri doc = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree));
        try (Cursor q = c.getContentResolver().query(doc, COLS, null, null, null)) {
            if (q != null && q.moveToFirst()) return q.getString(1);
        } catch (RuntimeException ignored) {}
        return "Shared folder";
    }

    /**
     * One line per file: relative path, tab, document id, tab, modified ms, tab, size. Null when
     * the provider could not list every folder (no cursor, or a listing still loading): a partial
     * or failed listing must never read as files deleted from the shared folder.
     */
    static String list(Context c, String treeUri) {
        try {
            Uri tree = Uri.parse(treeUri);
            StringBuilder out = new StringBuilder();
            walk(c.getContentResolver(), tree, DocumentsContract.getTreeDocumentId(tree), "", out, new int[] {0});
            return out.toString();
        } catch (Exception e) {
            return null;
        }
    }

    /** A name that is one plain path segment; anything else could climb out of the mirror. */
    private static boolean plainName(String name) {
        return name != null && !name.isEmpty() && !name.equals(".") && !name.equals("..")
            && name.indexOf('/') < 0 && name.indexOf('\\') < 0
            && name.indexOf('\t') < 0 && name.indexOf('\n') < 0;
    }

    private static void walk(ContentResolver r, Uri tree, String parentId, String prefix, StringBuilder out, int[] count) {
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, parentId);
        List<String[]> dirs = new ArrayList<>();
        try (Cursor q = r.query(children, COLS, null, null, null)) {
            if (q == null) throw new IllegalStateException("no listing");
            android.os.Bundle extras = q.getExtras();
            if (extras != null && extras.getBoolean(DocumentsContract.EXTRA_LOADING, false)) {
                throw new IllegalStateException("listing still loading");
            }
            while (q.moveToNext() && count[0] < MAX_ENTRIES) {
                String id = q.getString(0), name = q.getString(1), mime = q.getString(2);
                if (!plainName(name) || SKIP.contains(name)) continue;
                if (DocumentsContract.Document.MIME_TYPE_DIR.equals(mime)) {
                    dirs.add(new String[] {id, name});
                } else {
                    long size = q.isNull(4) ? 0 : q.getLong(4);
                    if (size > MAX_BYTES) continue;
                    out.append(prefix).append(name).append('\t').append(id).append('\t')
                        .append(q.isNull(3) ? 0 : q.getLong(3)).append('\t').append(size).append('\n');
                    count[0]++;
                }
            }
        }
        for (String[] d : dirs) walk(r, tree, d[0], prefix + d[1] + "/", out, count);
    }

    static boolean pull(Context c, String treeUri, String docId, String dest) {
        Uri doc = DocumentsContract.buildDocumentUriUsingTree(Uri.parse(treeUri), docId);
        File out = new File(dest);
        File dir = out.getParentFile();
        if (dir != null) dir.mkdirs();
        File tmp = new File(dest + ".delu-part");
        try (InputStream in = c.getContentResolver().openInputStream(doc); OutputStream o = new FileOutputStream(tmp)) {
            if (in == null) return false;
            copy(in, o);
        } catch (Exception e) {
            tmp.delete();
            return false;
        }
        return tmp.renameTo(out) || (out.delete() && tmp.renameTo(out));
    }

    /** Copies a file into the tree at a relative path, creating folders and the document as needed. */
    static boolean push(Context c, String treeUri, String rel, String src) {
        try {
            ContentResolver r = c.getContentResolver();
            Uri tree = Uri.parse(treeUri);
            String parent = DocumentsContract.getTreeDocumentId(tree);
            String[] parts = rel.split("/");
            for (int i = 0; i < parts.length - 1; i++) {
                String id = child(r, tree, parent, parts[i]);
                if (id == null) {
                    Uri made = DocumentsContract.createDocument(r, DocumentsContract.buildDocumentUriUsingTree(tree, parent),
                        DocumentsContract.Document.MIME_TYPE_DIR, parts[i]);
                    if (made == null) return false;
                    id = DocumentsContract.getDocumentId(made);
                }
                parent = id;
            }
            String name = parts[parts.length - 1];
            String id = child(r, tree, parent, name);
            Uri doc;
            if (id == null) {
                // octet-stream: providers keep the name as given instead of appending an extension.
                doc = DocumentsContract.createDocument(r, DocumentsContract.buildDocumentUriUsingTree(tree, parent),
                    "application/octet-stream", name);
                if (doc == null) return false;
            } else {
                doc = DocumentsContract.buildDocumentUriUsingTree(tree, id);
            }
            try (InputStream in = new FileInputStream(src); OutputStream o = r.openOutputStream(doc, "wt")) {
                if (o == null) return false;
                copy(in, o);
            }
            return true;
        } catch (Exception e) {
            return false;
        }
    }

    static boolean remove(Context c, String treeUri, String docId) {
        try {
            return DocumentsContract.deleteDocument(c.getContentResolver(),
                DocumentsContract.buildDocumentUriUsingTree(Uri.parse(treeUri), docId));
        } catch (Exception e) {
            return false;
        }
    }

    private static String child(ContentResolver r, Uri tree, String parentId, String name) {
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, parentId);
        try (Cursor q = r.query(children, COLS, null, null, null)) {
            if (q == null) return null;
            while (q.moveToNext()) if (name.equals(q.getString(1))) return q.getString(0);
        }
        return null;
    }

    private static void copy(InputStream in, OutputStream out) throws java.io.IOException {
        byte[] buf = new byte[32 * 1024];
        int n;
        while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
    }
}
