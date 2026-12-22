package dev.zed.gpui;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.fonts.Font;
import android.os.Build;

import androidx.annotation.RequiresApi;

import java.io.File;
import java.io.IOException;
import java.util.HashMap;
import java.util.Map;

/**
 * Draws one emoji glyph with Android's own renderer (delu 0190). Android 13 and later ship the
 * emoji font as COLRv1 vector layers, which the app's rasterizer cannot draw; the platform can,
 * and follows whatever format the next release brings.
 */
@RequiresApi(Build.VERSION_CODES.S)
final class EmojiPainter {
    /** One entry per system emoji file, so two at most. */
    private static final Map<String, Font> FONTS = new HashMap<>();

    private EmojiPainter() {}

    /**
     * The glyph at `size` pixels as {left, top, width, height, then width x height ARGB
     * pixels (not premultiplied)}. `left` and `top` are from the pen on the baseline, y down.
     * A glyph with no ink is four zeros.
     */
    static int[] draw(String path, int glyph, float size) throws IOException {
        Font font = FONTS.get(path);
        if (font == null) {
            font = new Font.Builder(new File(path)).build();
            FONTS.put(path, font);
        }
        Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
        paint.setTextSize(size);
        RectF ink = new RectF();
        font.getGlyphBounds(glyph, paint, ink);
        if (ink.isEmpty()) {
            return new int[4];
        }
        Rect box = new Rect();
        ink.roundOut(box);
        int width = box.width();
        int height = box.height();
        Bitmap bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
        new Canvas(bitmap)
                .drawGlyphs(new int[] {glyph}, 0, new float[] {-box.left, -box.top}, 0, 1, font, paint);
        int[] out = new int[4 + width * height];
        out[0] = box.left;
        out[1] = box.top;
        out[2] = width;
        out[3] = height;
        bitmap.getPixels(out, 4, width, 0, 0, width, height);
        bitmap.recycle();
        return out;
    }
}
