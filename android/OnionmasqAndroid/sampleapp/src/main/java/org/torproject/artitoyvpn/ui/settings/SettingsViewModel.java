package org.torproject.artitoyvpn.ui.settings;

import android.app.Application;
import android.text.TextUtils;
import android.widget.Toast;

import androidx.lifecycle.AndroidViewModel;

import org.torproject.artitoyvpn.R;
import org.torproject.artitoyvpn.utils.PreferenceHelper;
import org.torproject.onionmasq.OnionMasq;
import org.torproject.onionmasq.errors.CountryCodeException;
import org.torproject.onionmasq.logging.LogObservable;

public class SettingsViewModel extends AndroidViewModel {

    private final PreferenceHelper preferenceHelper;
    private String turnServerHost = null;
    private long turnServerPort;
    private String turnServerAuth;


    public SettingsViewModel(Application application) {
        super(application);
        preferenceHelper = new PreferenceHelper(application);
        this.turnServerHost = preferenceHelper.getExitNodeCountry();
        this.turnServerPort = preferenceHelper.getTurnServerPort();
        this.turnServerAuth = preferenceHelper.getTurnServerAuth();
    }

    public String getBridgeLines() {
        return preferenceHelper.getBridgeLines();
    }

    public void onBridgeLinesChanged(String lines) {
        if (lines.isBlank()) {
            preferenceHelper.setBridgeLines(null);
        } else {
            preferenceHelper.setBridgeLines(lines);
        }
    }

    public int getExitNodeCountryPos() {
        String cc = preferenceHelper.getExitNodeCountry();
        String[] countries = getApplication().getResources().getStringArray(R.array.countries);
        for (int i = 0; i < countries.length; i++) {
            if (countries[i].equals(cc)) {
                return i;
            }
        }
        return 0;
    }

    public
    void onCountryCodeSelected(int pos) {
        String[] countries = getApplication().getResources().getStringArray(R.array.countries);
        String country = countries[pos];
        if (country.equals("(any)")) {
            country = null;
        }
        try {
            OnionMasq.setCountryCode(country);
            preferenceHelper.setExitNodeCountry(country);
        } catch (CountryCodeException e) {
            throw new RuntimeException(e);
        }
    }

    public void resetCountryCode() {
        Toast.makeText(getApplication(), "Unsetting country.", Toast.LENGTH_SHORT).show();
        try {
            OnionMasq.setCountryCode(null);
            preferenceHelper.setExitNodeCountry(null);
        } catch (CountryCodeException e) {
            throw new RuntimeException(e);
        }
    }

    public String getTurnServer() {
        return turnServerHost + turnServerPort;
    }

    public void onTurnServerChanged(String turnServer) {
        if (TextUtils.isEmpty(turnServer)) {
            turnServerPort = 0;
            turnServerHost = null;
        } else {
            String[] params = turnServer.split(":");
            if (params.length != 2) {
                LogObservable.getInstance().addLog("Turn server config "+ turnServer + " has wrong formatting and is ignored. Expected <host:port>");
                return;
            }

            try {
                turnServerPort = Long.parseLong(params[1]);
                turnServerHost = params[0];
            } catch (NumberFormatException nfe) {
                nfe.printStackTrace();
                return;
            }
        }

        preferenceHelper.setTurnServerHost(turnServerHost);
        preferenceHelper.setTurnServerPort(turnServerPort);
        OnionMasq.setTurnServerConfig(turnServerHost, turnServerPort, turnServerAuth);
    }

    public String getTurnServerAuth() {
        return turnServerAuth;
    }

    public void onTurnServerAuthChanged(String sharedSecret) {
        turnServerAuth = sharedSecret;
        preferenceHelper.setTurnServerAuth(turnServerAuth);
        if (TextUtils.isEmpty(turnServerHost) || turnServerPort == 0) {
            return;
        }
        OnionMasq.setTurnServerConfig(turnServerHost, turnServerPort, turnServerAuth);
    }
}