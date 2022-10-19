package org.torproject;

public class OnionMasq {
    public static native int runProxy(int filedescriptor, String interfaceName, String cacheDir, String dataDir);
    public static native int initLogging();

    static {
        System.loadLibrary("onionmasq_mobile");
    }
}
