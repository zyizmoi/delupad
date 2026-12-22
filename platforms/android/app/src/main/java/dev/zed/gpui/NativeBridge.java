// Java-side counterpart to the JNI symbols in `gpui_platform_android::android::pickers`.
//
// `gpui_platform_android` calls `Activity.startActivityForResult` from Rust to launch
// SAF / PhotoPicker dialogs, and the result comes back through the host
// Activity's `onActivityResult` override. Forwarding that callback into
// native code requires a JNI symbol whose name is fixed at link time
// (`Java_dev_zed_gpui_NativeBridge_onActivityResult`). Concentrating that
// fixed name here lets every host project use whatever package + Activity
// name it likes, while still binding to the same `.so` symbol.
//
// Host integration: in your Activity's onActivityResult,
//
//     dev.zed.gpui.NativeBridge.onActivityResult(requestCode, resultCode, data);
//
// after `super.onActivityResult(...)`. Nothing else is required.

package dev.zed.gpui;

import android.content.Intent;

public final class NativeBridge {
    private NativeBridge() {}

    /**
     * Forwarded from the host Activity's onActivityResult override. The
     * native implementation lives in the `gpui_platform_android` Rust crate and
     * dispatches the result to whichever Rust caller launched the
     * picker (SAF file/folder picker, PhotoPicker, etc.).
     */
    public static native void onActivityResult(int requestCode, int resultCode, Intent data);

    /**
     * Forwarded from the host Activity's single `OnBackPressedCallback`
     * (`handleOnBackPressed`) — delu 0151. The native implementation lives
     * in `gpui_platform_android` (`back_dispatch`) and queues the commit for
     * the app thread. The host wires it in its `onCreate`, e.g.:
     *
     *     getOnBackPressedDispatcher().addCallback(this,
     *         new OnBackPressedCallback(false) {
     *             @Override public void handleOnBackPressed() {
     *                 NativeBridge.onBackPressed();
     *             }
     *         });
     *
     * Enablement travels the other way: native calls the host's
     * `setDeluBackEnabled(boolean)`, which flips that callback's enabled
     * state on the UI thread.
     */
    public static native void onBackPressed();

    /** Predictive Back gesture started (delu 0154); `progress` is 0..1 (0 for a button press). */
    public static native void onBackStarted(float progress);

    /** The Back gesture moved; `progress` is how far along it is (0..1). */
    public static native void onBackProgressed(float progress);

    /** The Back gesture was cancelled (released short); nothing was committed. */
    public static native void onBackCancelled();

    /**
     * Reports the display's maximum supported refresh rate in Hz (from
     * `Display.getSupportedModes()`). The native implementation lives in
     * `gpui_platform_android` (`delu` patch 0107): it paces frames at that rate while
     * the app animates and asks the compositor for it through
     * `ANativeWindow_setFrameRate`. Calling it more than once is harmless;
     * an implausible value is ignored.
     */
    public static native void setDisplayMaxRefreshRate(float hz);

    /**
     * One call the keyboard made on {@link ImeActivity}'s connection (delu 0189), queued for
     * the app thread. `field` is the field the call was made on and `seq` numbers the calls.
     */
    static native void onImeCall(int kind, String text, int a, int b, int c, int field, long seq);
}
