// The Storage Access Framework side of the shared-folder vault mode (BRIEF section 4): list a
// picked tree, copy a document to a file, copy a file into the tree, delete a document. Rust
// (src/android/saf.rs) calls these through MainActivity on its own thread; the planning of what to
// copy is in delu-sync (shared.rs). Android cannot watch a tree, so the app rescans on open.
package app.delu.pad;

import android.content.ContentResolver;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.provider.OpenableColumns;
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
    private static final Set<String> SKIP = new HashSet<>(Arrays.asList(".delu", ".git", ".stfolder", ".stversions", ".trash", ".thumbnails"));

    /**
     * Makes Documents/Delupad/notes, which needs no permission from Android 11: an app may make
     * folders in shared storage below the top level. False on older versions and when refused.
     */
    static boolean makeNotesFolder() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return false;
        try {
            File notes = new File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOCUMENTS), "Delupad/notes");
            return notes.mkdirs() || notes.isDirectory();
        } catch (RuntimeException e) {
            return false;
        }
    }

    /** Whether the picked folder itself still answers. */
    static boolean reachable(Context c, String treeUri) {
        try {
            Uri tree = Uri.parse(treeUri);
            Uri doc = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree));
            try (Cursor q = c.getContentResolver().query(doc, COLS, null, null, null)) {
                if (q != null && q.moveToFirst()) return true;
                why(c, tree, "check", q == null ? "no cursor" : "no row");
            }
        } catch (RuntimeException e) {
            why(c, Uri.parse(treeUri), "check", e.getClass().getSimpleName());
        }
        return false;
    }

    /**
     * Why a folder did not answer, for the log: whether the permission kept for it is still held,
     * and how many are. No name and no path (an exception's message may hold one).
     */
    private static void why(Context c, Uri tree, String asked, String answer) {
        boolean read = false;
        boolean write = false;
        List<android.content.UriPermission> kept = c.getContentResolver().getPersistedUriPermissions();
        for (android.content.UriPermission p : kept) {
            if (p.getUri().equals(tree)) {
                read = p.isReadPermission();
                write = p.isWritePermission();
            }
        }
        android.util.Log.w("delu", "folder " + asked + " failed: " + answer + "; kept read=" + read
            + " write=" + write + " of " + kept.size());
    }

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
     * One line per file, however large and however many (what is not listed reads as deleted;
     * delu_sync::shared decides what is copied): relative path, tab, document id, tab, modified
     * ms, tab, size. Null when the provider could not list every folder (no cursor, or a listing
     * still loading): a partial or failed listing must never read as files deleted from the
     * shared folder.
     */
    static String list(Context c, String treeUri) {
        try {
            Uri tree = Uri.parse(treeUri);
            StringBuilder out = new StringBuilder();
            walk(c.getContentResolver(), tree, DocumentsContract.getTreeDocumentId(tree), "", out);
            return out.toString();
        } catch (Exception e) {
            why(c, Uri.parse(treeUri), "listing", e.getClass().getSimpleName());
            return null;
        }
    }

    /** A name that is one plain path segment; anything else could climb out of the mirror. */
    private static boolean plainName(String name) {
        return name != null && !name.isEmpty() && !name.equals(".") && !name.equals("..")
            && name.indexOf('/') < 0 && name.indexOf('\\') < 0
            && name.indexOf('\t') < 0 && name.indexOf('\n') < 0;
    }

    private static void walk(ContentResolver r, Uri tree, String parentId, String prefix, StringBuilder out) {
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, parentId);
        List<String[]> dirs = new ArrayList<>();
        try (Cursor q = r.query(children, COLS, null, null, null)) {
            if (q == null) throw new IllegalStateException("no listing");
            android.os.Bundle extras = q.getExtras();
            if (extras != null && extras.getBoolean(DocumentsContract.EXTRA_LOADING, false)) {
                throw new IllegalStateException("listing still loading");
            }
            while (q.moveToNext()) {
                String id = q.getString(0), name = q.getString(1), mime = q.getString(2);
                if (!plainName(name) || SKIP.contains(name) || name.endsWith(".delu-part")) continue;
                if (DocumentsContract.Document.MIME_TYPE_DIR.equals(mime)) {
                    dirs.add(new String[] {id, name});
                } else {
                    long size = q.isNull(4) ? 0 : q.getLong(4);
                    out.append(prefix).append(name).append('\t').append(id).append('\t')
                        .append(q.isNull(3) ? 0 : q.getLong(3)).append('\t').append(size).append('\n');
                }
            }
        }
        for (String[] d : dirs) walk(r, tree, d[0], prefix + d[1] + "/", out);
    }

    /**
     * Writes the file at {@code src} into the document the system save screen made
     * (ACTION_CREATE_DOCUMENT): the bytes as they are, nothing added. Returns the document's
     * display name, or null when the write failed; a document this call made and could not fill
     * is deleted, so a failed save leaves no empty file behind (CREATE_DOCUMENT never reuses an
     * existing document: the provider names a new one).
     */
    static String save(Context c, String docUri, String src) {
        ContentResolver r = c.getContentResolver();
        Uri doc = Uri.parse(docUri);
        File from = new File(src);
        long want = from.length();
        long wrote = 0;
        try (InputStream in = new FileInputStream(from); OutputStream o = r.openOutputStream(doc, "wt")) {
            if (o == null) throw new java.io.IOException("no output stream");
            byte[] buf = new byte[32 * 1024];
            int n;
            while ((n = in.read(buf)) > 0) {
                o.write(buf, 0, n);
                wrote += n;
            }
            o.flush();
        } catch (Exception e) {
            android.util.Log.w("delu", "save to " + docUri + " failed", e);
            deleteBestEffort(r, doc);
            return null;
        }
        if (wrote != want) {
            android.util.Log.w("delu", "save to " + docUri + " wrote " + wrote + " of " + want);
            deleteBestEffort(r, doc);
            return null;
        }
        try (Cursor q = r.query(doc, new String[] {DocumentsContract.Document.COLUMN_DISPLAY_NAME}, null, null, null)) {
            if (q != null && q.moveToFirst() && !q.isNull(0)) return q.getString(0);
        } catch (Exception ignored) {
            // the file is written; only its name could not be read back
        }
        return from.getName();
    }

    /**
     * Copies a document the system file picker answered with (ACTION_OPEN_DOCUMENT) into the file
     * {@code dest}, byte for byte: the app reads it as a plain file, and the original is never
     * touched. No storage permission: the picker's grant is the access. Answers
     * "okTABname" after a whole copy, "bigTABname" when the document is over {@code max} bytes,
     * "readTABname" when the provider could not give it; the name is the display name. A
     * failed copy leaves no file behind.
     */
    static String stage(Context c, String docUri, String dest, long max) {
        ContentResolver r = c.getContentResolver();
        Uri doc = Uri.parse(docUri);
        String name = null;
        long size = -1;
        try (Cursor q = r.query(doc, new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE}, null, null, null)) {
            if (q != null && q.moveToFirst()) {
                if (!q.isNull(0)) name = q.getString(0);
                if (!q.isNull(1)) size = q.getLong(1);
            }
        } catch (Exception ignored) {
            // some providers answer no columns: the name comes from the end of the URI below
        }
        if (name == null || name.isEmpty()) {
            String last = doc.getLastPathSegment();
            name = last == null ? "file" : last;
        }
        // A provider that names a document without its extension (a cloud file picked from
        // Recent): the type it reports gives one back, so the app still knows what it is.
        if (name.lastIndexOf('.') <= 0) {
            try {
                String mime = r.getType(doc);
                String ext = mime == null ? null : android.webkit.MimeTypeMap.getSingleton().getExtensionFromMimeType(mime);
                if (ext != null) name = name + "." + ext;
            } catch (Exception ignored) {
            }
        }
        if (size > max) return "big\t" + name;
        File out = new File(dest);
        long got = 0;
        try (InputStream in = r.openInputStream(doc); OutputStream o = new FileOutputStream(out)) {
            if (in == null) throw new java.io.IOException("no input stream");
            byte[] buf = new byte[32 * 1024];
            int n;
            while ((n = in.read(buf)) > 0) {
                got += n;
                if (got > max) {
                    out.delete();
                    return "big\t" + name;
                }
                o.write(buf, 0, n);
            }
            o.flush();
        } catch (Exception e) {
            android.util.Log.w("delu", "staging a picked document failed", e);
            out.delete();
            return "read\t" + name;
        }
        if (size >= 0 && got != size) {
            out.delete();
            return "read\t" + name;
        }
        return "ok\t" + name;
    }

    /**
     * Copies a document to {@code dest}, a ".delu-part" name the caller renames once the copy is
     * whole (delu_sync::shared). A failed copy leaves no file.
     */
    static boolean pull(Context c, String treeUri, String docId, String dest) {
        Uri doc = DocumentsContract.buildDocumentUriUsingTree(Uri.parse(treeUri), docId);
        File out = new File(dest);
        File dir = out.getParentFile();
        if (dir != null) dir.mkdirs();
        try (InputStream in = c.getContentResolver().openInputStream(doc); OutputStream o = new FileOutputStream(out)) {
            if (in == null) throw new java.io.IOException("no input stream");
            copy(in, o);
        } catch (Exception e) {
            out.delete();
            return false;
        }
        return true;
    }

    /** A document as a folder's listing shows it: what a change to it is checked against. */
    private static final class Doc {
        final String id, name;
        final long modified, size;

        private Doc(Cursor q) {
            id = q.getString(0);
            name = q.getString(1);
            modified = q.isNull(3) ? 0 : q.getLong(3);
            size = q.isNull(4) ? 0 : q.getLong(4);
        }

        boolean is(long wantModified, long wantSize) {
            return modified == wantModified && size == wantSize;
        }
    }

    /** The document at {@code doc} now, or null when the provider will not say. */
    private static Doc stat(ContentResolver r, Uri doc) {
        try (Cursor q = r.query(doc, COLS, null, null, null)) {
            return q != null && q.moveToFirst() ? new Doc(q) : null;
        } catch (Exception e) {
            return null;
        }
    }

    /** The answer of a push that left the shared file alone: it is not the one last seen. */
    private static final String KEPT = "kept";

    /**
     * Copies a file into the tree at a relative path, creating folders and the document as needed.
     * A file that is there is replaced only while it was modified at {@code overModified} and holds
     * {@code overSize} bytes (-1: there should be none), looked at again right before it goes:
     * another app may have written it. Returns {@link #KEPT} then; "modified TAB size" of the file
     * as it is after a push; null when the push failed.
     *
     * <p>The bytes land in a sibling "&lt;name&gt;.delu-part" document first (M1): the real
     * document is only replaced once that copy is whole (target deleted, temp renamed onto its
     * name where the provider supports renameDocument), so a crash or provider failure mid-push
     * never leaves the shared copy cut short. A failed copy removes the temp; a failure after it
     * leaves it for the next push to overwrite (listings skip ".delu-part" either way).
     */
    static String push(Context c, String treeUri, String rel, String src, long overModified, long overSize) {
        try {
            ContentResolver r = c.getContentResolver();
            Uri tree = Uri.parse(treeUri);
            String parent = DocumentsContract.getTreeDocumentId(tree);
            String[] parts = rel.split("/");
            for (int i = 0; i < parts.length - 1; i++) {
                Doc dir = child(r, tree, parent, parts[i])[0];
                if (dir == null) {
                    Uri made = DocumentsContract.createDocument(r, DocumentsContract.buildDocumentUriUsingTree(tree, parent),
                        DocumentsContract.Document.MIME_TYPE_DIR, parts[i]);
                    if (made == null) return null;
                    parent = DocumentsContract.getDocumentId(made);
                } else {
                    parent = dir.id;
                }
            }
            String name = parts[parts.length - 1];
            String tmpName = name + ".delu-part";
            Doc[] found = child(r, tree, parent, name, tmpName);
            Doc target = found[0], left = found[1];
            if (target != null && !target.is(overModified, overSize)) return KEPT;
            Uri tmp;
            if (left == null) {
                // octet-stream: providers keep the name as given instead of appending an extension.
                tmp = DocumentsContract.createDocument(r, DocumentsContract.buildDocumentUriUsingTree(tree, parent),
                    "application/octet-stream", tmpName);
                if (tmp == null) return null;
            } else {
                tmp = DocumentsContract.buildDocumentUriUsingTree(tree, left.id);
            }
            long want = new File(src).length();
            try (InputStream in = new FileInputStream(src); OutputStream o = r.openOutputStream(tmp, "wt")) {
                if (o == null) {
                    deleteBestEffort(r, tmp);
                    return null;
                }
                copy(in, o);
            } catch (Exception e) {
                deleteBestEffort(r, tmp);
                return null;
            }
            long got = docSize(r, tmp);
            if (got >= 0 && got != want) {
                deleteBestEffort(r, tmp);
                return null;
            }
            String id = target == null ? null : target.id;
            if (id != null) {
                // The look that counts, with the copy made and nothing left to wait for.
                Doc now = stat(r, DocumentsContract.buildDocumentUriUsingTree(tree, id));
                if (now == null || !now.is(overModified, overSize)) {
                    deleteBestEffort(r, tmp);
                    return KEPT;
                }
            }
            // Replace whole where the provider allows it (M1 review): only
            // delete the target when a rename is supported, and catch a
            // rename (or delete) that throws — the verified temp is then
            // copied across instead, so the shared note is never left
            // deleted with only the hidden temp behind. Without rename
            // support (or below API 29) the copy below truncates in place:
            // the temp survives such a failure for the next push's retry.
            Uri doc = null;
            if (Build.VERSION.SDK_INT >= 29 && (id == null || supportsRename(r, tree, id))) {
                boolean cleared = true;
                if (id != null) {
                    try {
                        cleared = DocumentsContract.deleteDocument(r, DocumentsContract.buildDocumentUriUsingTree(tree, id));
                    } catch (Exception ignored) {
                        cleared = false;
                    }
                }
                if (cleared) {
                    try {
                        doc = DocumentsContract.renameDocument(r, tmp, name);
                    } catch (Exception ignored) {
                    }
                    id = null;
                }
            }
            if (doc == null) {
                boolean made = id == null;
                doc = made
                    ? DocumentsContract.createDocument(r, DocumentsContract.buildDocumentUriUsingTree(tree, parent),
                        "application/octet-stream", name)
                    : DocumentsContract.buildDocumentUriUsingTree(tree, id);
                if (doc == null) return null;
                boolean whole = false;
                try (InputStream in = r.openInputStream(tmp); OutputStream o = r.openOutputStream(doc, "wt")) {
                    if (in != null && o != null) {
                        copy(in, o);
                        whole = true;
                    }
                } catch (Exception ignored) {
                }
                long size = docSize(r, doc);
                if (!whole || size >= 0 && size != want) {
                    // A file made here and not filled is taken away again: a short note must
                    // not stand under the name. The temp still holds the whole text.
                    if (made) deleteBestEffort(r, doc);
                    return null;
                }
                deleteBestEffort(r, tmp);
            }
            Doc landed = stat(r, doc);
            if (landed == null) return null;
            if (!name.equals(landed.name)) {
                // The provider gave it another name: something else holds this one, in another
                // case perhaps. A copy that replaced nothing is taken away, or every save would
                // leave one more.
                if (target == null) deleteBestEffort(r, doc);
                return null;
            }
            return landed.modified + "\t" + landed.size;
        } catch (Exception e) {
            return null;
        }
    }

    /** Best-effort delete of a push temp document. */
    private static void deleteBestEffort(ContentResolver r, Uri doc) {
        try {
            DocumentsContract.deleteDocument(r, doc);
        } catch (Exception ignored) {
        }
    }

    /** Whether the provider says this document can be renamed (M1). */
    private static boolean supportsRename(ContentResolver r, Uri tree, String docId) {
        Uri doc = DocumentsContract.buildDocumentUriUsingTree(tree, docId);
        try (Cursor q = r.query(doc, new String[] {DocumentsContract.Document.COLUMN_FLAGS}, null, null, null)) {
            return q != null && q.moveToFirst() && !q.isNull(0)
                && (q.getInt(0) & DocumentsContract.Document.FLAG_SUPPORTS_RENAME) != 0;
        } catch (Exception e) {
            return false;
        }
    }

    /** The document's size, or -1 when the provider will not say. */
    private static long docSize(ContentResolver r, Uri doc) {
        try (Cursor q = r.query(doc, new String[] {DocumentsContract.Document.COLUMN_SIZE}, null, null, null)) {
            return q != null && q.moveToFirst() && !q.isNull(0) ? q.getLong(0) : -1;
        } catch (Exception e) {
            return -1;
        }
    }

    /**
     * Removes the file at {@code rel} while it was modified at {@code modified} and holds
     * {@code size} bytes. True when the folder no longer holds it.
     */
    static boolean remove(Context c, String treeUri, String rel, long modified, long size) {
        try {
            ContentResolver r = c.getContentResolver();
            Uri tree = Uri.parse(treeUri);
            String parent = DocumentsContract.getTreeDocumentId(tree);
            String[] parts = rel.split("/");
            for (int i = 0; i < parts.length - 1; i++) {
                Doc dir = child(r, tree, parent, parts[i])[0];
                if (dir == null) return true;
                parent = dir.id;
            }
            Doc target = child(r, tree, parent, parts[parts.length - 1])[0];
            if (target == null) return true;
            return target.is(modified, size)
                && DocumentsContract.deleteDocument(r, DocumentsContract.buildDocumentUriUsingTree(tree, target.id));
        } catch (Exception e) {
            return false;
        }
    }

    /**
     * The documents of these names in a folder, null where there is none, from one listing. Throws
     * when the folder could not be listed: that must not read as "no such file".
     */
    private static Doc[] child(ContentResolver r, Uri tree, String parentId, String... names) {
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, parentId);
        Doc[] found = new Doc[names.length];
        try (Cursor q = r.query(children, COLS, null, null, null)) {
            if (q == null) throw new IllegalStateException("no listing");
            android.os.Bundle extras = q.getExtras();
            if (extras != null && extras.getBoolean(DocumentsContract.EXTRA_LOADING, false)) {
                throw new IllegalStateException("listing still loading");
            }
            while (q.moveToNext()) {
                for (int i = 0; i < names.length; i++) {
                    if (names[i].equals(q.getString(1))) found[i] = new Doc(q);
                }
            }
        }
        return found;
    }

    private static void copy(InputStream in, OutputStream out) throws java.io.IOException {
        byte[] buf = new byte[32 * 1024];
        int n;
        while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
    }
}
