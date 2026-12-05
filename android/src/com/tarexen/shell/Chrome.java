package com.tarexen.shell;

import android.net.Uri;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebView;

/** The page asking for a file, handed to Rust. */
public final class Chrome extends WebChromeClient {
    private final MainActivity activity;

    public Chrome(MainActivity activity) { this.activity = activity; }

    @Override
    public boolean onShowFileChooser(WebView view, ValueCallback<Uri[]> callback, FileChooserParams params) {
        return Rust.chooseFile(activity, callback, params.getMode() == FileChooserParams.MODE_OPEN_MULTIPLE);
    }
}
