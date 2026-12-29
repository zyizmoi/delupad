// The whole app is Rust: this GameActivity subclass (through ImeActivity) loads libdelu_pad.so and android-activity's
// glue starts `android_main` on its own thread. Java does three things: lay the window out edge to
// edge (the surface lies under the system bars and the keyboard; the Rust side reads the insets
// and the app pads itself), hand activity results (the file and folder pickers) back to native
// code, and tell the native frame loop the panel's top refresh rate.
package app.delu.pad;

import android.content.Intent;
import android.os.Build;
import android.os.Bundle;
import android.view.Display;
import android.view.WindowManager;

import androidx.core.view.WindowCompat;
import androidx.core.view.WindowInsetsControllerCompat;

import dev.zed.gpui.ImeActivity;
import dev.zed.gpui.NativeBridge;

public class MainActivity extends ImeActivity {
    static {
        System.loadLibrary("delu_pad");
    }

    // The one system-Back callback (delu 0151): enabled from Rust exactly while the app has
    // in-app Back work and the IME is down; while disabled the system owns Back (IME hide,
    // predictive back-to-home). Commits forward to native; see NativeBridge.onBackPressed.
    private androidx.activity.OnBackPressedCallback deluBackCallback;



    @Override
    protected void onCreate(Bundle savedInstanceState) {
        // Before super: GameActivity starts the native thread in onCreate, and the frame loop
        // wants the panel's top rate by the time the first surface attaches.
        reportDisplayRefreshRate();
        // Before super: GameActivity builds its surface view in onCreate.
        WindowCompat.setDecorFitsSystemWindows(getWindow(), false);
        if (Build.VERSION.SDK_INT >= 28) {
            getWindow().getAttributes().layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        }
        super.onCreate(savedInstanceState);
        // System Back (delu 0151): one callback, added last so it wins over the fragment
        // manager's; starts disabled — Rust enables it while the app has Back work of its
        // own (and the IME is down). Disabled, the system runs Back itself.
        deluBackCallback = new androidx.activity.OnBackPressedCallback(false) {
            @Override
            public void handleOnBackPressed() {
                NativeBridge.onBackPressed();
            }

            // Predictive progress (delu 0154, AndroidX Activity 1.8+): forwarded verbatim;
            // the app decides what follows the finger. Pre-33 these never fire.
            @Override
            public void handleOnBackStarted(androidx.activity.BackEventCompat backEvent) {
                NativeBridge.onBackStarted(backEvent.getProgress());
            }

            @Override
            public void handleOnBackProgressed(androidx.activity.BackEventCompat backEvent) {
                NativeBridge.onBackProgressed(backEvent.getProgress());
            }

            @Override
            public void handleOnBackCancelled() {
                NativeBridge.onBackCancelled();
            }
        };
        getOnBackPressedDispatcher().addCallback(this, deluBackCallback);
        // A display handed over during onCreate (fold, rotation) reports again.
        reportDisplayRefreshRate();
    }

    // delu 0151: called from Rust (gpui_platform_android back_dispatch) with the app's current
    // Back enablement. The dispatcher wants main-thread calls, so hop unconditionally.
    public void setDeluBackEnabled(boolean enabled) {
        androidx.activity.OnBackPressedCallback callback = deluBackCallback;
        if (callback == null) {
            return;
        }
        runOnUiThread(() -> callback.setEnabled(enabled));
    }

    /**
     * The system bar icons' lightness, for the page the app draws under the transparent bars:
     * light icons on a dark page, dark icons on a light one. Called from Rust when the look
     * changes (android/bars.rs); the theme's windowLightStatusBar covers only the first paint.
     */
    public void setSystemBarIconsLight(boolean light) {
        runOnUiThread(() -> {
            WindowInsetsControllerCompat controller =
                WindowCompat.getInsetsController(getWindow(), getWindow().getDecorView());
            controller.setAppearanceLightStatusBars(light);
            controller.setAppearanceLightNavigationBars(light);
        });
    }

    /**
     * Asks the window manager for the display mode with the panel's top refresh rate at the
     * current resolution, or gives the preference back to the system (`false`).
     *
     * The native frame-rate vote (`ANativeWindow_setFrameRateWithChangeStrategy`) is the standard
     * request, but several OEM layers, ColorOS among them, only switch modes for the window
     * attribute. The native side calls this while frames are being produced and clears it at
     * rest, so an LTPO panel can still idle down.
     */
    public void setPreferredRefresh(boolean fast) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) {
            return;
        }
        // Called on the native thread: window attributes change only on the UI thread.
        runOnUiThread(() -> {
            int mode = fast ? topRefreshModeId() : 0;
            if (appliedRefreshMode == mode) {
                return;
            }
            try {
                // A copy: the live attributes change only when setAttributes takes them, so a
                // call that throws leaves nothing half-applied and the next call tries again.
                WindowManager.LayoutParams params = new WindowManager.LayoutParams();
                params.copyFrom(getWindow().getAttributes());
                params.preferredDisplayModeId = mode;
                params.preferredRefreshRate = fast ? topRefreshRate() : 0f;
                getWindow().setAttributes(params);
                appliedRefreshMode = mode;
            } catch (RuntimeException ignored) {
                // A ROM that cannot switch modes: the surface vote is still in place.
            }
        });
    }

    /** The display mode last applied by setPreferredRefresh (UI thread only); 0 is the system's choice. */
    private int appliedRefreshMode = 0;

    /** The mode with the highest refresh rate at the current resolution, or 0 for none. */
    private int topRefreshModeId() {
        Display display = currentDisplay();
        if (display == null) {
            return 0;
        }
        Display.Mode current = display.getMode();
        Display.Mode best = null;
        for (Display.Mode mode : display.getSupportedModes()) {
            if (current != null
                    && (mode.getPhysicalWidth() != current.getPhysicalWidth()
                        || mode.getPhysicalHeight() != current.getPhysicalHeight())) {
                continue;
            }
            if (best == null || mode.getRefreshRate() > best.getRefreshRate()) {
                best = mode;
            }
        }
        return best == null ? 0 : best.getModeId();
    }

    private float topRefreshRate() {
        Display display = currentDisplay();
        if (display == null) {
            return 0f;
        }
        float best = 0f;
        for (Display.Mode mode : display.getSupportedModes()) {
            best = Math.max(best, mode.getRefreshRate());
        }
        return best;
    }

    private Display currentDisplay() {
        Display display = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
                ? getDisplay()
                : null;
        return display != null ? display : getWindowManager().getDefaultDisplay();
    }

    /**
     * The rate the display is running at now, for the Perf HUD's "panel N Hz".
     *
     * Pulled by the native side at most once a second, and only while the Perf HUD reads it: a
     * pushed timer would keep the UI thread waking in every build, including the ones that never
     * show the number (delu 0115).
     */
    public float panelRefreshRate() {
        try {
            Display display = currentDisplay();
            return display == null ? 0f : display.getRefreshRate();
        } catch (RuntimeException ignored) {
            return 0f;
        }
    }

    // The panel's top refresh rate, for the native frame loop: GPUI paces at that rate while it
    // animates and asks the compositor for it (vendor patch 0107). API 30 has both
    // Display.getSupportedModes and the native frame-rate call; older phones keep 60 Hz.
    private void reportDisplayRefreshRate() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            return;
        }
        try {
            Display display = getDisplay();
            if (display == null) {
                display = getWindowManager().getDefaultDisplay();
            }
            float max = 0f;
            for (Display.Mode mode : display.getSupportedModes()) {
                max = Math.max(max, mode.getRefreshRate());
            }
            if (max > 0f) {
                NativeBridge.setDisplayMaxRefreshRate(max);
            }
        } catch (RuntimeException ignored) {
            // A ROM that cannot list modes: the native side keeps its 60 Hz default.
        }
    }

    // The shared-folder bridge: Rust (src/android/saf.rs) calls these on the activity.
    public boolean safMakeNotesFolder() { return Saf.makeNotesFolder(); }
    public boolean safOldAndroid() { return Build.VERSION.SDK_INT < Build.VERSION_CODES.R; }
    public boolean safReachable(String tree) { return Saf.reachable(this, tree); }
    public void safStartAt(String uri) { pickerStart = uri; }
    public String safName(String tree) { return Saf.rootName(this, tree); }
    public String safList(String tree) { return Saf.list(this, tree); }
    public boolean safPull(String tree, String docId, String dest) { return Saf.pull(this, tree, docId, dest); }
    public String safPush(String tree, String rel, String src, long modified, long size) {
        return Saf.push(this, tree, rel, src, modified, size);
    }
    public boolean safRemove(String tree, String rel, long modified, long size) {
        return Saf.remove(this, tree, rel, modified, size);
    }
    // The save screen's document, filled from a file (Rust: src/android/saf.rs `save`).
    public String safSave(String docUri, String src) { return Saf.save(this, docUri, src); }
    // A document the file picker answered with, copied to a file (Rust: src/android/saf.rs `stage`).
    public String safStage(String docUri, String dest, long max) { return Saf.stage(this, docUri, dest, max); }

    // Where the next folder picker opens; the platform's own starting place otherwise.
    private volatile String pickerStart;

    @Override
    public void startActivityForResult(Intent intent, int requestCode) {
        String start = pickerStart;
        if (start != null && Intent.ACTION_OPEN_DOCUMENT_TREE.equals(intent.getAction())) {
            pickerStart = null;
            intent.putExtra(android.provider.DocumentsContract.EXTRA_INITIAL_URI, android.net.Uri.parse(start));
        }
        super.startActivityForResult(intent, requestCode);
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        // A picked folder stays ours across restarts.
        if (resultCode == RESULT_OK && data != null && data.getData() != null
                && (data.getFlags() & Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION) != 0) {
            Saf.persist(this, data.getData());
        }
        super.onActivityResult(requestCode, resultCode, data);
        // Codes gpui_platform_android did not issue are dropped on the native side with a log line.
        NativeBridge.onActivityResult(requestCode, resultCode, data);
    }
}
