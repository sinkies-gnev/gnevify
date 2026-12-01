package com.gnevify.app;

import java.net.URI;
import java.net.URISyntaxException;
import java.util.Arrays;
import java.util.HashSet;
import java.util.Locale;
import java.util.Set;

final class WrapperPolicy {
    static final String ASSET_HOST = "appassets.androidplatform.net";
    static final String ENTRY = "https://" + ASSET_HOST + "/index.html";
    private static final Set<String> SOUND_CLOUD_HOSTS = new HashSet<>(Arrays.asList(
            "api-v2.soundcloud.com", "soundcloud.com", "api.soundcloud.com",
            "playback.media-streaming.soundcloud.cloud", "cf-media.sndcdn.com"));

    private static final String UPDATE_FEED = "https://raw.githubusercontent.com/sinkies-gnev/gnevify/main/updates/stable.json";

    private WrapperPolicy() {}

    private static URI httpsUri(String input) {
        if (input == null || input.length() > 16384) return null;
        final URI uri;
        try { uri = new URI(input); }
        catch (URISyntaxException e) { return null; }
        String host = uri.getHost();
        if (!"https".equalsIgnoreCase(uri.getScheme()) || host == null) return null;
        String authority = uri.getRawAuthority();
        if (!host.equalsIgnoreCase(authority) && !(host + ":443").equalsIgnoreCase(authority)) return null;
        return uri;
    }

    static URI nativeUri(String input) {
        URI uri = httpsUri(input);
        if (uri == null || uri.getRawFragment() != null) return null;
        String host = uri.getHost().toLowerCase(Locale.ROOT);
        if (SOUND_CLOUD_HOSTS.contains(host) || UPDATE_FEED.equals(input)) return uri;
        String path = uri.getRawPath();
        if (host.equals("open.spotify.com") && path.matches("/embed/playlist/[A-Za-z0-9]{22}/?")) return uri;
        if (host.equals("api.music.yandex.ru") && (path.matches("/playlist/((ch|lk|ar)\\.)?[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}/?") ||
                path.matches("/users/(?!\\.{1,2}/)[A-Za-z0-9._-]{1,128}/playlists/[1-9][0-9]{0,9}/?"))) return uri;
        return null;
    }

    static boolean isSoundCloudUrl(String input) {
        URI uri = httpsUri(input);
        return uri != null && SOUND_CLOUD_HOSTS.contains(uri.getHost().toLowerCase(Locale.ROOT));
    }

    static URI redirect(URI from, String location) {
        if (location == null || location.isEmpty()) return null;
        try { return nativeUri(from.resolve(new URI(location)).toString()); }
        catch (URISyntaxException e) { return null; }
    }

    static boolean isUpdateDownload(String input) {
        return input != null && input.length() < 220 && input.matches(
                "https://github[.]com/sinkies-gnev/gnevify/releases/download/[A-Za-z0-9][A-Za-z0-9._-]{0,63}/(?:GNEVIFY-android[.]apk|GNEVIFY[.]apk)");
    }

    static boolean isDeveloperLink(String input) {
        return "https://t.me/gnevmods".equals(input) || "https://t.me/pcuxokud".equals(input);
    }

    static String assetPath(String input) {
        URI uri = httpsUri(input);
        if (uri == null || !ASSET_HOST.equalsIgnoreCase(uri.getRawAuthority())) return null;
        String path = uri.getPath();
        if (path == null || !path.startsWith("/") || path.indexOf('\\') >= 0 || path.indexOf('\u0000') >= 0) return null;
        if (path.equals("/")) return "index.html";
        for (String segment : path.substring(1).split("/", -1)) {
            if (segment.isEmpty() || segment.equals(".") || segment.equals("..")) return null;
        }
        return path.substring(1);
    }
}
