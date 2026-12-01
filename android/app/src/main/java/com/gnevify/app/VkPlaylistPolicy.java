package com.gnevify.app;

import java.util.regex.Pattern;

final class VkPlaylistPolicy {
    private static final Pattern URL = Pattern.compile("https://vk[.]ru/music/playlist/-?[1-9][0-9]{0,14}_[1-9][0-9]{0,14}(?:_[A-Za-z0-9]{1,128})?");
    private static final Pattern ID = Pattern.compile("[1-9][0-9]{0,15}");
    static boolean allows(String url) { return url != null && URL.matcher(url).matches(); }
    static boolean validRequestId(String id) { return id != null && ID.matcher(id).matches(); }
    static String mobileUrl(String desktop) {
        return allows(desktop) ? "https://m.vk.ru/audio?act=audio_playlist" + desktop.substring("https://vk.ru/music/playlist/".length()) : null;
    }
    static boolean allowsNavigation(String canonical, String destination) {
        if (!allows(canonical) || destination == null) return false;
        String mobile = mobileUrl(canonical);
        return canonical.equals(destination) || mobile.equals(destination)
                || mobile.replaceFirst("_([A-Za-z0-9]+)$", "%2F$1").equals(destination) && hasKey(canonical);
    }
    static boolean hasKey(String canonical) {
        return allows(canonical) && canonical.substring(canonical.lastIndexOf('/') + 1).split("_").length == 3;
    }
    private VkPlaylistPolicy() {}
}
