package com.tarexen.shell;

import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebView;
import android.webkit.WebViewClient;

/** WebView page events, handed to Rust. */
public final class Client extends WebViewClient {
    private final MainActivity activity;

    public Client(MainActivity activity) { this.activity = activity; }

    @Override
    public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest request) {
        return Rust.intercept(activity, request.getUrl().toString());
    }

    @Override
    public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
        return Rust.shouldOverride(activity, request.getUrl().toString());
    }

    @Override
    public void onPageFinished(WebView view, String url) { Rust.pageFinished(view); }
}
