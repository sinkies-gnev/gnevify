package com.gnevify.app;

final class WidgetState {
    private static final int MAX_TEXT_LENGTH = 256;

    final String title;
    final String artist;
    final boolean playing;

    WidgetState(String title, String artist, boolean playing) {
        this.title = title;
        this.artist = artist;
        this.playing = playing;
    }

    static WidgetState fromFields(Object title, Object artist, Object playing) {
        if ((title != null && !(title instanceof String))
                || (artist != null && !(artist instanceof String))
                || !(playing instanceof Boolean)) return null;
        return new WidgetState(clean((String) title), clean((String) artist), (Boolean) playing);
    }

    private static String clean(String value) {
        if (value == null) return "";
        String text = value.trim();
        if (text.length() <= MAX_TEXT_LENGTH) return text;
        int end = Character.isHighSurrogate(text.charAt(MAX_TEXT_LENGTH - 1))
                ? MAX_TEXT_LENGTH - 1 : MAX_TEXT_LENGTH;
        return text.substring(0, end).trim();
    }

    WidgetState stopped() {
        return playing ? new WidgetState(title, artist, false) : this;
    }

    boolean matches(WidgetState other) {
        return title.equals(other.title) && artist.equals(other.artist) && playing == other.playing;
    }

    enum Command {
        TOGGLE("toggle"), NEXT("next");

        final String wire;

        Command(String wire) {
            this.wire = wire;
        }
    }
}
