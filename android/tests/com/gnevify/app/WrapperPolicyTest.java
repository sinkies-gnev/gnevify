package com.gnevify.app;

public final class WrapperPolicyTest {
    private static int checks;
    private static void check(boolean value, String label) {
        if (!value) throw new AssertionError(label);
        checks++;
    }
    public static void main(String[] args) {
        for (String host : new String[]{"api-v2.soundcloud.com", "soundcloud.com", "api.soundcloud.com",
                "playback.media-streaming.soundcloud.cloud", "cf-media.sndcdn.com"}) {
            check(WrapperPolicy.nativeUri("https://" + host + "/path?q=a%2Bb") != null, host);
        }
        for (String url : new String[]{"http://soundcloud.com/", "//soundcloud.com/", "https://localhost/",
                "https://soundcloud.com.example.org", "https://evil.soundcloud.com", "https://soundcloud.com@evil.com",
                "https://evil.com@soundcloud.com", "https://127.0.0.1/", "https://soundcloud.com:81/",
                "https://soundcloud.com:", "https://soundcloud.com./", "https://soundcloud%2Ecom/",
                "https://soundcloud.com\\@evil.com/", "https://soundcloud.com/#frag", "https://soundcloud.com/\n"}) {
            check(WrapperPolicy.nativeUri(url) == null, url);
        }
        for (String url : new String[]{
                "https://api.music.yandex.ru/playlist/2042ead9-189e-094a-b8d9-d6c8cd0ba35c",
                "https://api.music.yandex.ru/users/music.partners/playlists/1245",
                "https://open.spotify.com/embed/playlist/1bzc044j4Zq0kaLrLpCBDI"}) {
            check(WrapperPolicy.nativeUri(url) != null, "public playlist URL");
            check(!WrapperPolicy.isSoundCloudUrl(url), "playlist URL is not a media URL");
        }
        for (String url : new String[]{"https://api.music.yandex.ru/account/status",
                "https://open.spotify.com/embed/track/1bzc044j4Zq0kaLrLpCBDI",
                "https://open.spotify.com/embed/playlist/../playlist/1bzc044j4Zq0kaLrLpCBDI",
                "https://api.music.yandex.ru/users/%2e%2e/playlists/1245"}) {
            check(WrapperPolicy.nativeUri(url) == null, "unrelated or malformed playlist URL");
        }
        String feed = "https://raw.githubusercontent.com/sinkies-gnev/gnevify/main/updates/stable.json";
        check(WrapperPolicy.nativeUri(feed) != null, "exact update feed");
        check(WrapperPolicy.nativeUri(feed + "?x=1") == null, "no update feed query");
        check(WrapperPolicy.nativeUri(feed.replace("main", "old")) == null, "no alternate feed branch");
        check(!WrapperPolicy.isSoundCloudUrl(feed), "feed is not a media resource");
        String asset = "https://github.com/sinkies-gnev/gnevify/releases/download/updates-v1/GNEVIFY-android.apk";
        check(WrapperPolicy.isUpdateDownload(asset), "expected package link");
        check(!WrapperPolicy.isUpdateDownload(asset.replace("github.com", "github.com.evil")), "no lookalike host");
        check(!WrapperPolicy.isUpdateDownload(asset.replace("updates-v1", "%2e%2e")), "no encoded release tag");
        check(WrapperPolicy.isDeveloperLink("https://t.me/gnevmods"), "sinkies Telegram address");
        check(WrapperPolicy.isDeveloperLink("https://t.me/pcuxokud"), "evrash Telegram address");
        check(!WrapperPolicy.isDeveloperLink("https://t.me/gnevmods/more"), "unrelated developer link");
        java.net.URI from = WrapperPolicy.nativeUri("https://api-v2.soundcloud.com/a");
        check(WrapperPolicy.redirect(from, "/resolved").getPath().equals("/resolved"), "relative redirect");
        check(WrapperPolicy.redirect(from, "//api.soundcloud.com/b") != null, "allowed cross-host redirect");
        check(WrapperPolicy.redirect(from, "//example.org/b") == null, "foreign redirect");
        check(WrapperPolicy.redirect(from, "http://api.soundcloud.com/b") == null, "downgrade redirect");
        check(WrapperPolicy.redirect(from, null) == null, "missing redirect");
        for (String path : new String[]{"index.html", "css/app.css", "img/My Cover.png"}) {
            check(path.equals(WrapperPolicy.assetPath("https://appassets.androidplatform.net/" + path.replace(" ", "%20"))), path);
        }
        for (String url : new String[]{"file:///android_asset/index.html", "https://elsewhere.net/index.html",
                "https://appassets.androidplatform.net/%2e%2e/index.html", "https://appassets.androidplatform.net/a/../index.html",
                "https://appassets.androidplatform.net/foo%5cindex.html", "https://appassets.androidplatform.net:444/index.html",
                "https://evil@appassets.androidplatform.net/index.html", "https://appassets.androidplatform.net/a//b"}) {
            check(WrapperPolicy.assetPath(url) == null, url);
        }
        check("index.html".equals(WrapperPolicy.assetPath(WrapperPolicy.ENTRY + "?v=1#tracks")), "ignore query and hash for assets");
        System.out.println("PASS: " + checks + " URL, redirect and asset-routing checks");
    }
}
