package org.torproject.artitoyvpn;

import android.app.Application;

import org.torproject.artitoyvpn.vpn.VpnStatusObservable;

public class ArtiToyVPNApp extends Application {

    VpnStatusObservable vpnStatusObservable;
    @Override
    public void onCreate() {
        super.onCreate();
        vpnStatusObservable = VpnStatusObservable.getInstance();
    }
}
