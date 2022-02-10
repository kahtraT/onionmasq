package org.torproject.artitoyvpn.utils;

import android.os.Looper;

import java.util.Timer;
import java.util.TimerTask;

public class Utils {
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
}
