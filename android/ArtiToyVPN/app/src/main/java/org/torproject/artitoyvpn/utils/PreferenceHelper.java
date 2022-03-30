package org.torproject.artitoyvpn.utils;

import android.content.Context;
import android.content.SharedPreferences;

import java.util.HashSet;
import java.util.Set;

public class PreferenceHelper {
    private final String preferenceName = "ArtyToyVPNPRref";
    private final String selectedAppSetName = "selectedAppSet";
    SharedPreferences sharedPreferences;

    /**
     * @param applicationContext Application context is expected, avoid activity context if possible.
     */
    public PreferenceHelper(Context applicationContext) {
        sharedPreferences = applicationContext.getSharedPreferences(preferenceName, Context.MODE_PRIVATE);
    }

    public Set<String> getSelectedApps() {
        return sharedPreferences.getStringSet(selectedAppSetName, new HashSet<>());
    }

    //apply is important, otherwise this may freeze the main thread for few millis.
    public void setSelectedApps(Set<String> selectedApps) {
        sharedPreferences.edit().putStringSet(selectedAppSetName, selectedApps).apply();
    }
}
