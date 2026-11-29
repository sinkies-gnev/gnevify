package com.gnevify.app;

import android.app.PendingIntent;
import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.widget.RemoteViews;

public final class NowPlayingWidget extends AppWidgetProvider {
    private static final String PREFS = "now_playing_widget";
    private static final String TOGGLE = "com.gnevify.app.widget.TOGGLE";
    private static final String NEXT = "com.gnevify.app.widget.NEXT";
    // Used only on the main thread. A new process always starts with stopped playback.
    private static WidgetState latest;

    private static SharedPreferences prefs(Context context) {
        return context.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    private static WidgetState current(Context context) {
        if (latest != null) return latest;
        SharedPreferences prefs = prefs(context);
        latest = new WidgetState(prefs.getString("title", ""), prefs.getString("artist", ""), false);
        return latest;
    }

    static void publish(Context context, WidgetState state) {
        WidgetState previous = current(context);
        if (previous.matches(state)) return;
        latest = state;
        if (!state.title.equals(previous.title) || !state.artist.equals(previous.artist)) {
            prefs(context).edit().putString("title", state.title).putString("artist", state.artist).apply();
        }
        refresh(context);
    }

    static void stop(Context context) {
        latest = current(context).stopped();
        refresh(context);
    }

    private static void refresh(Context context) {
        AppWidgetManager manager = AppWidgetManager.getInstance(context);
        ComponentName provider = new ComponentName(context, NowPlayingWidget.class);
        update(context, manager, manager.getAppWidgetIds(provider));
    }

    @Override public void onUpdate(Context context, AppWidgetManager manager, int[] ids) {
        update(context, manager, ids);
    }

    @Override public void onReceive(Context context, Intent intent) {
        WidgetState.Command command;
        if (TOGGLE.equals(intent.getAction())) command = WidgetState.Command.TOGGLE;
        else if (NEXT.equals(intent.getAction())) command = WidgetState.Command.NEXT;
        else {
            super.onReceive(context, intent);
            return;
        }
        Context app = context.getApplicationContext();
        if (!MainActivity.dispatchWidgetCommand(command, () -> openStopped(app))) openStopped(app);
    }

    private static void openStopped(Context context) {
        stop(context);
        context.startActivity(openIntent(context));
    }

    private static Intent openIntent(Context context) {
        return new Intent(context, MainActivity.class).setAction(Intent.ACTION_MAIN)
                .addCategory(Intent.CATEGORY_LAUNCHER)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TOP
                        | Intent.FLAG_ACTIVITY_SINGLE_TOP);
    }

    private static PendingIntent controlIntent(Context context, String action) {
        Intent intent = new Intent(context, NowPlayingWidget.class).setAction(action)
                .addFlags(Intent.FLAG_RECEIVER_FOREGROUND);
        return PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_IMMUTABLE);
    }

    private static void update(Context context, AppWidgetManager manager, int[] ids) {
        if (ids.length == 0) return;
        WidgetState state = current(context);
        RemoteViews views = new RemoteViews(context.getPackageName(), R.layout.widget_now_playing);
        views.setTextViewText(R.id.widget_title, state.title.isEmpty()
                ? context.getString(R.string.widget_idle) : state.title);
        views.setTextViewText(R.id.widget_artist, state.artist);
        views.setImageViewResource(R.id.widget_toggle,
                state.playing ? R.drawable.widget_pause : R.drawable.widget_play);
        views.setContentDescription(R.id.widget_toggle, context.getString(
                state.playing ? R.string.widget_pause : R.string.widget_play));
        views.setOnClickPendingIntent(R.id.widget_toggle, controlIntent(context, TOGGLE));
        views.setOnClickPendingIntent(R.id.widget_next, controlIntent(context, NEXT));
        views.setOnClickPendingIntent(R.id.widget_metadata, PendingIntent.getActivity(
                context, 0, openIntent(context), PendingIntent.FLAG_IMMUTABLE));
        manager.updateAppWidget(ids, views);
    }
}
