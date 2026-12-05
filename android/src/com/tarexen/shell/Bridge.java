package com.tarexen.shell;

import android.webkit.JavascriptInterface;
import android.widget.Toast;

/** window.TarexenNative in the page: downloads, saved by Rust. */
public final class Bridge {
    private final MainActivity activity;

    public Bridge(MainActivity activity) { this.activity = activity; }

    @JavascriptInterface
    public void save(String name, String mime, String base64) {
        final String message = Rust.save(activity, name, mime, base64);
        activity.runOnUiThread(() -> Toast.makeText(activity, message, Toast.LENGTH_LONG).show());
    }
}
