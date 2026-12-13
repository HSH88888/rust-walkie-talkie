package com.hsh.walkie;

import android.app.NativeActivity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.view.WindowManager;

import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.net.HttpURLConnection;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.NetworkInterface;
import java.net.URL;
import java.util.Collections;
import java.util.List;

/**
 * The whole Java side: NativeActivity plus a polling helper thread.
 *
 * All UI drawing, audio and networking live in Rust (libwalkie.so).  Java only
 * does the few things that need the framework: the RECORD_AUDIO permission, the
 * vibrator, the clipboard, opening a URL, and two HTTPS GETs (room.txt and the
 * public IP).  Rust asks for those through nativePollAction() and hands results
 * back through nativeSetIps()/nativeSetRoom(), so no JNIEnv work is needed on
 * the native side.
 */
public class MainActivity extends NativeActivity {
    static {
        // NativeActivity's own C++ loader dlopen()s libwalkie.so without
        // registering it with ART's ClassLoader, so the native methods below
        // would throw UnsatisfiedLinkError on the first onCreate() call.
        // Loading it here binds them before any Java code runs.
        System.loadLibrary("walkie");
    }

    private static final String ROOM_URL =
            "https://raw.githubusercontent.com/HSH88888/rust-walkie-talkie/main/room.txt";
    private static final String IP_URL = "https://api.ipify.org";
    private static final String GITHUB_EDIT =
            "https://github.com/HSH88888/rust-walkie-talkie/edit/main/room.txt";
    private static final int PORT = 7788;

    private volatile int publicIp;
    private volatile boolean alive = true;
    private long lastRefresh;

    static native int nativePollAction();
    static native void nativeSetIps(int localIp, int publicIp);
    static native void nativeSetRoom(int host, int port, int ok);
    static native void nativeMic(int granted);

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        askMic();
        Thread poll = new Thread(new Runnable() {
            public void run() { pollLoop(); }
        }, "walkie-java");
        poll.setDaemon(true);
        poll.start();
        Thread fetch = new Thread(new Runnable() {
            public void run() { refreshAll(); }
        }, "walkie-net");
        fetch.setDaemon(true);
        fetch.start();
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (checkSelfPermission("android.permission.RECORD_AUDIO")
                == PackageManager.PERMISSION_GRANTED) {
            nativeMic(1);
        }
    }

    @Override
    protected void onDestroy() {
        alive = false;
        super.onDestroy();
    }

    private void pollLoop() {
        while (alive) {
            int action;
            try {
                action = nativePollAction();
            } catch (Throwable t) {
                action = 0;
            }
            switch (action) {
                case 1: copyAddress(); break;
                case 2: openUrl(GITHUB_EDIT); break;
                case 3: refreshAll(); break;
                case 4: buzz(); break;
                case 5: askMic(); break;
                default: break;
            }
            if (System.currentTimeMillis() - lastRefresh > 60000L) {
                refreshAll();
            }
            try {
                Thread.sleep(120);
            } catch (InterruptedException e) {
                return;
            }
        }
    }

    private void askMic() {
        if (checkSelfPermission("android.permission.RECORD_AUDIO")
                != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[]{"android.permission.RECORD_AUDIO"}, 7);
        } else {
            nativeMic(1);
        }
    }

    @Override
    public void onRequestPermissionsResult(int code, String[] perms, int[] granted) {
        boolean ok = granted.length > 0 && granted[0] == PackageManager.PERMISSION_GRANTED;
        nativeMic(ok ? 1 : 0);
    }

    private void copyAddress() {
        String text = ipText(publicIp) + ":" + PORT;
        try {
            ClipboardManager cm = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
            cm.setPrimaryClip(ClipData.newPlainText("walkie", text));
        } catch (Throwable t) {
            // clipboard unavailable (rare on some OEM builds): ignore
        }
    }

    private void buzz() {
        try {
            Vibrator v = (Vibrator) getSystemService(Context.VIBRATOR_SERVICE);
            if (v == null || !v.hasVibrator()) {
                return;
            }
            long[] pattern = new long[]{0, 350, 160, 350, 160, 500};
            if (Build.VERSION.SDK_INT >= 26) {
                v.vibrate(VibrationEffect.createWaveform(pattern, -1));
            } else {
                v.vibrate(pattern, -1);
            }
        } catch (Throwable t) {
            // vibration is a nicety; never let it kill the app
        }
    }

    private void openUrl(String url) {
        try {
            Intent i = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            startActivity(i);
        } catch (Throwable t) {
            // no browser installed
        }
    }

    private void refreshAll() {
        lastRefresh = System.currentTimeMillis();
        nativeSetIps(localIp(), fetchPublicIp());
        String room = httpGet(ROOM_URL);
        if (room == null) {
            nativeSetRoom(0, 0, 0);
            return;
        }
        String line = null;
        for (String raw : room.split("\n")) {
            int hash = raw.indexOf('#');
            String s = (hash >= 0 ? raw.substring(0, hash) : raw).trim();
            if (s.length() > 0) {
                line = s;
                break;
            }
        }
        if (line == null) {
            nativeSetRoom(0, 0, 1);
            return;
        }
        int colon = line.lastIndexOf(':');
        if (colon <= 0) {
            nativeSetRoom(0, 0, 1);
            return;
        }
        int host = parseIp(line.substring(0, colon).trim());
        int port = -1;
        try {
            port = Integer.parseInt(line.substring(colon + 1).trim());
        } catch (NumberFormatException e) {
            port = -1;
        }
        if (host == 0 || port <= 0) {
            nativeSetRoom(0, 0, 1);
        } else {
            nativeSetRoom(host, port, 1);
        }
    }

    private int fetchPublicIp() {
        String body = httpGet(IP_URL);
        return body == null ? 0 : parseIp(body.trim());
    }

    private String httpGet(String url) {
        HttpURLConnection c = null;
        try {
            c = (HttpURLConnection) new URL(url).openConnection();
            c.setConnectTimeout(5000);
            c.setReadTimeout(5000);
            c.setRequestProperty("Cache-Control", "no-cache");
            int code = c.getResponseCode();
            if (code != 200) {
                return null;
            }
            BufferedReader r = new BufferedReader(new InputStreamReader(c.getInputStream(), "UTF-8"));
            StringBuilder sb = new StringBuilder();
            String line;
            while ((line = r.readLine()) != null) {
                sb.append(line).append('\n');
            }
            r.close();
            return sb.toString();
        } catch (Throwable t) {
            return null;
        } finally {
            if (c != null) {
                c.disconnect();
            }
        }
    }

    private int localIp() {
        try {
            List<NetworkInterface> ifaces =
                    Collections.list(NetworkInterface.getNetworkInterfaces());
            for (NetworkInterface ni : ifaces) {
                if (!ni.isUp() || ni.isLoopback()) {
                    continue;
                }
                for (InetAddress a : Collections.list(ni.getInetAddresses())) {
                    if (a instanceof Inet4Address && !a.isLoopbackAddress()
                            && !a.isLinkLocalAddress()) {
                        return pack(a.getAddress());
                    }
                }
            }
        } catch (Throwable t) {
            // fall through
        }
        return 0;
    }

    private static int pack(byte[] raw) {
        if (raw == null || raw.length != 4) {
            return 0;
        }
        return ((raw[0] & 0xff) << 24) | ((raw[1] & 0xff) << 16)
                | ((raw[2] & 0xff) << 8) | (raw[3] & 0xff);
    }

    private static int parseIp(String text) {
        if (text == null) {
            return 0;
        }
        String[] parts = text.trim().split("\\.");
        if (parts.length != 4) {
            return 0;
        }
        int out = 0;
        for (String p : parts) {
            int v;
            try {
                v = Integer.parseInt(p.trim());
            } catch (NumberFormatException e) {
                return 0;
            }
            if (v < 0 || v > 255) {
                return 0;
            }
            out = (out << 8) | v;
        }
        return out;
    }

    private static String ipText(int v) {
        return ((v >>> 24) & 0xff) + "." + ((v >>> 16) & 0xff) + "."
                + ((v >>> 8) & 0xff) + "." + (v & 0xff);
    }
}
