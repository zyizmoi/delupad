// The keyboard's side of `gpui_platform_android`'s text input (delu 0189).
//
// GameActivity's own connection hands the app a copy of the whole field after the keyboard
// changed it, which loses what the keyboard asked for and where it left the caret. This view
// answers the keyboard itself: every InputConnection call is applied to a copy of the focused
// text here, so the keyboard reads back at once what it just wrote, and is sent to native code
// as the same call, in the order made. Native code reports the editor's text back after it has
// applied them, and a text or caret that differs from the copy replaces it. The keyboard is told
// with updateSelection, as Android's own text fields do when the app edits their text in place:
// restartInput would replace this connection, and what the keyboard sends meanwhile is lost. It
// is restarted only when its calls count no more, because something else took the caret away.
//
// GameActivity's connection stays in place to show and hide the keyboard and to hold the
// EditorInfo; no text goes through it, so none of it is written to the log.
//
// Host integration: your Activity extends this class instead of GameActivity.

package dev.zed.gpui;

import android.content.Context;
import android.os.Build;
import android.text.Editable;
import android.text.InputType;
import android.text.Selection;
import android.text.SpannableStringBuilder;
import android.text.TextUtils;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.CompletionInfo;
import android.view.inputmethod.CorrectionInfo;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.ExtractedText;
import android.view.inputmethod.ExtractedTextRequest;
import android.view.inputmethod.InputMethodManager;
import android.view.inputmethod.TextAttribute;

import com.google.androidgamesdk.GameActivity;
import com.google.androidgamesdk.gametextinput.Settings;

import java.io.IOException;

public abstract class ImeActivity extends GameActivity {
    // The calls, as `gpui_platform_android::android::ime_queue` reads them.
    private static final int COMMIT = 0;
    private static final int COMPOSE = 1;
    private static final int REGION = 2;
    private static final int FINISH = 3;
    private static final int SELECT = 4;
    private static final int DELETE = 5;
    private static final int DELETE_CODE_POINTS = 6;
    private static final int REPLACE = 7;
    private static final int KEY = 8;
    private static final int ACTION = 9;
    private static final int RESTARTED = 10;

    private Surface surface;

    @Override
    protected InputEnabledSurfaceView createSurfaceView() {
        surface = new Surface();
        return surface;
    }

    /**
     * The editor's text and selection, after `seq` of the keyboard's calls. Called from native
     * code on any thread. Calls made for a `field` below `oldest` are dropped there, so a keyboard
     * that holds one starts over.
     */
    public void deluImeUpdate(long seq, int field, int oldest, String text, int anchor, int head,
            int composingStart, int composingEnd, boolean secret) {
        Surface view = surface;
        if (view != null) {
            view.update(seq, field, oldest, text, anchor, head, composingStart, composingEnd,
                    secret);
        }
    }

    /**
     * One emoji glyph drawn by Android, for the renderer (delu 0190). Called from native code.
     * Before Android 12 the system's emoji are bitmaps the renderer draws itself.
     */
    public int[] drawEmoji(String fontPath, int glyph, float size) throws IOException {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            return new int[4];
        }
        return EmojiPainter.draw(fontPath, glyph, size);
    }

    private static boolean isPassword(int inputType) {
        return (inputType & InputType.TYPE_MASK_CLASS) == InputType.TYPE_CLASS_TEXT
                && (inputType & InputType.TYPE_MASK_VARIATION) == InputType.TYPE_TEXT_VARIATION_PASSWORD;
    }

    private static int clamp(int offset, int length) {
        return Math.max(0, Math.min(offset, length));
    }

    /** Android's own editing rules, on the copy. */
    private static final class Copy extends BaseInputConnection {
        private final Editable text;

        Copy(View view, Editable text) {
            super(view, true);
            this.text = text;
        }

        @Override
        public Editable getEditable() {
            return text;
        }
    }

    private final class Surface extends InputEnabledSurfaceView {
        // The copy of the focused field. Everything below is touched on the UI thread only.
        private final Editable copy = new SpannableStringBuilder();
        private final Copy editing;
        private int field;
        private long sent;
        private int batch;
        private boolean secret;
        private Runnable waiting;
        private final int[] reported = {-1, -1, -1, -1};

        Surface() {
            super(ImeActivity.this);
            editing = new Copy(this, copy);
            Selection.setSelection(copy, 0);
            // Attached keyboards too: their keys reach native code in line with the text calls.
            setOnKeyListener(keys);
            setFocusableInTouchMode(true);
            requestFocus();
        }

        private final View.OnKeyListener keys = (view, code, event) -> key(event, 0);

        /**
         * A shortcut goes to the app before the keyboard: Gboard keeps Ctrl+Z for an undo of its
         * own, and a Ctrl let go while the keyboard starts over would be lost with its old
         * connection. With Alt it types a letter (AltGr), and with Space it changes the
         * keyboard's language, so those stay the keyboard's.
         */
        @Override
        public boolean onKeyPreIme(int code, KeyEvent event) {
            switch (code) {
                case KeyEvent.KEYCODE_CTRL_LEFT:
                case KeyEvent.KEYCODE_CTRL_RIGHT:
                case KeyEvent.KEYCODE_META_LEFT:
                case KeyEvent.KEYCODE_META_RIGHT:
                    return key(event, 0);
                case KeyEvent.KEYCODE_SHIFT_LEFT:
                case KeyEvent.KEYCODE_SHIFT_RIGHT:
                case KeyEvent.KEYCODE_ALT_LEFT:
                case KeyEvent.KEYCODE_ALT_RIGHT:
                    // The keyboard has a use for these; the app only must not miss the release.
                    if (event.getAction() == KeyEvent.ACTION_UP) {
                        key(event, 0);
                    }
                    break;
                case KeyEvent.KEYCODE_SPACE:
                    break;
                default:
                    if ((event.isCtrlPressed() || event.isMetaPressed()) && !event.isAltPressed()
                            && key(event, 0)) {
                        return true;
                    }
            }
            return super.onKeyPreIme(code, event);
        }

        /**
         * One key, soft or attached, queued with the text calls: a key sent after a word lands
         * after it. False for the system's own keys (Back, volume). `madeFor` is the field a key
         * the keyboard sent was made for; 0 for an attached key, which is for whatever has the keys.
         */
        private boolean key(KeyEvent event, int madeFor) {
            if (event.isSystem() || event.getAction() == KeyEvent.ACTION_MULTIPLE) {
                return false;
            }
            int unicode = event.getUnicodeChar();
            boolean types = unicode != 0 && (unicode & KeyCharacterMap.COMBINING_ACCENT) == 0;
            int press = event.getAction() == KeyEvent.ACTION_UP ? 1
                    : event.getRepeatCount() > 0 ? 2 : 0;
            send(KEY, types ? new String(Character.toChars(unicode)) : null,
                    event.getKeyCode(), press, event.getMetaState(), madeFor);
            return true;
        }

        @Override
        public com.google.androidgamesdk.gametextinput.InputConnection onCreateInputConnection(
                EditorInfo outAttrs) {
            // Null while the keyboard is not wanted; otherwise fills in the field's type and action.
            if (super.onCreateInputConnection(outAttrs) == null) {
                return null;
            }
            batch = 0;
            secret = isPassword(outAttrs.inputType);
            int start = Selection.getSelectionStart(copy);
            int end = Selection.getSelectionEnd(copy);
            // Another line of the note is another field, with an undo history of its own.
            outAttrs.fieldId = field;
            outAttrs.initialSelStart = start;
            outAttrs.initialSelEnd = end;
            outAttrs.initialCapsMode = TextUtils.getCapsMode(copy, Math.min(start, end), outAttrs.inputType);
            if (Build.VERSION.SDK_INT >= 30) {
                outAttrs.setInitialSurroundingText(copy);
            }
            Connection connection = new Connection(getContext(), this, new Settings(outAttrs, false));
            // The connection's constructor put its own listener on the view.
            setOnKeyListener(keys);
            return connection;
        }

        void update(long seq, int field, int oldest, String text, int anchor, int head,
                int composingStart, int composingEnd, boolean secret) {
            Runnable apply = () -> {
                // Calls are on their way: native code reports again once it has applied them.
                if (seq < sent) {
                    return;
                }
                boolean restart = this.field < oldest;
                boolean replaced = field != this.field || !TextUtils.equals(text, copy);
                this.field = field;
                this.secret = secret;
                if (replaced) {
                    copy.replace(0, copy.length(), text);
                    // Tell the keyboard even where the caret kept its numbers.
                    reported[0] = -1;
                }
                BaseInputConnection.removeComposingSpans(copy);
                int length = copy.length();
                Selection.setSelection(copy, clamp(anchor, length), clamp(head, length));
                if (composingStart >= 0) {
                    editing.setComposingRegion(composingStart, composingEnd);
                }
                if (restart) {
                    InputMethodManager imm = inputMethods();
                    if (imm != null) {
                        imm.restartInput(this);
                    }
                    // Native code drops the composing text it knew of.
                    send(RESTARTED, null, 0, 0, 0);
                } else {
                    report();
                }
            };
            post(() -> {
                // Not in the middle of the keyboard's batch: it expects its text to stay its own.
                if (batch > 0) {
                    waiting = apply;
                } else {
                    apply.run();
                }
            });
        }

        private InputMethodManager inputMethods() {
            return (InputMethodManager) getContext().getSystemService(Context.INPUT_METHOD_SERVICE);
        }

        private void send(int kind, CharSequence text, int a, int b, int c) {
            send(kind, text, a, b, c, field);
        }

        private void send(int kind, CharSequence text, int a, int b, int c, int madeFor) {
            sent++;
            NativeBridge.onImeCall(kind, text == null ? "" : text.toString(), a, b, c, madeFor, sent);
        }

        /** Ctrl+Z, or with Shift: the app's own undo and redo. */
        private boolean undo(int shift) {
            int meta = KeyEvent.META_CTRL_ON | KeyEvent.META_CTRL_LEFT_ON | shift;
            send(KEY, null, KeyEvent.KEYCODE_Z, 0, meta);
            send(KEY, null, KeyEvent.KEYCODE_Z, 1, meta);
            return true;
        }

        /** Tell the keyboard where the selection and the composing text are, when that changed. */
        private void report() {
            if (batch > 0) {
                return;
            }
            int start = Selection.getSelectionStart(copy);
            int end = Selection.getSelectionEnd(copy);
            int composingStart = BaseInputConnection.getComposingSpanStart(copy);
            int composingEnd = BaseInputConnection.getComposingSpanEnd(copy);
            if (start == reported[0] && end == reported[1]
                    && composingStart == reported[2] && composingEnd == reported[3]) {
                return;
            }
            reported[0] = start;
            reported[1] = end;
            reported[2] = composingStart;
            reported[3] = composingEnd;
            InputMethodManager imm = inputMethods();
            if (imm != null) {
                imm.updateSelection(this, start, end, composingStart, composingEnd);
            }
        }

        /** A secret field's copy holds one dot for each character, as the app reads it. */
        private CharSequence shown(CharSequence text) {
            if (!secret) {
                return text;
            }
            return TextUtils.join("", java.util.Collections.nCopies(
                    Character.codePointCount(text, 0, text.length()), "\u2022"));
        }

        /**
         * What the keyboard talks to. It must extend GameActivity's connection class, because that is
         * what the overridden method returns; every text method of that class is replaced here.
         */
        private final class Connection extends com.google.androidgamesdk.gametextinput.InputConnection {
            Connection(Context context, View view, Settings settings) {
                super(context, view, settings);
            }

            @Override
            public Editable getEditable() {
                return copy;
            }

            @Override
            public boolean beginBatchEdit() {
                batch++;
                return true;
            }

            @Override
            public boolean endBatchEdit() {
                if (batch > 0) {
                    batch--;
                }
                if (batch == 0) {
                    Runnable apply = waiting;
                    waiting = null;
                    if (apply != null) {
                        apply.run();
                    }
                    report();
                }
                return batch > 0;
            }

            @Override
            public void closeConnection() {
                batch = 0;
                waiting = null;
                if (BaseInputConnection.getComposingSpanStart(copy) >= 0) {
                    finishComposingText();
                }
            }

            @Override
            public boolean commitText(CharSequence text, int newCursorPosition) {
                editing.commitText(shown(text), newCursorPosition);
                send(COMMIT, text, newCursorPosition, 0, 0);
                report();
                return true;
            }

            @Override
            public boolean setComposingText(CharSequence text, int newCursorPosition) {
                editing.setComposingText(shown(text), newCursorPosition);
                send(COMPOSE, text, newCursorPosition, 0, 0);
                report();
                return true;
            }

            @Override
            public boolean setComposingRegion(int start, int end) {
                // Marks the text and changes none of it.
                editing.setComposingRegion(start, end);
                send(REGION, null, start, end, 0);
                report();
                return true;
            }

            @Override
            public boolean finishComposingText() {
                editing.finishComposingText();
                send(FINISH, null, 0, 0, 0);
                report();
                return true;
            }

            @Override
            public boolean setSelection(int start, int end) {
                editing.setSelection(start, end);
                send(SELECT, null, start, end, 0);
                report();
                return true;
            }

            @Override
            public boolean deleteSurroundingText(int before, int after) {
                editing.deleteSurroundingText(before, after);
                send(DELETE, null, before, after, 0);
                report();
                return true;
            }

            @Override
            public boolean deleteSurroundingTextInCodePoints(int before, int after) {
                editing.deleteSurroundingTextInCodePoints(before, after);
                send(DELETE_CODE_POINTS, null, before, after, 0);
                report();
                return true;
            }

            @Override
            public boolean replaceText(int start, int end, CharSequence text, int newCursorPosition,
                    TextAttribute attribute) {
                // Only called from API 34 on, where BaseInputConnection has it.
                editing.replaceText(start, end, shown(text), newCursorPosition, attribute);
                send(REPLACE, text, start, end, newCursorPosition);
                report();
                return true;
            }

            @Override
            public boolean sendKeyEvent(KeyEvent event) {
                if (!key(event, field)) {
                    editing.sendKeyEvent(event);
                }
                return true;
            }

            @Override
            public boolean performEditorAction(int action) {
                send(ACTION, null, action, 0, 0);
                return true;
            }

            @Override
            public boolean performContextMenuAction(int id) {
                switch (id) {
                    case android.R.id.undo:
                        return undo(0);
                    case android.R.id.redo:
                        return undo(KeyEvent.META_SHIFT_ON | KeyEvent.META_SHIFT_LEFT_ON);
                    default:
                        return super.performContextMenuAction(id);
                }
            }

            @Override
            public CharSequence getTextBeforeCursor(int length, int flags) {
                return editing.getTextBeforeCursor(length, flags);
            }

            @Override
            public CharSequence getTextAfterCursor(int length, int flags) {
                return editing.getTextAfterCursor(length, flags);
            }

            @Override
            public CharSequence getSelectedText(int flags) {
                return editing.getSelectedText(flags);
            }

            @Override
            public ExtractedText getExtractedText(ExtractedTextRequest request, int flags) {
                ExtractedText extracted = new ExtractedText();
                extracted.text = copy.toString();
                extracted.partialStartOffset = -1;
                extracted.partialEndOffset = -1;
                extracted.selectionStart = Selection.getSelectionStart(copy);
                extracted.selectionEnd = Selection.getSelectionEnd(copy);
                return extracted;
            }

            @Override
            public boolean commitCompletion(CompletionInfo text) {
                return false;
            }

            @Override
            public boolean commitCorrection(CorrectionInfo correction) {
                // Only tells an editor to flash the word; the text arrives as ordinary calls.
                return true;
            }

            @Override
            public boolean requestCursorUpdates(int mode) {
                return false;
            }

            @Override
            public boolean setImeConsumesInput(boolean consumes) {
                return false;
            }

            @Override
            public boolean performPrivateCommand(String action, android.os.Bundle data) {
                return false;
            }
        }
    }
}
