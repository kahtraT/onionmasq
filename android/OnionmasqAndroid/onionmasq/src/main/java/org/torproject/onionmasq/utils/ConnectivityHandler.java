package org.torproject.onionmasq.utils;

import android.content.Context;
import android.net.ConnectivityManager;
import android.net.ConnectivityManager.NetworkCallback;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;

import androidx.annotation.NonNull;

import org.torproject.onionmasq.OnionMasqJni;
import org.torproject.onionmasq.errors.ProxyStoppedException;
import org.torproject.onionmasq.logging.LogObservable;

public class ConnectivityHandler {

    ConnectivityManager connectivityManager;
    Context context;

    private final NetworkCallback networkCallback = new NetworkCallback() {
        @Override
        public void onAvailable(@NonNull Network network) {
            super.onAvailable(network);
            LogObservable.getInstance().addLog("Internet connectivity available.");
            try {
                OnionMasqJni.setInternetConnectivity(true);
            } catch (ProxyStoppedException e) {
                e.printStackTrace();
            }
        }

        @Override
        public void onLost(@NonNull Network network) {
            super.onLost(network);
            LogObservable.getInstance().addLog("Internet connectivity lost.");
            try {
                OnionMasqJni.setInternetConnectivity(false);
            } catch (ProxyStoppedException e) {
                e.printStackTrace();
            }
        }
    };

    // It is recommended to pass an application context since this handler is likely to be a long-living
    // component
    public ConnectivityHandler(Context context) {
        connectivityManager = (ConnectivityManager) context.getApplicationContext().getSystemService(Context.CONNECTIVITY_SERVICE);
    }

    public void register() {
        NetworkRequest networkRequest = new NetworkRequest.Builder()
                .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
                .addTransportType(NetworkCapabilities.TRANSPORT_CELLULAR)
                .addTransportType(NetworkCapabilities.TRANSPORT_ETHERNET)
                .addTransportType(NetworkCapabilities.TRANSPORT_BLUETOOTH)
                .build();
        connectivityManager.requestNetwork(networkRequest, networkCallback);
    }

    public void unregister() {
        connectivityManager.unregisterNetworkCallback(networkCallback);
    }

}
