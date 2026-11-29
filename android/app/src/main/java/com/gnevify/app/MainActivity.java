package com.gnevify.app;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.view.DisplayCutout;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.webkit.MimeTypeMap;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import android.widget.Toast;
import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.lang.ref.WeakReference;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.Locale;
import java.util.Map;
import org.json.JSONObject;

public final class MainActivity extends Activity {
    private static final int PICK_JSON = 101;
    private static WeakReference<MainActivity> widgetActivity = new WeakReference<>(null);
    private WebView web;
    private SoundCloudBridge bridge;
    private ValueCallback<Uri[]> upload;
    private boolean pageReady;
    private String insetScript;
    private String appliedInsetScript;

    private void openDeveloperLink(Uri url) {
        try {
            startActivity(new Intent(Intent.ACTION_VIEW, url));
        } catch (ActivityNotFoundException e) {
            Toast.makeText(this, "Нет приложения для открытия ссылки", Toast.LENGTH_SHORT).show();
        }
    }

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        widgetActivity = new WeakReference<>(this);
        NowPlayingWidget.stop(this);
        configureEdgeToEdge();
        int background = Color.rgb(10, 10, 10);
        FrameLayout root = new FrameLayout(this);
        root.setBackgroundColor(background);
        root.setOnApplyWindowInsetsListener(this::applyWindowInsets);
        web = new WebView(this);
        web.setBackgroundColor(background);
        root.addView(web, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        s.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        // Audio may start after an async bridge response to a tap, or advance to the next track.
        s.setMediaPlaybackRequiresUserGesture(false);
        web.setWebViewClient(new WebViewClient() {
            @Override public void onPageStarted(WebView view, String url, Bitmap favicon) {
                pageReady = false;
                appliedInsetScript = null;
                if (ownsWidget()) NowPlayingWidget.stop(MainActivity.this);
            }
            @Override public boolean onRenderProcessGone(WebView view, RenderProcessGoneDetail detail) {
                disposeWebView();
                if (ownsWidget()) {
                    widgetActivity.clear();
                    NowPlayingWidget.stop(MainActivity.this);
                }
                finish();
                return true;
            }
            @Override public void onPageCommitVisible(WebView view, String url) {
                pageReady = WrapperPolicy.assetPath(url) != null;
                publishInsets();
            }
            @Override public void onPageFinished(WebView view, String url) {
                // Reapply in case the root element was replaced during load.
                pageReady = WrapperPolicy.assetPath(url) != null;
                appliedInsetScript = null;
                publishInsets();
            }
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
        WebView widgetView = web;
        web.addJavascriptInterface(new WidgetBridge(widgetState -> runOnUiThread(() -> {
            if (web == widgetView && ownsWidget() && isWidgetEntry()) {
                NowPlayingWidget.publish(this, widgetState);
            }
        })), "GnevifyWidget");
        setContentView(root);
        root.requestApplyInsets();
        if (state == null || web.restoreState(state) == null) web.loadUrl(WrapperPolicy.ENTRY);
    }

    private boolean ownsWidget() {
        return widgetActivity.get() == this;
    }

    private boolean isWidgetEntry() {
        return web != null && "index.html".equals(WrapperPolicy.assetPath(web.getUrl()));
    }

    static boolean dispatchWidgetCommand(WidgetState.Command command, Runnable unavailable) {
        MainActivity activity = widgetActivity.get();
        if (activity == null || activity.isFinishing() || !activity.pageReady || !activity.isWidgetEntry()) {
            return false;
        }
        String script = "(() => { if (typeof window.GnevifyWidgetCommand !== 'function') return false; "
                + "return window.GnevifyWidgetCommand(" + jsString(command.wire) + ") === true; })();";
        activity.web.evaluateJavascript(script, result -> {
            if (!"true".equals(result)) unavailable.run();
        });
        return true;
    }

    @SuppressWarnings("deprecation")
    private void configureEdgeToEdge() {
        Window window = getWindow();
        View decor = window.getDecorView();
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false);
            WindowInsetsController controller = window.getInsetsController();
            if (controller != null) {
                controller.setSystemBarsAppearance(0, WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                        | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS);
            }
        } else {
            decor.setSystemUiVisibility(View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                    | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
        }
        if (Build.VERSION.SDK_INT >= 28) {
            WindowManager.LayoutParams params = window.getAttributes();
            params.layoutInDisplayCutoutMode = Build.VERSION.SDK_INT >= 30
                    ? WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                    : WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            window.setAttributes(params);
        }
        if (Build.VERSION.SDK_INT >= 29) {
            window.setStatusBarContrastEnforced(false);
            // Keep the system scrim for three-button navigation; gesture navigation stays transparent.
            window.setNavigationBarContrastEnforced(true);
        }
    }

    @SuppressWarnings("deprecation")
    private WindowInsets applyWindowInsets(View root, WindowInsets insets) {
        int top, right, bottom, left, imeBottom;
        WindowInsets forWeb = insets;
        if (Build.VERSION.SDK_INT >= 30) {
            Insets safe = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            top = safe.top;
            right = safe.right;
            bottom = safe.bottom;
            left = safe.left;
            imeBottom = insets.getInsets(WindowInsets.Type.ime()).bottom;
            // The root resizes the actual WebView; don't also shrink WebView's visual viewport.
            forWeb = new WindowInsets.Builder(insets).setInsets(WindowInsets.Type.ime(), Insets.NONE).build();
        } else {
            // Legacy system-window insets can include the IME or omit bars behind layout flags.
            WindowInsets stable = root.getRootWindowInsets();
            if (stable == null) stable = insets;
            top = stable.getStableInsetTop();
            right = stable.getStableInsetRight();
            bottom = stable.getStableInsetBottom();
            left = stable.getStableInsetLeft();
            imeBottom = insets.getSystemWindowInsetBottom();
            imeBottom = imeBottom > bottom ? imeBottom : 0;
            if (imeBottom > 0) {
                forWeb = insets.replaceSystemWindowInsets(insets.getSystemWindowInsetLeft(),
                        insets.getSystemWindowInsetTop(), insets.getSystemWindowInsetRight(), 0);
            }
            if (Build.VERSION.SDK_INT >= 28) {
                DisplayCutout cutout = stable.getDisplayCutout();
                if (cutout != null) {
                    top = Math.max(top, cutout.getSafeInsetTop());
                    right = Math.max(right, cutout.getSafeInsetRight());
                    bottom = Math.max(bottom, cutout.getSafeInsetBottom());
                    left = Math.max(left, cutout.getSafeInsetLeft());
                }
            }
        }
        if (root.getPaddingBottom() != imeBottom) root.setPadding(0, 0, 0, imeBottom);
        // A keyboard that covers the bottom safe area already moved the WebView above it.
        updateInsetScript(top, right, Math.max(0, bottom - imeBottom), left);
        return forWeb;
    }

    private void updateInsetScript(int top, int right, int bottom, int left) {
        float density = web.getResources().getDisplayMetrics().density;
        insetScript = "(() => { const root = document.documentElement; if (!root) return; "
                + "root.style.setProperty('--native-top', '" + top / density + "px');"
                + "root.style.setProperty('--native-right', '" + right / density + "px');"
                + "root.style.setProperty('--native-bottom', '" + bottom / density + "px');"
                + "root.style.setProperty('--native-left', '" + left / density + "px'); })();";
        publishInsets();
    }

    private void publishInsets() {
        if (!pageReady || web == null || WrapperPolicy.assetPath(web.getUrl()) == null
                || insetScript == null || insetScript.equals(appliedInsetScript)) return;
        appliedInsetScript = insetScript;
        web.evaluateJavascript(insetScript, null);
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
        disposeWebView();
        if (ownsWidget()) {
            widgetActivity.clear();
            NowPlayingWidget.stop(this);
        }
        super.onDestroy();
    }

    private void disposeWebView() {
        if (web == null) return;
        WebView view = web;
        web = null;
        if (view.getParent() instanceof ViewGroup) ((ViewGroup) view.getParent()).removeView(view);
        view.destroy();
    }
}
