package com.gnevify.app;

import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.View;
import android.webkit.CookieManager;
import android.webkit.JavascriptInterface;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import org.json.JSONObject;

final class VkPlaylistLookup {
    private final FrameLayout root;
    private final SoundCloudBridge.Callback result;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private WebView source;
    private String id;
    private boolean closed;

    VkPlaylistLookup(FrameLayout root, SoundCloudBridge.Callback result) {
        this.root = root;
        this.result = result;
    }

    @JavascriptInterface public void vkPlaylist(String requestId, String url) {
        if (!VkPlaylistPolicy.validRequestId(requestId)) return;
        handler.post(() -> start(requestId, url));
    }

    private void start(String requestId, String url) {
        if (closed) return;
        if (!VkPlaylistPolicy.allows(url)) { result.reply(requestId, 400, ""); return; }
        if (source != null) { result.reply(requestId, 409, ""); return; }
        final String extractor;
        try (InputStream input = root.getContext().getAssets().open("vk-playlist.js")) {
            ByteArrayOutputStream buffer = new ByteArrayOutputStream();
            byte[] chunk = new byte[4096];
            for (int size; (size = input.read(chunk)) != -1;) buffer.write(chunk, 0, size);
            extractor = new String(buffer.toByteArray(), StandardCharsets.UTF_8);
        } catch (IOException e) {
            result.reply(requestId, 500, "");
            return;
        }
        final WebView isolated = new WebView(root.getContext());
        source = isolated;
        id = requestId;
        isolated.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        WebSettings settings = isolated.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        settings.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        settings.setMediaPlaybackRequiresUserGesture(true);
        settings.setCacheMode(WebSettings.LOAD_NO_CACHE);
        if (VkPlaylistPolicy.hasKey(url)) {
            String desktop = settings.getUserAgentString()
                    .replaceFirst("\\(Linux; Android [^)]*\\)", "(Windows NT 10.0; Win64; x64)")
                    .replace(" Version/4.0", "").replace(" Mobile Safari", " Safari");
            settings.setUserAgentString(desktop);
        }
        CookieManager.getInstance().setAcceptThirdPartyCookies(isolated, false);
        isolated.setWebViewClient(new WebViewClient() {
            @Override public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                return !request.isForMainFrame() || !VkPlaylistPolicy.allowsNavigation(url, request.getUrl().toString());
            }
            @Override public boolean shouldOverrideUrlLoading(WebView view, String destination) {
                return !VkPlaylistPolicy.allowsNavigation(url, destination);
            }
            @Override public void onReceivedHttpError(WebView view, WebResourceRequest request, WebResourceResponse response) {
                if (request.isForMainFrame() && response.getStatusCode() >= 400 && source == isolated) {
                    handler.post(() -> { if (source == isolated) finish(response.getStatusCode(), ""); });
                }
            }
            @Override public boolean onRenderProcessGone(WebView view, RenderProcessGoneDetail detail) {
                if (source == isolated) finish(502, "");
                return true;
            }
        });
        root.addView(isolated, 0, new FrameLayout.LayoutParams(360, 640));
        final long deadline = SystemClock.uptimeMillis() + 24000;
        isolated.loadUrl(VkPlaylistPolicy.hasKey(url) ? url : VkPlaylistPolicy.mobileUrl(url));
        handler.postDelayed(new Runnable() {
            private String best;
            private int count;
            private long changed = SystemClock.uptimeMillis();
            @Override public void run() {
                if (source != isolated) return;
                if (SystemClock.uptimeMillis() >= deadline) {
                    finish(best == null ? 404 : 200, best == null ? "" : best);
                    return;
                }
                if (!VkPlaylistPolicy.allowsNavigation(url, isolated.getUrl())) { handler.postDelayed(this, 400); return; }
                isolated.evaluateJavascript(extractor, body -> {
                    if (source != isolated) return;
                    long now = SystemClock.uptimeMillis();
                    if (body != null && body.length() <= 1_048_576) {
                        try {
                            JSONObject data = new JSONObject(body);
                            int rows = data.getJSONArray("tracks").length();
                            if (rows >= count && rows > 0) {
                                if (!body.equals(best)) changed = now;
                                count = rows;
                                best = body;
                                if (rows == data.getInt("total")) { finish(200, body); return; }
                            }
                        } catch (org.json.JSONException ignored) {
                            // The public page is still rendering or has no playlist metadata.
                        }
                    }
                    if (best != null && now - changed >= 4500) finish(200, best);
                    else handler.postDelayed(this, 450);
                });
            }
        }, 500);
        handler.postDelayed(() -> { if (source == isolated) finish(504, ""); }, 27000);
    }

    private void finish(int status, String body) {
        String requestId = id;
        id = null;
        WebView view = source;
        source = null;
        if (view != null) {
            root.removeView(view);
            view.stopLoading();
            view.destroy();
        }
        if (!closed && requestId != null) result.reply(requestId, status, body);
    }

    void close() {
        closed = true;
        handler.removeCallbacksAndMessages(null);
        finish(499, "");
    }
}
