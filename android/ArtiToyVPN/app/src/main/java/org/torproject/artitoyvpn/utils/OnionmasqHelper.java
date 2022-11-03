package org.torproject.artitoyvpn.utils;

import android.annotation.TargetApi;
import android.content.Context;
import android.net.ConnectivityManager;
import android.os.Build;

import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.UnknownHostException;

public class OnionmasqHelper {

    private static OnionmasqHelper instance;
    private final ConnectivityManager connectivityManager;

    public static OnionmasqHelper getInstance() throws IllegalStateException {
        if (instance == null) {
            throw new IllegalStateException("OnionmasqHelper is not initialized");
        }
        return instance;
    }

    public static void init(Context context) {
        if (instance == null) {
            instance = new OnionmasqHelper((ConnectivityManager) context.getSystemService(Context.CONNECTIVITY_SERVICE));
        }
    }

    private OnionmasqHelper(ConnectivityManager connectivityManager) {
        this.connectivityManager = connectivityManager;
    }


    @TargetApi(Build.VERSION_CODES.Q)
    public static int getConnectionOwnerUid(int protocol, byte[] rawSourceAddress, int sourcePort, byte[] rawDestinationAddress, int destinationPort) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            try {
                InetSocketAddress sourceSocketAddress = new InetSocketAddress(InetAddress.getByAddress(rawSourceAddress), sourcePort);
                InetSocketAddress destinationSocketAddress = new InetSocketAddress(InetAddress.getByAddress(rawDestinationAddress), destinationPort);
                return getInstance().connectivityManager.getConnectionOwnerUid(protocol, sourceSocketAddress, destinationSocketAddress);
            } catch (UnknownHostException | IllegalStateException e) {
                e.printStackTrace();
            }
        }

        return -1; // Process.INVALID_UID
    }
}
