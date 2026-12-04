// The whole app is Rust: this GameActivity subclass loads libdelu_pad.so and android-activity's
// glue starts `android_main` on its own thread. Java does two things: lay the window out edge to
// edge (the surface lies under the system bars and the keyboard; the Rust side reads the insets
// and the app pads itself), and hand activity results (the file and folder pickers) back to
// native code.
package app.delu.pad;

import android.content.Intent;
import android.os.Build;
import android.os.Bundle;
import android.view.WindowManager;

import androidx.core.view.WindowCompat;

import com.google.androidgamesdk.GameActivity;

import dev.zed.gpui.NativeBridge;

public class MainActivity extends GameActivity {
    static {
        System.loadLibrary("delu_pad");
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        // Before super: GameActivity builds its surface view in onCreate.
        WindowCompat.setDecorFitsSystemWindows(getWindow(), false);
        if (Build.VERSION.SDK_INT >= 28) {
            getWindow().getAttributes().layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        }
        super.onCreate(savedInstanceState);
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
