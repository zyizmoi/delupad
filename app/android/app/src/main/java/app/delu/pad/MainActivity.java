// The whole app is Rust: this GameActivity subclass loads libdelu_pad.so and android-activity's
// glue starts `android_main` on its own thread. The one thing Java must do is hand activity
// results (the file and folder pickers) back to native code.
package app.delu.pad;

import android.content.Intent;
import android.os.Bundle;

import androidx.core.view.WindowCompat;

import com.google.androidgamesdk.GameActivity;

import dev.zed.gpui.NativeBridge;

public class MainActivity extends GameActivity {
    static {
        System.loadLibrary("delu_pad");
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        // GameActivity draws edge to edge; this build has no inset handling yet, so keep the
        // surface inside the system bars (status bar on top, gesture bar below).
        WindowCompat.setDecorFitsSystemWindows(getWindow(), true);
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        // Codes gpui_android did not issue are dropped on the native side with a log line.
        NativeBridge.onActivityResult(requestCode, resultCode, data);
    }
}
