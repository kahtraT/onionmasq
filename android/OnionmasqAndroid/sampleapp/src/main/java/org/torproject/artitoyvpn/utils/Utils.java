package org.torproject.artitoyvpn.utils;

import android.content.ClipData;
import android.content.Context;
import android.content.pm.PackageManager;
import android.os.Handler;
import android.os.Looper;

import androidx.annotation.NonNull;

import org.torproject.artitoyvpn.R;

import java.util.ArrayList;
import java.util.List;
import java.util.Timer;
import java.util.TimerTask;
import java.util.regex.Pattern;

public class Utils {
    public static Pattern ONION_V3 = Pattern.compile("^[a-z2-7]{56}[.]onion$");

    public static boolean isRunningOnMainThread() {
        return Looper.getMainLooper().getThread() == Thread.currentThread();
    }


    public static void runWithDelay(long delay, Runnable runnable) {
        new Timer().schedule(new TimerTask() {
            @Override
            public void run() {
                runnable.run();
            }
        }, delay);
    }

    public static boolean isMainThread() {
        return Looper.myLooper() != null && Looper.myLooper() == Looper.getMainLooper();
    }

    public static void runOnMain(final @NonNull Runnable runnable) {
        if (isMainThread()) runnable.run();
        else {
            new Handler(Looper.getMainLooper()).post(runnable);
        }
    }

    public static void writeTextToClipboard(@NonNull Context context, @NonNull String text) {
        android.content.ClipboardManager clipboard =
                (android.content.ClipboardManager) context.getSystemService(Context.CLIPBOARD_SERVICE);
        ClipData clip = ClipData.newPlainText(context.getString(R.string.app_name), text);
        clipboard.setPrimaryClip(clip);
    }

    public static boolean isOnionAddress(String address) {
        return ONION_V3.matcher(address).matches();
    }

    private static final List<String> TOR_POWERED_APP_PACKAGE_NAMES = List.of(
            "im.cwtch.flwtch",
            // briar
            "org.briarproject.briar.android",
            "org.briarproject.mailbox",
            // onionshare
            "org.onionshare.android",
            "org.onionshare.android.fdroid",
            "org.onionshare.android.nightly",
            // orbot
            "org.torproject.android",
            "org.torproject.android.nightly",
            // tor-browser
            "org.torproject.torbrowser",
            "org.torproject.torbrowser_alpha",
            "org.torproject.torbrowser_debug",
            "org.torproject.torbrowser_nightly",
            // tor services
            "org.torproject.torservices"
    );

    /**
     * Get application uids of tor-powered apps installed on the device.
     */
    public static long[] getTorPoweredApps(Context context) {
        PackageManager packageManager = context.getPackageManager();
        ArrayList<Long> uids = new ArrayList<>();
        for (String appPackage : TOR_POWERED_APP_PACKAGE_NAMES) {
            try {
                int uid = packageManager.getPackageUid(appPackage, 0);
                uids.add((long) uid);

            } catch (PackageManager.NameNotFoundException e) {
                // package not found, ignore
            }
        }
        long[] returnArray = new long[uids.size()];
        for (int i = 0; i < uids.size(); i++) {
            returnArray[i] = uids.get(i);
        }
        return returnArray;
    }
}
