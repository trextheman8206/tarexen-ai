package com.tarexen.shell;

import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.webkit.ValueCallback;
import android.webkit.WebResourceResponse;
import android.webkit.WebView;

/** The Rust side of the app (android/rust/src/lib.rs). */
final class Rust {
    private Rust() {}

    static native void onCreate(MainActivity activity, Bundle state);
    static native void onActivityResult(MainActivity activity, int request, int result, Intent data);
    static native boolean onBack(MainActivity activity);
    static native WebResourceResponse intercept(MainActivity activity, String url);
    static native boolean shouldOverride(MainActivity activity, String url);
    static native void pageFinished(WebView view);
    static native boolean chooseFile(MainActivity activity, ValueCallback<Uri[]> callback, boolean multiple);
    static native String save(MainActivity activity, String name, String mime, String base64);
}
