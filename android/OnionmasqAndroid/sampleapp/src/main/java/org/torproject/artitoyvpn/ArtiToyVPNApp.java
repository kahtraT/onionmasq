package org.torproject.artitoyvpn;

import android.app.Application;
import android.content.Context;
import android.util.Log;

import org.torproject.artitoyvpn.vpn.VpnStatusObservable;
import org.torproject.onionmasq.OnionMasqJni;
import org.torproject.onionmasq.logging.LogObservable;
import org.torproject.onionmasq.OnionMasq;

import java.io.File;

public class ArtiToyVPNApp extends Application {

    VpnStatusObservable vpnStatusObservable;
    LogObservable logObservable;
    Context context;

    @Override
    public void onCreate() {
        super.onCreate();
        vpnStatusObservable = VpnStatusObservable.getInstance();
        logObservable = LogObservable.getInstance();
        OnionMasq.init(this);
        /*
        Uncomment this to enable pcap debugging.
        FIXME(eta): This should maybe be a feature flag, or a user-configurable setting?
        context = getApplicationContext();
        File file = new File(context.getExternalFilesDir(null), "out.pcap");
        OnionMasqJni.setPcapPath(file.getAbsolutePath());
         */
    }
}
