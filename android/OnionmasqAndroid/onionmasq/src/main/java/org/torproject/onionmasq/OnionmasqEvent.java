package org.torproject.onionmasq;

import com.google.gson.FieldNamingPolicy;
import com.google.gson.Gson;
import com.google.gson.GsonBuilder;

public class OnionmasqEvent {
    public int bootstrapPercent = 0;
    public String boostrapStatus;
    public boolean isReadyForTraffic = false;
    public String blockageKind;
    public String errorMsg;

    @Override
    public String toString() {
        return new Gson().toJson(this);
    }

    public static OnionmasqEvent fromJson(String json) {
        GsonBuilder builder = new GsonBuilder();
        return builder.setFieldNamingPolicy(FieldNamingPolicy.LOWER_CASE_WITH_UNDERSCORES).create().fromJson(json, OnionmasqEvent.class);
    }
}
