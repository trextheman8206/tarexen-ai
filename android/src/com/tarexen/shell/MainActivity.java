package com.tarexen.shell;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.webkit.ValueCallback;
import android.webkit.WebView;

/**
 * TAREXEN for Android. The app itself is Rust (android/rust, libtarexen.so): Android starts apps through a Java
 * Activity, so this class only hands each event to it.
 */
public class MainActivity extends Activity {
    static { System.loadLibrary("tarexen"); }

    WebView web;
    ValueCallback<Uri[]> pending;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        Rust.onCreate(this, state);
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        Rust.onActivityResult(this, request, result, data);
    }

    @Override
    protected void onSaveInstanceState(Bundle out) {
        super.onSaveInstanceState(out);
        if (web != null) web.saveState(out);
    }

    @Override
    public void onBackPressed() {
        if (!Rust.onBack(this)) super.onBackPressed();
    }
}
