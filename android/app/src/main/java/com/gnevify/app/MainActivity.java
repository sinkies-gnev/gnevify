package com.gnevify.app;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.graphics.Color;
import android.net.Uri;
import android.os.Bundle;
import android.webkit.MimeTypeMap;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Toast;
import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.Locale;
import java.util.Map;
import org.json.JSONObject;

public final class MainActivity extends Activity {
    private static final int PICK_JSON = 101;
    private WebView web;
    private SoundCloudBridge bridge;
    private ValueCallback<Uri[]> upload;

    private void openDeveloperLink(Uri url) {
        try {
            startActivity(new Intent(Intent.ACTION_VIEW, url));
        } catch (ActivityNotFoundException e) {
            Toast.makeText(this, "Нет приложения для открытия ссылки", Toast.LENGTH_SHORT).show();
        }
    }

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        web = new WebView(this);
        web.setBackgroundColor(Color.rgb(10, 10, 10));
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        s.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        // Audio may start after an async bridge response to a tap, or advance to the next track.
        s.setMediaPlaybackRequiresUserGesture(false);
        web.setWebViewClient(new WebViewClient() {
            @Override public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                if (request.isForMainFrame() && request.hasGesture() && WrapperPolicy.isDeveloperLink(request.getUrl().toString())) {
                    openDeveloperLink(request.getUrl());
                    return true;
                }
                return !request.isForMainFrame() || WrapperPolicy.assetPath(request.getUrl().toString()) == null;
            }
            @Override public boolean shouldOverrideUrlLoading(WebView view, String url) {
                return WrapperPolicy.assetPath(url) == null;
            }
            @Override public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest request) {
                Uri uri = request.getUrl();
                String path = WrapperPolicy.assetPath(uri.toString());
                if (path != null) return serveAsset(path);
                if (request.isForMainFrame() || WrapperPolicy.ASSET_HOST.equalsIgnoreCase(uri.getHost())) {
                    return error(403, "Forbidden");
                }
                // Keep browser-side artwork/audio requests on SoundCloud. API calls use the bridge.
                if (!isMedia(uri)) return error(403, "Forbidden");
                return null;
            }
        });
        web.setWebChromeClient(new WebChromeClient() {
            @Override public boolean onShowFileChooser(WebView view, ValueCallback<Uri[]> callback, FileChooserParams params) {
                if (upload != null) upload.onReceiveValue(null);
                upload = callback;
                Intent open = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                        .setType("*/*").putExtra(Intent.EXTRA_MIME_TYPES,
                                new String[]{"application/json", "text/json", "text/plain", "application/octet-stream"});
                try { startActivityForResult(open, PICK_JSON); }
                catch (ActivityNotFoundException e) {
                    upload.onReceiveValue(null);
                    upload = null;
                    Toast.makeText(MainActivity.this, "No document picker available", Toast.LENGTH_SHORT).show();
                }
                return true;
            }
        });
        bridge = new SoundCloudBridge((id, status, text) -> runOnUiThread(() -> {
            if (web == null || WrapperPolicy.assetPath(web.getUrl()) == null) return;
            web.evaluateJavascript("if(typeof window.GnevifyReply==='function')window.GnevifyReply(" +
                    jsString(id) + "," + status + "," + jsString(text) + ");", null);
        }));
        web.addJavascriptInterface(bridge, "GnevifyNative");
        setContentView(web);
        if (state == null || web.restoreState(state) == null) web.loadUrl(WrapperPolicy.ENTRY);
    }

    private static String jsString(String value) {
        return JSONObject.quote(value).replace("\u2028", "\\u2028").replace("\u2029", "\\u2029");
    }

    private static boolean isMedia(Uri uri) {
        // Artwork and playback CDNs; never used to expand the native bridge allowlist.
        String host = uri.getHost();
        if (host == null || !"https".equalsIgnoreCase(uri.getScheme()) || uri.getUserInfo() != null ||
                (uri.getPort() != -1 && uri.getPort() != 443)) return false;
        host = host.toLowerCase(Locale.ROOT);
        return host.endsWith(".sndcdn.com") || host.endsWith(".media-streaming.soundcloud.cloud") ||
                WrapperPolicy.isSoundCloudUrl(uri.toString());
    }

    private WebResourceResponse serveAsset(String path) {
        String extension = path.substring(path.lastIndexOf('.') + 1).toLowerCase(Locale.ROOT);
        String mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension);
        switch (extension) {
            case "html": mime = "text/html"; break;
            case "css": mime = "text/css"; break;
            case "js": case "mjs": mime = "application/javascript"; break;
            case "json": case "webmanifest": mime = "application/json"; break;
            case "svg": mime = "image/svg+xml"; break;
            default: if (mime == null) mime = "application/octet-stream";
        }
        boolean text = mime.startsWith("text/") || mime.equals("application/javascript") || mime.equals("application/json");
        Map<String, String> headers = new HashMap<>();
        headers.put("Content-Security-Policy", "frame-src 'none'; object-src 'none'; base-uri 'self'; " +
                "script-src 'self' 'unsafe-inline'; worker-src 'self' blob:; form-action 'none'");
        headers.put("X-Content-Type-Options", "nosniff");
        try {
            return new WebResourceResponse(mime, text ? "UTF-8" : null, 200, "OK", headers,
                    getAssets().open("web/" + path));
        } catch (IOException e) { return error(404, "Not Found"); }
    }

    private static WebResourceResponse error(int status, String reason) {
        return new WebResourceResponse("text/plain", "UTF-8", status, reason, null,
                new ByteArrayInputStream(reason.getBytes(StandardCharsets.UTF_8)));
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request == PICK_JSON && upload != null) {
            Uri uri = result == RESULT_OK && data != null ? data.getData() : null;
            upload.onReceiveValue(uri != null && "content".equals(uri.getScheme()) ? new Uri[]{uri} : null);
            upload = null;
        }
    }

    @Override protected void onSaveInstanceState(Bundle state) {
        super.onSaveInstanceState(state);
        if (web != null) web.saveState(state);
    }

    @Override public void onBackPressed() {
        if (web != null && web.canGoBack()) web.goBack(); else super.onBackPressed();
    }

    @Override protected void onDestroy() {
        if (upload != null) { upload.onReceiveValue(null); upload = null; }
        if (bridge != null) bridge.close();
        if (web != null) {
            WebView view = web;
            web = null;
            view.removeJavascriptInterface("GnevifyNative");
            view.destroy();
        }
        super.onDestroy();
    }
}
