package com.gnevify.app;

import android.webkit.JavascriptInterface;
import org.json.JSONException;
import org.json.JSONObject;

final class WidgetBridge {
    private static final int MAX_PAYLOAD_LENGTH = 16384;

    interface Listener {
        void onState(WidgetState state);
    }

    private final Listener listener;
    private final Runnable timelineChanged;

    WidgetBridge(Listener listener, Runnable timelineChanged) {
        this.listener = listener;
        this.timelineChanged = timelineChanged;
    }

    @JavascriptInterface public void refreshTimeline() { timelineChanged.run(); }

    @JavascriptInterface public void update(String json) {
        if (json == null || json.length() > MAX_PAYLOAD_LENGTH) return;
        try {
            JSONObject object = new JSONObject(json);
            WidgetState state = WidgetState.fromFields(textField(object, "title"),
                    textField(object, "artist"), object.opt("playing"));
            // Artwork is accepted in the wire format. The text-only widget never fetches it.
            if (state != null) listener.onState(state);
        } catch (JSONException ignored) {
            // Invalid messages leave the previous state intact.
        }
    }

    private static Object textField(JSONObject object, String key) {
        return object.isNull(key) ? null : object.opt(key);
    }
}
