package com.gnevify.app;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.media.AudioAttributes;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Binder;
import android.os.Build;
import android.os.IBinder;
import android.os.SystemClock;
import android.util.Log;

/** Publishes system controls. The bound WebView is the only playback engine. */
public final class MediaPlaybackService extends Service {
    private static final String TAG = "GnevifyTransport";
    private static final String CHANNEL = "media_playback";
    private static final int NOTIFICATION_ID = 201;
    private static final String COMMAND_PREFIX = "com.gnevify.app.transport.";

    enum Command { PLAY, PAUSE, PREVIOUS, NEXT, SEEK }

    interface Controller {
        void dispatch(Command command, long positionMs);
    }

    final class LocalBinder extends Binder {
        MediaPlaybackService service() { return MediaPlaybackService.this; }
    }

    private final LocalBinder binder = new LocalBinder();
    private NotificationManager notifications;
    private MediaSession session;
    private Controller controller;
    private WidgetState track;
    private long duration;
    private int playback = PlaybackState.STATE_NONE;
    private boolean foreground;
    private long lastPromotionAttempt = -10_000;

    @SuppressWarnings("deprecation")
    @Override public void onCreate() {
        super.onCreate();
        notifications = getSystemService(NotificationManager.class);
        if (Build.VERSION.SDK_INT >= 26) {
            NotificationChannel channel = new NotificationChannel(CHANNEL,
                    getString(R.string.media_channel), NotificationManager.IMPORTANCE_LOW);
            channel.setShowBadge(false);
            notifications.createNotificationChannel(channel);
        }
        session = new MediaSession(this, TAG);
        if (Build.VERSION.SDK_INT < 26) {
            session.setFlags(MediaSession.FLAG_HANDLES_MEDIA_BUTTONS | MediaSession.FLAG_HANDLES_TRANSPORT_CONTROLS);
        }
        session.setPlaybackToLocal(new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build());
        session.setSessionActivity(openApp());
        session.setCallback(new MediaSession.Callback() {
            @Override public void onPlay() { dispatch(Command.PLAY, 0); }
            @Override public void onPause() { dispatch(Command.PAUSE, 0); }
            @Override public void onSkipToPrevious() { dispatch(Command.PREVIOUS, 0); }
            @Override public void onSkipToNext() { dispatch(Command.NEXT, 0); }
            @Override public void onSeekTo(long positionMs) { dispatch(Command.SEEK, positionMs); }
        });
    }

    @Override public IBinder onBind(Intent intent) { return binder; }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        // Notification action PendingIntents on older releases. No cold-start playback.
        String action = intent == null ? null : intent.getAction();
        for (Command command : Command.values()) {
            if (command != Command.SEEK && (COMMAND_PREFIX + command).equals(action)) {
                dispatch(command, 0);
                break;
            }
        }
        stopSelf(startId);
        return START_NOT_STICKY;
    }

    void attach(Controller owner) {
        if (controller != owner) clear();
        controller = owner;
    }

    void detach(Controller owner) {
        if (controller != owner) return;
        clear();
        controller = null;
    }

    void clear(Controller owner) {
        if (controller == owner) clear();
    }

    private void dispatch(Command command, long positionMs) {
        if (controller == null || track == null) return;
        if (command == Command.SEEK && (duration <= 0 || playback == PlaybackState.STATE_BUFFERING)) return;
        controller.dispatch(command, Math.max(0, Math.min(positionMs, duration)));
    }

    void update(Controller owner, WidgetState next, long positionMs, long durationMs, boolean buffering) {
        if (controller != owner) return;
        // During a queue transition the widget sends an empty snapshot. Keep the
        // active card and foreground protection until the new track is ready.
        if (next.title.isEmpty() && next.artist.isEmpty()) {
            if (!buffering || track == null) {
                clear();
                return;
            }
            next = track;
        }
        int state = buffering ? PlaybackState.STATE_BUFFERING
                : next.playing ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED;
        boolean changed = track == null || !track.title.equals(next.title) || !track.artist.equals(next.artist);
        if (changed || duration != durationMs) {
            MediaMetadata.Builder data = new MediaMetadata.Builder()
                    .putString(MediaMetadata.METADATA_KEY_TITLE, next.title)
                    .putString(MediaMetadata.METADATA_KEY_ARTIST, next.artist);
            if (durationMs > 0) data.putLong(MediaMetadata.METADATA_KEY_DURATION, durationMs);
            session.setMetadata(data.build());
        }
        boolean playing = state == PlaybackState.STATE_PLAYING;
        boolean needsNotification = changed || playback != state;
        track = next;
        duration = durationMs;
        playback = state;
        long actions = PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE | PlaybackState.ACTION_PLAY_PAUSE
                | PlaybackState.ACTION_SKIP_TO_PREVIOUS | PlaybackState.ACTION_SKIP_TO_NEXT;
        if (durationMs > 0 && !buffering) actions |= PlaybackState.ACTION_SEEK_TO;
        session.setPlaybackState(new PlaybackState.Builder().setActions(actions)
                .setState(state, durationMs > 0 ? Math.min(positionMs, durationMs) : PlaybackState.PLAYBACK_POSITION_UNKNOWN,
                        playing ? 1f : 0f, SystemClock.elapsedRealtime()).build());
        if (!session.isActive()) session.setActive(true);

        if (state == PlaybackState.STATE_PAUSED && foreground) {
            stopForeground(false); // Keep the paused card, but do not hold foreground priority.
            foreground = false;
        }
        long now = SystemClock.elapsedRealtime();
        if (playing && !foreground && (needsNotification || now - lastPromotionAttempt >= 5_000)) {
            lastPromotionAttempt = now;
            Notification notification = notification();
            try {
                if (Build.VERSION.SDK_INT >= 29) {
                    startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
                } else {
                    startForeground(NOTIFICATION_ID, notification);
                }
                foreground = true;
                return;
            } catch (IllegalStateException | SecurityException e) {
                // An asynchronous restore can finish after the app was backgrounded.
                // Keep the media card usable even if Android disallows foreground promotion.
                Log.w(TAG, "Media foreground promotion unavailable: " + e.getClass().getSimpleName());
                needsNotification = true;
            }
        }
        if (needsNotification) notifications.notify(NOTIFICATION_ID, notification());
    }

    private void clear() {
        if (foreground) stopForeground(true);
        foreground = false;
        lastPromotionAttempt = -10_000;
        if (track == null) return;
        track = null;
        playback = PlaybackState.STATE_NONE;
        duration = 0;
        session.setActive(false);
        session.setPlaybackState(null);
        session.setMetadata(null);
        notifications.cancel(NOTIFICATION_ID);
    }

    private PendingIntent openApp() {
        Intent intent = new Intent(this, MainActivity.class).setAction(Intent.ACTION_MAIN)
                .addCategory(Intent.CATEGORY_LAUNCHER)
                .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        return PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE);
    }

    private Notification.Action action(int icon, int label, Command command) {
        Intent intent = new Intent(this, MediaPlaybackService.class).setAction(COMMAND_PREFIX + command);
        PendingIntent pending = PendingIntent.getService(this, 0, intent, PendingIntent.FLAG_IMMUTABLE);
        return new Notification.Action.Builder(icon, getString(label), pending).build();
    }

    @SuppressWarnings("deprecation")
    private Notification notification() {
        boolean playing = playback != PlaybackState.STATE_PAUSED;
        Notification.Builder builder = Build.VERSION.SDK_INT >= 26
                ? new Notification.Builder(this, CHANNEL) : new Notification.Builder(this);
        return builder.setSmallIcon(R.drawable.media_notification)
                .setCategory(Notification.CATEGORY_TRANSPORT).setVisibility(Notification.VISIBILITY_PUBLIC)
                .setShowWhen(false).setOnlyAlertOnce(true).setContentIntent(openApp())
                .setContentTitle(track.title).setContentText(track.artist).setOngoing(playing)
                .addAction(action(R.drawable.media_previous, R.string.media_previous, Command.PREVIOUS))
                .addAction(playing ? action(R.drawable.widget_pause, R.string.widget_pause, Command.PAUSE)
                        : action(R.drawable.widget_play, R.string.widget_play, Command.PLAY))
                .addAction(action(R.drawable.widget_next, R.string.widget_next, Command.NEXT))
                .setStyle(new Notification.MediaStyle().setMediaSession(session.getSessionToken())
                        .setShowActionsInCompactView(0, 1, 2)).build();
    }

    @Override public void onDestroy() {
        clear();
        controller = null;
        session.release();
        super.onDestroy();
    }
}
