package com.gnevify.app;

public final class VkPlaylistPolicyTest {
    public static void main(String[] args) {
        String url = "https://vk.ru/music/playlist/-147845620_5_abc";
        if (!VkPlaylistPolicy.allows(url)) throw new AssertionError("canonical playlist");
        for (String bad : new String[]{null, url + "?redirect=x", url + "\n", url + "/", url.replace("vk.ru", "vk.ru.invalid"),
                url.replace("vk.ru", "vk.ru@host.invalid"), url.replace("https", "http"), url.replace("-147", "-0147"),
                url.replace("playlist/", "playlist/%2E%2E/"), url.replace("_5", "_0")}) {
            if (VkPlaylistPolicy.allows(bad)) throw new AssertionError("invalid playlist accepted");
        }
        if (!VkPlaylistPolicy.validRequestId("123") || VkPlaylistPolicy.validRequestId("1;")) throw new AssertionError("request id");
        String mobile = "https://m.vk.ru/audio?act=audio_playlist-147845620_5_abc";
        if (!VkPlaylistPolicy.hasKey(url) || !VkPlaylistPolicy.allowsNavigation(url, mobile)
                || VkPlaylistPolicy.allowsNavigation(url, mobile.replace("_5_", "_6_"))
                || VkPlaylistPolicy.allowsNavigation(url, mobile + "&x=1")) throw new AssertionError("same playlist only");
        System.out.println("VK playlist navigation policy: PASS");
    }
}
