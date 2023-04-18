package org.torproject.artitoyvpn.ui.home;

import android.content.Context;

import androidx.lifecycle.LiveData;
import androidx.lifecycle.MutableLiveData;
import androidx.lifecycle.ViewModel;

import org.torproject.artitoyvpn.R;
import org.torproject.artitoyvpn.vpn.VpnStatusObservable;
import org.torproject.onionmasq.OnionmasqEvent;

public class HomeViewModel extends ViewModel {

    final MutableLiveData<String> stateText;
    final MutableLiveData<String> buttonText;
    final MutableLiveData<String> progressText;
    final MutableLiveData<Boolean> isButtonEnabled;

    public HomeViewModel() {
        super();
        stateText = new MutableLiveData<>();
        buttonText = new MutableLiveData<>();
        progressText = new MutableLiveData<>();
        isButtonEnabled = new MutableLiveData<>();
    }

    public LiveData<String> getText() {
        return stateText;
    }

    public LiveData<String> getButtonText() {
        return buttonText;
    }

    public LiveData<Boolean> isButtonEnabled() {
        return isButtonEnabled;
    }

    public LiveData<String> getProgressText() {
        return progressText;
    }

    public void update(OnionmasqEvent onionmasqEvent, Context context) {
        if (onionmasqEvent.bootstrapStatus != null) {
            progressText.postValue(onionmasqEvent.bootstrapStatus);
        }
        else {
            progressText.postValue(context.getString(R.string.bootstrap_at, (onionmasqEvent.bootstrapPercent + "%")));
        }
    }

    public void update(VpnStatusObservable.Status status, Context context) {
        switch (status) {
            case STARTING:
                stateText.postValue(context.getString(R.string.state_description_starting));
                buttonText.postValue(context.getString(R.string.stop));
                isButtonEnabled.postValue(false);
                break;
            case RUNNING:
                stateText.postValue(context.getString(R.string.state_description_running));
                buttonText.postValue(context.getString(R.string.stop));
                isButtonEnabled.postValue(true);
                progressText.postValue(null);
                break;
            case STOPPING:
                stateText.postValue(context.getString(R.string.state_description_stopping));
                buttonText.postValue(context.getString(R.string.stop));
                isButtonEnabled.postValue(false);
                progressText.postValue(null);
                break;
            case STOPPED:
                stateText.postValue(context.getString(R.string.state_description_off));
                buttonText.postValue(context.getString(R.string.start));
                isButtonEnabled.postValue(true);
                progressText.postValue(null);
                break;
            case ERROR:
                stateText.postValue(context.getString(R.string.state_description_error));
                buttonText.postValue(context.getString(R.string.start));
                isButtonEnabled.postValue(true);
                progressText.postValue(null);
                break;
        }
    }
}