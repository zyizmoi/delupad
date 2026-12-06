// The whole app is Rust: this GameActivity subclass loads libdelu_pad.so and android-activity's
// glue starts `android_main` on its own thread. Java does three things: lay the window out edge to
// edge (the surface lies under the system bars and the keyboard; the Rust side reads the insets
// and the app pads itself), hand activity results (the file and folder pickers) back to native
// code, and tell the native frame loop the panel's top refresh rate.
package app.delu.pad;

import android.content.Intent;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.Display;
import android.view.WindowManager;

import androidx.core.view.WindowCompat;

import com.google.androidgamesdk.GameActivity;

import dev.zed.gpui.NativeBridge;

public class MainActivity extends GameActivity {
    static {
        System.loadLibrary("delu_pad");
    }

    /** Pushes the active display rate once a second; the Perf HUD shows it (delu 0114). */
    private final Handler refreshRateHandler = new Handler(Looper.getMainLooper());
    private final Runnable refreshRateTick = new Runnable() {
        @Override
        public void run() {
            reportPanelRefreshRate();
            refreshRateHandler.postDelayed(this, 1000);
        }
    };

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
        // A display handed over during onCreate (fold, rotation) reports again.
        reportDisplayRefreshRate();
        // The active rate, once a second: the top rate above is what the panel *can* do.
        refreshRateHandler.post(refreshRateTick);
    }

    @Override
    protected void onDestroy() {
        refreshRateHandler.removeCallbacks(refreshRateTick);
        super.onDestroy();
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
        try {
            WindowManager.LayoutParams params = getWindow().getAttributes();
            int mode = fast ? topRefreshModeId() : 0;
            if (params.preferredDisplayModeId != mode) {
                params.preferredDisplayModeId = mode;
                if (fast) {
                    params.preferredRefreshRate = topRefreshRate();
                } else {
                    params.preferredRefreshRate = 0f;
                }
                getWindow().setAttributes(params);
            }
        } catch (RuntimeException ignored) {
            // A ROM that cannot switch modes: the surface vote is still in place.
        }
    }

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

    /** The rate the display is running at now, for the Perf HUD's "panel N Hz". */
    private void reportPanelRefreshRate() {
        try {
            Display display = currentDisplay();
            if (display != null) {
                NativeBridge.setPanelRefreshRate(display.getRefreshRate());
            }
        } catch (RuntimeException ignored) {
            // No display (tearing down): the last reported rate stands.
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
    public String safName(String tree) { return Saf.rootName(this, tree); }
    public String safList(String tree) { return Saf.list(this, tree); }
    public boolean safPull(String tree, String docId, String dest) { return Saf.pull(this, tree, docId, dest); }
    public boolean safPush(String tree, String rel, String src) { return Saf.push(this, tree, rel, src); }
    public boolean safRemove(String tree, String docId) { return Saf.remove(this, tree, docId); }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        // A picked folder stays ours across restarts.
        if (resultCode == RESULT_OK && data != null && data.getData() != null
                && (data.getFlags() & Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION) != 0) {
            Saf.persist(this, data.getData());
        }
        super.onActivityResult(requestCode, resultCode, data);
        // Codes gpui_android did not issue are dropped on the native side with a log line.
        NativeBridge.onActivityResult(requestCode, resultCode, data);
    }
}
