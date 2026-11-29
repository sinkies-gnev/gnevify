package com.gnevify.app;

import android.webkit.JavascriptInterface;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import javax.net.ssl.HttpsURLConnection;

final class SoundCloudBridge {
    private static final int MAX_RESPONSE_BYTES = 8 * 1024 * 1024;
    private static final int MAX_REDIRECTS = 5;
    private final ThreadPoolExecutor worker = new ThreadPoolExecutor(4, 4, 0, TimeUnit.SECONDS,
            new ArrayBlockingQueue<>(32));
    private final Callback callback;

    interface Callback { void reply(String id, int status, String text); }
    SoundCloudBridge(Callback callback) { this.callback = callback; }
    void close() { worker.shutdownNow(); }

    @JavascriptInterface
    public void request(String id, String url) {
        if (id == null || id.length() > 256) return;
        URI target = WrapperPolicy.nativeUri(url);
        if (target == null) {
            callback.reply(id, 403, "URL is not allowed");
            return;
        }
        try { worker.execute(() -> get(id, target)); }
        catch (RejectedExecutionException e) { callback.reply(id, 503, "Native request queue is unavailable"); }
    }

    private void get(String id, URI initialTarget) {
        URI target = initialTarget;
        try {
            for (int hop = 0; ; hop++) {
                HttpsURLConnection conn = (HttpsURLConnection) target.toURL().openConnection();
                try {
                    conn.setRequestMethod("GET");
                    conn.setInstanceFollowRedirects(false);
                    conn.setConnectTimeout(12000);
                    conn.setReadTimeout(15000);
                    conn.setUseCaches(false);
                    conn.setRequestProperty("Accept", "*/*");
                    int status = conn.getResponseCode();
                    if (status == 301 || status == 302 || status == 303 || status == 307 || status == 308) {
                        String location = conn.getHeaderField("Location");
                        if (location != null) {
                            if (hop == MAX_REDIRECTS) {
                                callback.reply(id, 502, "Too many redirects");
                                return;
                            }
                            target = WrapperPolicy.redirect(target, location);
                            if (target == null) {
                                callback.reply(id, 403, "Redirect URL is not allowed");
                                return;
                            }
                            continue;
                        }
                    }
                    InputStream stream = status >= 400 ? conn.getErrorStream() : conn.getInputStream();
                    callback.reply(id, status, readBody(stream));
                    return;
                } finally { conn.disconnect(); }
            }
        } catch (IOException | RuntimeException e) {
            // Do not echo full URLs (query strings may contain user-supplied values).
            callback.reply(id, 0, "Native HTTPS request failed");
        }
    }

    private static String readBody(InputStream stream) throws IOException {
        if (stream == null) return "";
        try (InputStream in = stream; ByteArrayOutputStream out = new ByteArrayOutputStream()) {
            byte[] chunk = new byte[8192];
            for (int n; (n = in.read(chunk)) != -1;) {
                if (n > MAX_RESPONSE_BYTES - out.size()) throw new IOException("Response exceeds size limit");
                out.write(chunk, 0, n);
            }
            return new String(out.toByteArray(), StandardCharsets.UTF_8);
        }
    }
}
