package org.torproject.artitoyvpn;

import android.app.Application;
import org.torproject.artitoyvpn.vpn.VpnStatusObservable;
import org.torproject.onionmasq.OnionMasq;
import org.torproject.onionmasq.logging.LogObservable;
import org.torproject.onionmasq.utils.OnionmasqHelper;

public class ArtiToyVPNApp extends Application {

    VpnStatusObservable vpnStatusObservable;
    LogObservable logObservable;

    @Override
    public void onCreate() {
        super.onCreate();
        vpnStatusObservable = VpnStatusObservable.getInstance();
        logObservable = LogObservable.getInstance();
        OnionmasqHelper.init(this);
        OnionMasq.init();
    }
}
