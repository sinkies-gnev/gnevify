package com.gnevify.app;

public final class WidgetStateTest {
    public static void main(String[] args) {
        WidgetState state = WidgetState.fromFields(" Track \"A\" ", "Artist", true);
        check(state != null && "Track \"A\"".equals(state.title), "trimmed title");
        check("Artist".equals(state.artist) && state.playing, "artist and playback flag");
        check(state.stopped().matches(new WidgetState(state.title, state.artist, false)),
                "a stopped session must retain metadata");
        check(WidgetState.fromFields("Title", "Artist", "true") == null, "strict boolean");
        check(WidgetState.fromFields(12, "Artist", true) == null, "strict text");
        WidgetState empty = WidgetState.fromFields(null, null, false);
        check(empty != null && empty.matches(new WidgetState("", "", false)), "empty metadata");
        String longTitle = new String(new char[255]).replace('\0', 'x') + "\ud83c\udfb5" + "y";
        check(WidgetState.fromFields(longTitle, "", false).title.equals(longTitle.substring(0, 255)),
                "bounded title must not split a surrogate pair");
        check(WidgetState.Command.TOGGLE.wire.equals("toggle"), "toggle command");
        check(WidgetState.Command.NEXT.wire.equals("next"), "next command");
        System.out.println("PASS: 9 widget state and command checks");
    }

    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }
}
