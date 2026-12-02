package tw.lijiabao.defendtaipei.zombie;

import android.app.ActivityManager;
import android.app.GameManager;
import android.app.GameState;
import android.content.ClipData;
import android.content.Intent;
import android.media.AudioManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Debug;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.Looper;
import android.os.PerformanceHintManager;
import android.os.PowerManager;
import android.os.SystemClock;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.os.VibratorManager;
import android.util.Log;
import android.view.Display;
import android.view.Surface;
import android.view.View;
import android.view.WindowManager;

import androidx.core.content.FileProvider;

import com.google.androidgamesdk.GameActivity;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.Collections;

/** GameActivity lifecycle and local platform diagnostics; gameplay remains in Rust. */
public class MainActivity extends GameActivity {
    private static final long SNAPSHOT_INTERVAL_MS = 2_000;
    // Compatible with the conservative Android game Thermal API guidance.
    // Do not poll more often when a listener or lifecycle event fires.
    private static final long HEAVY_SAMPLE_INTERVAL_MS = 10_000;
    private static final long MAX_REPORT_BYTES = 4_194_304;
    private static final String REPORT_NAME = "perf-report.json";
    // 60 fps fallback before the Rust pacing policy publishes a target rate.
    private static final long DEFAULT_HINT_TARGET_NS = 16_666_667L;
    private static final long MAX_HINT_DURATION_NS = 1_000_000_000L;

    static {
        System.loadLibrary("defend_taipei_zombie_android");
    }

    private static native void nativePublishDeviceSnapshot(String json);
    private static native int nativeRequestedFrameRate();
    private static native int nativeTakeHapticRequest();
    private static native void nativeClearHapticRequest();
    private static native boolean nativeTakeReportShareRequest();
    private static native void nativeReportShareResult(int result);
    private static native int nativeFrameThreadTid();
    private static native long nativeTakeFrameWorkNs();

    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private HandlerThread diagnosticsThread;
    private Handler diagnosticsHandler;
    private PowerManager powerManager;
    private ActivityManager activityManager;
    private AudioManager audioManager;
    private Vibrator vibrator;
    private volatile Boolean hasVibrator;
    private volatile long hapticIssuedCount;
    private volatile Integer hapticLastDurationMs;
    private volatile boolean resumed;
    private volatile boolean focused;
    private volatile boolean destroyed;
    private volatile Integer thermalStatus;
    private volatile float appliedRefreshHint;
    private PerformanceHintManager hintManager;
    private PerformanceHintManager.Session hintSession;
    private GameManager gameManager;
    private volatile boolean adpfSupported;
    private volatile boolean hintSessionActive;
    private volatile long hintTargetNs;
    private volatile long hintLastActualNs;
    private volatile float appliedFrameRateLock;
    private volatile String gameModeLabel = "unsupported";
    private boolean hintCreateFailed;
    private boolean hintReportFailureLogged;
    private boolean thermalListenerRegistered;
    // The following samples belong to the diagnostics worker only.
    private long lastHeavySampleMs = -HEAVY_SAMPLE_INTERVAL_MS;
    private Long pssKb;
    private Float thermalHeadroom;

    private final PowerManager.OnThermalStatusChangedListener thermalListener = status -> {
        thermalStatus = validThermalStatus(status);
        publishSoon(false);
    };

    // Short touch pulses must not wait for the two-second diagnostics poll.
    // One tiny JNI atomic/mutex read per foreground UI frame; no background loop.
    private final Runnable hapticPump = new Runnable() {
        @Override
        public void run() {
            if (destroyed || !resumed || !focused) {
                nativeClearHapticRequest();
                return;
            }
            int duration = nativeTakeHapticRequest();
            if (duration > 0 && duration <= 50) {
                try {
                    if (vibrator != null && Boolean.TRUE.equals(hasVibrator)) {
                        vibrator.vibrate(VibrationEffect.createOneShot(duration, VibrationEffect.DEFAULT_AMPLITUDE));
                        hapticIssuedCount++;
                        hapticLastDurationMs = duration;
                        Log.i("DTHAPTIC", "status=issued duration_ms=" + duration);
                    } else {
                        Log.i("DTHAPTIC", "status=unavailable");
                    }
                } catch (RuntimeException unavailable) {
                    Log.i("DTHAPTIC", "status=unavailable reason=" + unavailable.getClass().getSimpleName());
                }
            }
            getWindow().getDecorView().postOnAnimation(this);
        }
    };

    private void syncHapticPump() {
        View view = getWindow().getDecorView();
        view.removeCallbacks(hapticPump);
        if (!destroyed && resumed && focused) {
            view.postOnAnimation(hapticPump);
        } else {
            nativeClearHapticRequest();
            if (vibrator != null) {
                try {
                    vibrator.cancel();
                } catch (RuntimeException ignored) {
                    // Unsupported vendor haptics cannot block pause or teardown.
                }
            }
        }
    }

    // ADPF: the session belongs to the Rust main-schedule thread (its real Linux
    // tid), so the platform can size CPU capacity for the thread that produces
    // frames. The pump reports measured main-schedule work, never vsync waits.
    private final Runnable hintPump = new Runnable() {
        @Override
        public void run() {
            if (destroyed || !resumed) {
                closeHintSession();
                return;
            }
            if (!adpfSupported || hintManager == null) {
                return;
            }
            int targetFps = nativeRequestedFrameRate();
            long targetNs = targetFps > 0 ? 1_000_000_000L / targetFps : DEFAULT_HINT_TARGET_NS;
            if (hintSession == null) {
                if (hintCreateFailed) {
                    return;
                }
                int tid = nativeFrameThreadTid();
                if (tid <= 0) {
                    // The Rust main schedule has not finished a frame yet.
                    getWindow().getDecorView().postOnAnimation(this);
                    return;
                }
                try {
                    hintSession = hintManager.createHintSession(new int[]{tid}, targetNs);
                    hintTargetNs = targetNs;
                    hintSessionActive = hintSession != null;
                    hintCreateFailed = hintSession == null;
                    Log.i("DTADPF", "session=" + (hintSession != null ? "created" : "unavailable")
                            + " tid=" + tid + " target_ns=" + targetNs);
                } catch (RuntimeException unavailable) {
                    hintSession = null;
                    hintSessionActive = false;
                    hintCreateFailed = true;
                    Log.i("DTADPF", "session=unavailable reason="
                            + unavailable.getClass().getSimpleName());
                }
                if (hintSession == null) {
                    return;
                }
            }
            if (Math.abs(targetNs - hintTargetNs) > 1_000_000L) {
                try {
                    hintSession.updateTargetWorkDuration(targetNs);
                    hintTargetNs = targetNs;
                } catch (RuntimeException unavailable) {
                    Log.i("DTADPF", "target=unavailable reason="
                            + unavailable.getClass().getSimpleName());
                }
            }
            long actualNs = nativeTakeFrameWorkNs();
            if (actualNs > 0) {
                try {
                    hintSession.reportActualWorkDuration(Math.min(actualNs, MAX_HINT_DURATION_NS));
                    hintLastActualNs = actualNs;
                    hintReportFailureLogged = false;
                } catch (RuntimeException unavailable) {
                    if (!hintReportFailureLogged) {
                        hintReportFailureLogged = true;
                        Log.i("DTADPF", "report=unavailable reason="
                                + unavailable.getClass().getSimpleName());
                    }
                }
            }
            getWindow().getDecorView().postOnAnimation(this);
        }
    };

    private void syncHintPump() {
        View view = getWindow().getDecorView();
        view.removeCallbacks(hintPump);
        if (!destroyed && resumed) {
            hintCreateFailed = false;
            view.postOnAnimation(hintPump);
        } else {
            closeHintSession();
        }
    }

    private void closeHintSession() {
        PerformanceHintManager.Session session = hintSession;
        hintSession = null;
        hintSessionActive = false;
        if (session != null) {
            try {
                session.close();
            } catch (RuntimeException ignored) {
                // Vendor session teardown must not block pause or teardown.
            }
        }
    }

    // Game State API (API 33). `setGameState` takes a GameState, not a mode:
    // it tells the platform whether the game is actively playing or idle, so
    // Game Mode/thermal interventions get the right context.
    private void applyGameState(boolean playing) {
        if (gameManager == null || Build.VERSION.SDK_INT < 33) {
            return;
        }
        try {
            int mode = playing ? GameState.MODE_GAMEPLAY_INTERRUPTIBLE : GameState.MODE_NONE;
            gameManager.setGameState(new GameState(false, mode));
        } catch (RuntimeException unavailable) {
            Log.i("DTGAMEMODE", "state=unavailable reason=" + unavailable.getClass().getSimpleName());
        }
    }

    private void refreshGameMode() {
        if (gameManager == null) {
            gameModeLabel = "unsupported";
            return;
        }
        try {
            int mode = gameManager.getGameMode();
            if (mode == GameManager.GAME_MODE_PERFORMANCE) {
                gameModeLabel = "performance";
            } else if (mode == GameManager.GAME_MODE_BATTERY) {
                gameModeLabel = "battery";
            } else if (mode == GameManager.GAME_MODE_STANDARD) {
                gameModeLabel = "standard";
            } else {
                gameModeLabel = "unsupported";
            }
        } catch (RuntimeException unavailable) {
            gameModeLabel = "unsupported";
        }
    }

    private final Runnable monitor = new Runnable() {
        @Override
        public void run() {
            if (destroyed || !resumed) {
                return;
            }
            publishDeviceSnapshot(true);
            mainHandler.post(() -> {
                if (destroyed) {
                    return;
                }
                applyRefreshPreference(resumed && focused ? nativeRequestedFrameRate() : 0);
                if (resumed && focused && nativeTakeReportShareRequest()) {
                    openReportChooser();
                }
            });
            if (!destroyed && resumed) {
                diagnosticsHandler.postDelayed(this, SNAPSHOT_INTERVAL_MS);
            }
        }
    };

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        powerManager = getSystemService(PowerManager.class);
        activityManager = getSystemService(ActivityManager.class);
        audioManager = getSystemService(AudioManager.class);
        hintManager = getSystemService(PerformanceHintManager.class);
        adpfSupported = hintManager != null;
        gameManager = getSystemService(GameManager.class);
        try {
            VibratorManager manager = getSystemService(VibratorManager.class);
            vibrator = manager == null ? null : manager.getDefaultVibrator();
            hasVibrator = vibrator != null && vibrator.hasVibrator();
        } catch (RuntimeException unavailable) {
            hasVibrator = null;
        }
        diagnosticsThread = new HandlerThread("DefendTaipeiZombie-device");
        diagnosticsThread.start();
        diagnosticsHandler = new Handler(diagnosticsThread.getLooper());
        if (powerManager != null) {
            try {
                thermalStatus = validThermalStatus(powerManager.getCurrentThermalStatus());
                powerManager.addThermalStatusListener(getMainExecutor(), thermalListener);
                thermalListenerRegistered = true;
            } catch (RuntimeException unavailable) {
                thermalStatus = null;
                Log.i("DTDEVICE", "thermal_listener=unavailable");
            }
        }
        publishSoon(false);
    }

    @Override
    protected void onResume() {
        super.onResume();
        resumed = true;
        syncHapticPump();
        applyGameState(true);
        syncHintPump();
        if (diagnosticsHandler != null) {
            diagnosticsHandler.removeCallbacks(monitor);
            diagnosticsHandler.post(monitor);
        }
    }

    @Override
    protected void onPause() {
        resumed = false;
        syncHapticPump();
        applyGameState(false);
        syncHintPump();
        if (diagnosticsHandler != null) {
            diagnosticsHandler.removeCallbacks(monitor);
        }
        publishSoon(false);
        applyRefreshPreference(0);
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        destroyed = true;
        resumed = false;
        syncHapticPump();
        closeHintSession();
        if (thermalListenerRegistered && powerManager != null) {
            try {
                powerManager.removeThermalStatusListener(thermalListener);
            } catch (RuntimeException ignored) {
                Log.i("DTDEVICE", "thermal_listener_cleanup=unavailable");
            }
        }
        if (diagnosticsHandler != null) {
            diagnosticsHandler.removeCallbacksAndMessages(null);
        }
        mainHandler.removeCallbacksAndMessages(null);
        if (diagnosticsThread != null) {
            diagnosticsThread.quitSafely();
        }
        super.onDestroy();
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        focused = hasFocus;
        syncHapticPump();
        publishSoon(false);
        if (hasFocus) {
            hideSystemUi();
        }
    }

    private void publishSoon(boolean allowHeavySamples) {
        if (!destroyed && diagnosticsHandler != null) {
            diagnosticsHandler.post(() -> publishDeviceSnapshot(allowHeavySamples));
        }
    }

    private static Integer validThermalStatus(int value) {
        return value >= PowerManager.THERMAL_STATUS_NONE
                && value <= PowerManager.THERMAL_STATUS_SHUTDOWN ? value : null;
    }

    private static String label(String value) {
        if (value == null) {
            return "";
        }
        StringBuilder result = new StringBuilder();
        value.codePoints().limit(96).filter(point -> !Character.isISOControl(point))
                .forEach(result::appendCodePoint);
        return result.toString();
    }

    private static void put(JSONObject data, String key, Object value) throws JSONException {
        data.put(key, value == null ? JSONObject.NULL : value);
    }

    private void sampleHeavyValues(long now) {
        if (now - lastHeavySampleMs < HEAVY_SAMPLE_INTERVAL_MS) {
            return;
        }
        // Set the deadline before API calls so failure does not cause a hot retry loop.
        lastHeavySampleMs = now;
        pssKb = null;
        thermalHeadroom = null;
        try {
            long value = Debug.getPss();
            if (value > 0) {
                pssKb = value;
            }
        } catch (RuntimeException ignored) {
            // Unknown process PSS is not zero memory use.
        }
        if (powerManager != null) {
            try {
                float value = powerManager.getThermalHeadroom(0);
                if (Float.isFinite(value) && value >= 0) {
                    thermalHeadroom = value;
                }
            } catch (RuntimeException ignored) {
                // Unsupported thermal headroom is JSON null, never a fake temperature.
            }
        }
    }

    private void publishDeviceSnapshot(boolean allowHeavySamples) {
        if (destroyed) {
            return;
        }
        long now = SystemClock.elapsedRealtime();
        if (allowHeavySamples && resumed) {
            sampleHeavyValues(now);
        }
        try {
            JSONObject data = new JSONObject();
            data.put("schema_version", 1);
            data.put("platform", "android");
            data.put("manufacturer", label(Build.MANUFACTURER));
            data.put("model", label(Build.MODEL));
            // Build.DEVICE is the product codename, not a unique device identifier.
            data.put("device", label(Build.DEVICE));
            String socMfg = label(Build.SOC_MANUFACTURER);
            String socModel = label(Build.SOC_MODEL);
            data.put("soc_manufacturer", socMfg);
            data.put("soc_model", socModel);
            String socUpper = (socMfg + " " + socModel).toUpperCase(java.util.Locale.ROOT);
            boolean npuLikely = socUpper.contains("QTI")
                    || socUpper.contains("QUALCOMM")
                    || socUpper.contains("SM8550")
                    || socUpper.contains("SM8650")
                    || socUpper.contains("SM8750")
                    || socUpper.contains("QCS")
                    || socUpper.contains("MEDIATEK")
                    || socUpper.contains("MT69")
                    || socUpper.contains("TENSOR");
            data.put("npu_htp_likely", npuLikely);
            data.put("sdk_int", Build.VERSION.SDK_INT);
            data.put("sampled_at_elapsed_ms", now);
            data.put("foreground", resumed && focused);
            put(data, "has_vibrator", hasVibrator);
            data.put("haptic_issued_count", hapticIssuedCount);
            put(data, "haptic_last_duration_ms", hapticLastDurationMs);
            put(data, "thermal_status", thermalStatus);
            put(data, "thermal_headroom", thermalHeadroom);
            Long heavyAge = lastHeavySampleMs < 0 ? null : now - lastHeavySampleMs;
            put(data, "thermal_headroom_age_ms", heavyAge);
            put(data, "process_pss_kb", pssKb);
            put(data, "process_pss_age_ms", heavyAge);
            if (powerManager != null) {
                try {
                    data.put("power_save", powerManager.isPowerSaveMode());
                } catch (RuntimeException ignored) {
                    put(data, "power_save", null);
                }
                try {
                    // Status callbacks can be absent on some implementations.
                    thermalStatus = validThermalStatus(powerManager.getCurrentThermalStatus());
                } catch (RuntimeException ignored) {
                    // Do not re-stamp an old cached status as a fresh reading.
                    thermalStatus = null;
                }
                put(data, "thermal_status", thermalStatus);
            }
            if (activityManager != null) {
                try {
                    ActivityManager.MemoryInfo memory = new ActivityManager.MemoryInfo();
                    activityManager.getMemoryInfo(memory);
                    data.put("total_memory_bytes", memory.totalMem);
                    data.put("available_memory_bytes", memory.availMem);
                    data.put("low_memory", memory.lowMemory);
                    data.put("low_ram", activityManager.isLowRamDevice());
                } catch (RuntimeException ignored) {
                    // Omitted optional values decode as unknown.
                }
            }
            Display display = getDisplay();
            ArrayList<Float> rates = sameResolutionRates(display);
            JSONArray supported = new JSONArray();
            for (float rate : rates) {
                supported.put(rate);
            }
            data.put("supported_refresh_hz", supported);
            if (display != null) {
                float actual = display.getRefreshRate();
                if (Float.isFinite(actual) && actual > 0) {
                    data.put("current_refresh_hz", actual);
                }
            }
            data.put("requested_frame_rate", nativeRequestedFrameRate());
            put(data, "applied_refresh_hint_hz", appliedRefreshHint > 0 ? appliedRefreshHint : null);
            data.put("adpf_supported", adpfSupported);
            data.put("adpf_session_active", hintSessionActive);
            put(data, "adpf_target_ns", hintTargetNs > 0 ? hintTargetNs : null);
            put(data, "adpf_last_actual_ns", hintLastActualNs > 0 ? hintLastActualNs : null);
            put(data, "frame_rate_lock_hz", appliedFrameRateLock > 0 ? appliedFrameRateLock : null);
            refreshGameMode();
            data.put("game_mode", gameModeLabel);
            if (audioManager != null) {
                try {
                    data.put("media_volume", audioManager.getStreamVolume(AudioManager.STREAM_MUSIC));
                    data.put("media_max_volume", audioManager.getStreamMaxVolume(AudioManager.STREAM_MUSIC));
                    data.put("media_muted", audioManager.isStreamMute(AudioManager.STREAM_MUSIC));
                } catch (RuntimeException ignored) {
                    // OS volume readback is diagnostic only; never change the user's volume.
                }
            }
            nativePublishDeviceSnapshot(data.toString());
        } catch (JSONException | RuntimeException error) {
            // Broken vendor diagnostics must not take down the game or flood logcat.
            Log.i("DTDEVICE", "snapshot=unavailable reason=" + error.getClass().getSimpleName());
        }
    }

    private static ArrayList<Float> sameResolutionRates(Display display) {
        ArrayList<Float> rates = new ArrayList<>();
        if (display == null) {
            return rates;
        }
        Display.Mode current = display.getMode();
        for (Display.Mode mode : display.getSupportedModes()) {
            if (mode.getPhysicalWidth() != current.getPhysicalWidth()
                    || mode.getPhysicalHeight() != current.getPhysicalHeight()) {
                continue;
            }
            float rate = mode.getRefreshRate();
            if (!Float.isFinite(rate) || rate <= 0 || rate > 1000) {
                continue;
            }
            boolean duplicate = false;
            for (float existing : rates) {
                if (Math.abs(existing - rate) < 0.1f) {
                    duplicate = true;
                    break;
                }
            }
            if (!duplicate && rates.size() < 64) {
                rates.add(rate);
            }
        }
        Collections.sort(rates);
        return rates;
    }

    /** Select a supported same-resolution rate. Prefer the lowest exact multiple
     * of the desired app cadence, then the closest higher rate, then the maximum.
     * This is only an OS preference; Rust owns app pacing and actual diagnostics.
     */
    private void applyRefreshPreference(int desiredFps) {
        try {
            float chosen = 0;
            if (desiredFps > 0) {
                ArrayList<Float> rates = sameResolutionRates(getDisplay());
                for (float rate : rates) {
                    float multiple = rate / desiredFps;
                    if (rate + 0.5f >= desiredFps
                            && Math.abs(multiple - Math.round(multiple)) < 0.015f) {
                        chosen = rate;
                        break;
                    }
                }
                if (chosen == 0) {
                    for (float rate : rates) {
                        chosen = rate;
                        if (rate + 0.5f >= desiredFps) {
                            break;
                        }
                    }
                }
            }
            WindowManager.LayoutParams params = getWindow().getAttributes();
            if (Math.abs(params.preferredRefreshRate - chosen) > 0.1f) {
                // Do not request a mode ID or resolution change. All Android
                // versions we support accept this measured supported refresh.
                params.preferredRefreshRate = chosen;
                getWindow().setAttributes(params);
            }
            appliedRefreshHint = chosen;
            applyFrameRateLock(desiredFps);
        } catch (RuntimeException unavailable) {
            appliedRefreshHint = 0;
            appliedFrameRateLock = 0;
        }
    }

    /** Lock presentation cadence to the app's own frame-rate target. This is
     * separate from the display-mode preference above: Surface#setFrameRate
     * tells SurfaceFlinger how to present frames on variable-refresh displays,
     * the other half of "60 fps but jittery" that ADPF does not cover. */
    private void applyFrameRateLock(int desiredFps) {
        Surface surface = activitySurface();
        if (surface == null) {
            return;
        }
        try {
            if (desiredFps > 0) {
                if (Math.abs(appliedFrameRateLock - desiredFps) <= 0.1f) {
                    return;
                }
                surface.setFrameRate(desiredFps, Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE);
                appliedFrameRateLock = desiredFps;
            } else if (appliedFrameRateLock != 0) {
                surface.clearFrameRate();
                appliedFrameRateLock = 0;
            }
        } catch (RuntimeException unsupported) {
            appliedFrameRateLock = 0;
        }
    }

    private Surface activitySurface() {
        try {
            if (mSurfaceView != null) {
                Surface surface = mSurfaceView.getHolder().getSurface();
                if (surface != null && surface.isValid()) {
                    return surface;
                }
            }
        } catch (RuntimeException ignored) {
            // The surface may not exist yet during early lifecycle callbacks.
        }
        return null;
    }

    private void openReportChooser() {
        if (destroyed || !resumed || !focused) {
            nativeReportShareResult(4);
            return;
        }
        File report = new File(getFilesDir(), REPORT_NAME);
        if (!report.isFile() || report.length() <= 0 || report.length() > MAX_REPORT_BYTES) {
            nativeReportShareResult(3);
            return;
        }
        try {
            // Restrict FileProvider to a report-only cache directory, never the
            // save/settings directory. The snapshot is stable while being shared.
            File directory = new File(getCacheDir(), "performance_reports");
            Files.createDirectories(directory.toPath());
            // Each chooser gets its own immutable snapshot. A later export does
            // not replace a file that another chosen app is still reading.
            File shared = File.createTempFile("perf-report-", ".json", directory);
            Files.copy(report.toPath(), shared.toPath(), StandardCopyOption.REPLACE_EXISTING);
            Uri uri = FileProvider.getUriForFile(this, getPackageName() + ".performance_reports", shared);
            Intent send = new Intent(Intent.ACTION_SEND);
            send.setType("application/json");
            send.putExtra(Intent.EXTRA_STREAM, uri);
            send.setClipData(ClipData.newRawUri("Defend Taipei: Zombie performance report", uri));
            send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            startActivity(Intent.createChooser(send, "分享效能報告 / Share performance report"));
            // A chooser was opened; this is deliberately not a "sent" result.
            nativeReportShareResult(2);
            Log.i("DTDEVICE", "report_share=chooser_opened uri=" + uri + " grant_read=1");
        } catch (IOException | RuntimeException failed) {
            nativeReportShareResult(5);
            Log.i("DTDEVICE", "report_share=failed reason=" + failed.getClass().getSimpleName());
        }
    }

    private void hideSystemUi() {
        View decorView = getWindow().getDecorView();
        decorView.setSystemUiVisibility(
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                        | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                        | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                        | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                        | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                        | View.SYSTEM_UI_FLAG_FULLSCREEN
        );
    }
}
