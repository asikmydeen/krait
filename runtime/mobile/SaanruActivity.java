package org.saanrulang.webhost;

import android.app.Activity;
import android.os.Bundle;
import android.net.Uri;
import android.view.View;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.Collections;
import java.util.Locale;

/** A private HTTPS origin backed entirely by assets in this APK. */
public final class SaanruActivity extends Activity {
    private static final String DOMAIN = "appassets.androidplatform.net";
    private static final String START = "https://" + DOMAIN + "/app/index.html";
    private WebView page;

    private static boolean local(Uri uri) {
        return "https".equals(uri.getScheme()) && DOMAIN.equals(uri.getAuthority())
            && uri.getPath() != null && uri.getPath().startsWith("/app/");
    }

    private static String mime(String path) {
        String p = path.toLowerCase(Locale.ROOT);
        if (p.endsWith(".wasm")) return "application/wasm";
        if (p.endsWith(".js") || p.endsWith(".mjs")) return "text/javascript";
        if (p.endsWith(".css")) return "text/css";
        if (p.endsWith(".html")) return "text/html";
        if (p.endsWith(".svg")) return "image/svg+xml";
        if (p.endsWith(".woff2")) return "font/woff2";
        if (p.endsWith(".json")) return "application/json";
        String type = java.net.URLConnection.guessContentTypeFromName(path);
        return type == null ? "application/octet-stream" : type;
    }

    private static WebResourceResponse missing() {
        return new WebResourceResponse("text/plain", "utf-8", 404, "Not Found",
            Collections.emptyMap(), new ByteArrayInputStream(new byte[0]));
    }

    private final class LocalClient extends WebViewClient {
        @Override public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest request) {
            Uri uri = request.getUrl();
            if (!"GET".equals(request.getMethod()) || !local(uri)) return missing();
            String path = uri.getPath().substring(5);
            if (path.isEmpty()) path = "index.html";
            for (String segment : path.split("/", -1))
                if (segment.isEmpty() || segment.equals(".") || segment.equals("..") ||
                    segment.indexOf('\\') >= 0 || segment.indexOf(0) >= 0) return missing();
            try {
                InputStream input = getAssets().open("web/" + path);
                String type = mime(path);
                return new WebResourceResponse(type, type.startsWith("text/") ? "utf-8" : null, input);
            } catch (IOException ex) { return missing(); }
        }
        @Override public boolean shouldOverrideUrlLoading(WebView view, String url) {
            return !local(Uri.parse(url));
        }
        @Override public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
            return !local(request.getUrl());
        }
    }

    @Override public void onCreate(Bundle saved) {
        super.onCreate(saved);
        page = new WebView(this);
        WebSettings prefs = page.getSettings();
        prefs.setJavaScriptEnabled(true);
        prefs.setDomStorageEnabled(true);
        prefs.setAllowFileAccess(false);
        prefs.setAllowContentAccess(false);
        prefs.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        page.setWebViewClient(new LocalClient());
        setContentView(page);
        if (saved == null || page.restoreState(saved) == null) page.loadUrl(START);
    }
    @Override protected void onPause() { page.onPause(); super.onPause(); }
    @Override protected void onResume() { super.onResume(); page.onResume(); }
    @Override protected void onSaveInstanceState(Bundle out) { super.onSaveInstanceState(out); page.saveState(out); }
    @Override public void onBackPressed() { if (page.canGoBack()) page.goBack(); else super.onBackPressed(); }
    @Override protected void onDestroy() {
        setContentView(new View(this));
        page.destroy();
        super.onDestroy();
    }
}
