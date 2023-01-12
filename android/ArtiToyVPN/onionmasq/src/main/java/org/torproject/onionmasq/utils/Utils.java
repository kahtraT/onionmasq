package org.torproject.onionmasq.utils;

import android.content.ClipData;
import android.content.Context;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;

import androidx.annotation.NonNull;

import org.torproject.onionmasq.BuildConfig;

import java.text.SimpleDateFormat;
import java.util.Locale;
import java.util.Timer;
import java.util.TimerTask;

public class Utils {
    private static final String TAG = "ARTY_VPN";


    public static String getFormattedDate(long timestamp, Locale locale) {
        SimpleDateFormat sdf = new SimpleDateFormat("hh:mm:ss:SSS", locale);
        return sdf.format(timestamp);
    }

    public static void logD(String message) {
        logD(TAG, message);
    }

    public static void logD(String tag, String message) {
        if (BuildConfig.DEBUG) {
            Log.d(tag, message);
        }
    }

}
