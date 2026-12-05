package dev.itszain.picoplay;

import android.app.NativeActivity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ServiceInfo;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;

public class PicoMediaService extends Service {
    private static final String CHANNEL_ID = "picoplay_playback";
    private static final int NOTIF_ID = 1001;

    public static final String ACTION_SYNC = "dev.itszain.picoplay.SYNC";
    public static final String ACTION_PLAY = "dev.itszain.picoplay.PLAY";
    public static final String ACTION_PAUSE = "dev.itszain.picoplay.PAUSE";
    public static final String ACTION_TOGGLE = "dev.itszain.picoplay.TOGGLE";
    public static final String ACTION_NEXT = "dev.itszain.picoplay.NEXT";
    public static final String ACTION_PREV = "dev.itszain.picoplay.PREV";
    public static final String ACTION_STOP = "dev.itszain.picoplay.STOP";

    private static final int CMD_PLAY = 1;
    private static final int CMD_PAUSE = 2;
    private static final int CMD_TOGGLE = 3;
    private static final int CMD_NEXT = 4;
    private static final int CMD_PREV = 5;
    private static final int CMD_STOP = 6;

    static {
        try {
            System.loadLibrary("picoplay");
        } catch (Throwable ignored) {
        }
    }

    public static native void nativeOnMediaAction(int action);

    private MediaSession mediaSession;
    private PowerManager.WakeLock wakeLock;
    private AudioManager audioManager;
    private AudioFocusRequest focusRequest;
    private boolean noisyRegistered = false;
    private boolean isForeground = false;

    private String curTitle = "PicoPlay";
    private String curSubtitle = "";
    private boolean curPlaying = false;
    private long curDurationMs = 0L;
    private long curPositionMs = 0L;

    private final BroadcastReceiver noisyReceiver = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            if (AudioManager.ACTION_AUDIO_BECOMING_NOISY.equals(intent.getAction()) && curPlaying) {
                dispatchNative(CMD_PAUSE);
            }
        }
    };

    private final AudioManager.OnAudioFocusChangeListener focusListener = focusChange -> {
        if (focusChange == AudioManager.AUDIOFOCUS_LOSS
                || focusChange == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) {
            if (curPlaying) {
                dispatchNative(CMD_PAUSE);
            }
        }
    };

    public static void syncPlayback(
            Context ctx,
            String title,
            String subtitle,
            boolean isPlaying,
            long durationMs,
            long positionMs) {
        if (ctx == null) return;
        Context app = ctx.getApplicationContext();
        Intent intent = new Intent(app, PicoMediaService.class);
        intent.setAction(ACTION_SYNC);
        intent.putExtra("title", title != null ? title : "PicoPlay");
        intent.putExtra("subtitle", subtitle != null ? subtitle : "");
        intent.putExtra("playing", isPlaying);
        intent.putExtra("duration", durationMs);
        intent.putExtra("position", positionMs);
        try {
            if (isPlaying && Build.VERSION.SDK_INT >= 26) {
                app.startForegroundService(intent);
            } else {
                app.startService(intent);
            }
        } catch (Throwable ignored) {
        }
    }

    public static void stopService(Context ctx) {
        if (ctx == null) return;
        try {
            Context app = ctx.getApplicationContext();
            Intent intent = new Intent(app, PicoMediaService.class);
            intent.setAction(ACTION_STOP);
            app.startService(intent);
        } catch (Throwable ignored) {
        }
    }

    private static void dispatchNative(int cmd) {
        try {
            nativeOnMediaAction(cmd);
        } catch (Throwable ignored) {
        }
    }

    @Override
    public void onCreate() {
        super.onCreate();
        createChannel();

        audioManager = (AudioManager) getSystemService(Context.AUDIO_SERVICE);
        PowerManager pm = (PowerManager) getSystemService(Context.POWER_SERVICE);
        if (pm != null) {
            wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "picoplay:bg_audio");
            wakeLock.setReferenceCounted(false);
        }

        mediaSession = new MediaSession(this, "PicoPlay");
        mediaSession.setCallback(new MediaSession.Callback() {
            @Override
            public void onPlay() {
                dispatchNative(CMD_PLAY);
            }

            @Override
            public void onPause() {
                dispatchNative(CMD_PAUSE);
            }

            @Override
            public void onSkipToNext() {
                dispatchNative(CMD_NEXT);
            }

            @Override
            public void onSkipToPrevious() {
                dispatchNative(CMD_PREV);
            }

            @Override
            public void onStop() {
                dispatchNative(CMD_STOP);
                shutdownSelf();
            }
        });
        mediaSession.setActive(true);
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent == null) {
            return START_NOT_STICKY;
        }
        String action = intent.getAction();
        if (action == null) {
            return START_NOT_STICKY;
        }

        switch (action) {
            case ACTION_SYNC:
                curTitle = intent.getStringExtra("title");
                if (curTitle == null || curTitle.isEmpty()) curTitle = "PicoPlay";
                curSubtitle = intent.getStringExtra("subtitle");
                if (curSubtitle == null) curSubtitle = "";
                curPlaying = intent.getBooleanExtra("playing", false);
                curDurationMs = intent.getLongExtra("duration", 0L);
                curPositionMs = intent.getLongExtra("position", 0L);
                applyPlaybackState();
                return START_STICKY;

            case ACTION_PLAY:
                dispatchNative(CMD_PLAY);
                return START_STICKY;

            case ACTION_PAUSE:
                dispatchNative(CMD_PAUSE);
                return START_STICKY;

            case ACTION_TOGGLE:
                dispatchNative(CMD_TOGGLE);
                return START_STICKY;

            case ACTION_NEXT:
                dispatchNative(CMD_NEXT);
                return START_STICKY;

            case ACTION_PREV:
                dispatchNative(CMD_PREV);
                return START_STICKY;

            case ACTION_STOP:
                dispatchNative(CMD_STOP);
                shutdownSelf();
                return START_NOT_STICKY;

            default:
                return START_NOT_STICKY;
        }
    }

    private void applyPlaybackState() {
        updateWakeLock(curPlaying);
        updateAudioFocus(curPlaying);
        updateNoisyReceiver(curPlaying);
        updateMediaSession();

        Notification notif = buildNotification();
        if (curPlaying || !isForeground) {
            try {
                if (Build.VERSION.SDK_INT >= 29) {
                    startForeground(
                            NOTIF_ID,
                            notif,
                            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
                } else {
                    startForeground(NOTIF_ID, notif);
                }
                isForeground = true;
            } catch (Throwable ignored) {
                NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
                if (nm != null) nm.notify(NOTIF_ID, notif);
            }
        } else {
            // Keep notification visible with Play/Next/Prev/Close controls when paused
            if (Build.VERSION.SDK_INT >= 24) {
                stopForeground(STOP_FOREGROUND_DETACH);
            } else {
                stopForeground(false);
            }
            isForeground = false;
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm != null) nm.notify(NOTIF_ID, notif);
        }
    }

    private void updateMediaSession() {
        if (mediaSession == null) return;
        MediaMetadata.Builder meta = new MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, curTitle)
                .putString(MediaMetadata.METADATA_KEY_ARTIST, curSubtitle);
        if (curDurationMs > 0) {
            meta.putLong(MediaMetadata.METADATA_KEY_DURATION, curDurationMs);
        }
        mediaSession.setMetadata(meta.build());

        long actions = PlaybackState.ACTION_PLAY
                | PlaybackState.ACTION_PAUSE
                | PlaybackState.ACTION_PLAY_PAUSE
                | PlaybackState.ACTION_SKIP_TO_NEXT
                | PlaybackState.ACTION_SKIP_TO_PREVIOUS
                | PlaybackState.ACTION_STOP;
        int state = curPlaying ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED;
        PlaybackState pb = new PlaybackState.Builder()
                .setActions(actions)
                .setState(state, Math.max(0L, curPositionMs), curPlaying ? 1.0f : 0.0f)
                .build();
        mediaSession.setPlaybackState(pb);
        mediaSession.setActive(true);
    }

    private Notification buildNotification() {
        int piFlags = PendingIntent.FLAG_UPDATE_CURRENT;
        if (Build.VERSION.SDK_INT >= 23) {
            piFlags |= PendingIntent.FLAG_IMMUTABLE;
        }

        Intent openIntent = new Intent(this, NativeActivity.class);
        openIntent.setFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        PendingIntent contentPi = PendingIntent.getActivity(this, 0, openIntent, piFlags);

        PendingIntent prevPi = serviceActionPi(ACTION_PREV, 1, piFlags);
        PendingIntent togglePi = serviceActionPi(ACTION_TOGGLE, 2, piFlags);
        PendingIntent nextPi = serviceActionPi(ACTION_NEXT, 3, piFlags);
        PendingIntent stopPi = serviceActionPi(ACTION_STOP, 4, piFlags);

        int playPauseIcon = curPlaying
                ? android.R.drawable.ic_media_pause
                : android.R.drawable.ic_media_play;
        String playPauseLabel = curPlaying ? "Pause" : "Play";

        Notification.MediaStyle style = new Notification.MediaStyle()
                .setShowActionsInCompactView(0, 1, 2);
        if (mediaSession != null) {
            style.setMediaSession(mediaSession.getSessionToken());
        }

        Notification.Builder builder = (Build.VERSION.SDK_INT >= 26)
                ? new Notification.Builder(this, CHANNEL_ID)
                : new Notification.Builder(this);

        builder.setSmallIcon(android.R.drawable.ic_media_play)
                .setContentTitle(curTitle)
                .setContentText(curSubtitle)
                .setContentIntent(contentPi)
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .setOngoing(curPlaying)
                .setOnlyAlertOnce(true)
                .setShowWhen(false)
                .addAction(new Notification.Action.Builder(
                        android.R.drawable.ic_media_previous, "Previous", prevPi).build())
                .addAction(new Notification.Action.Builder(
                        playPauseIcon, playPauseLabel, togglePi).build())
                .addAction(new Notification.Action.Builder(
                        android.R.drawable.ic_media_next, "Next", nextPi).build())
                .addAction(new Notification.Action.Builder(
                        android.R.drawable.ic_menu_close_clear_cancel, "Stop", stopPi).build())
                .setStyle(style);

        return builder.build();
    }

    private PendingIntent serviceActionPi(String action, int reqCode, int flags) {
        Intent i = new Intent(this, PicoMediaService.class);
        i.setAction(action);
        return PendingIntent.getService(this, reqCode, i, flags);
    }

    private void createChannel() {
        if (Build.VERSION.SDK_INT >= 26) {
            NotificationChannel ch = new NotificationChannel(
                    CHANNEL_ID,
                    "Music Playback",
                    NotificationManager.IMPORTANCE_LOW);
            ch.setDescription("Background audio playback controls");
            ch.setShowBadge(false);
            ch.setLockscreenVisibility(Notification.VISIBILITY_PUBLIC);
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm != null) {
                nm.createNotificationChannel(ch);
            }
        }
    }

    private void updateWakeLock(boolean acquire) {
        if (wakeLock == null) return;
        try {
            if (acquire && !wakeLock.isHeld()) {
                wakeLock.acquire();
            } else if (!acquire && wakeLock.isHeld()) {
                wakeLock.release();
            }
        } catch (Throwable ignored) {
        }
    }

    private void updateAudioFocus(boolean request) {
        if (audioManager == null) return;
        try {
            if (Build.VERSION.SDK_INT >= 26) {
                if (request) {
                    if (focusRequest == null) {
                        AudioAttributes attrs = new AudioAttributes.Builder()
                                .setUsage(AudioAttributes.USAGE_MEDIA)
                                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                                .build();
                        focusRequest = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                                .setAudioAttributes(attrs)
                                .setOnAudioFocusChangeListener(focusListener)
                                .build();
                    }
                    audioManager.requestAudioFocus(focusRequest);
                } else if (focusRequest != null) {
                    audioManager.abandonAudioFocusRequest(focusRequest);
                }
            }
        } catch (Throwable ignored) {
        }
    }

    private void updateNoisyReceiver(boolean register) {
        try {
            if (register && !noisyRegistered) {
                IntentFilter f = new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY);
                if (Build.VERSION.SDK_INT >= 33) {
                    registerReceiver(noisyReceiver, f, Context.RECEIVER_NOT_EXPORTED);
                } else {
                    registerReceiver(noisyReceiver, f);
                }
                noisyRegistered = true;
            } else if (!register && noisyRegistered) {
                unregisterReceiver(noisyReceiver);
                noisyRegistered = false;
            }
        } catch (Throwable ignored) {
        }
    }

    private void shutdownSelf() {
        curPlaying = false;
        updateWakeLock(false);
        updateAudioFocus(false);
        updateNoisyReceiver(false);
        if (Build.VERSION.SDK_INT >= 24) {
            stopForeground(STOP_FOREGROUND_REMOVE);
        } else {
            stopForeground(true);
        }
        isForeground = false;
        NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
        if (nm != null) nm.cancel(NOTIF_ID);
        stopSelf();
    }

    @Override
    public void onDestroy() {
        updateWakeLock(false);
        updateAudioFocus(false);
        updateNoisyReceiver(false);
        if (mediaSession != null) {
            mediaSession.setActive(false);
            mediaSession.release();
            mediaSession = null;
        }
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
