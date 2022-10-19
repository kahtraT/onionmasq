package org.torproject;

import android.os.Build;

import androidx.annotation.WorkerThread;

import org.torproject.artitoyvpn.utils.OnionmasqHelper;

public class OnionMasq {
    @WorkerThread
    public static native int runProxy(int filedescriptor, String interfaceName, String cacheDir, String dataDir);
    public static native int init();

    /**
     * Returns an apps UID from a packets IP source and destination address.
     * This method doesn't block, i.e. no reverse name service lookup is performed.
     * IPv4 address byte array must be 4 bytes long and IPv6 byte array must be 16 bytes long
     * @param rawSourceAddress: the raw IP source address in network byte order (the highest order byte of the address is in rawSourceAddress[0]).
     * @param sourcePort: the source IP's port
     * @param rawDestinationAddress: the raw IP destination address in network byte order
     * @param destinationPort: the destination IP's port
     * @return an app's UID or -1 if no UID could be found
     */
    @SuppressWarnings("unused")
    public static int getConnectionOwnerUid(int protocol, byte[] rawSourceAddress, int sourcePort, byte[] rawDestinationAddress, int destinationPort) {
        return OnionmasqHelper.getConnectionOwnerUid(protocol, rawSourceAddress, sourcePort, rawDestinationAddress, destinationPort);
    }

    @SuppressWarnings("unused")
    public static int getAndroidAPI() {
        return Build.VERSION.SDK_INT;
    }

    static {
        System.loadLibrary("onionmasq_mobile");
    }
}
