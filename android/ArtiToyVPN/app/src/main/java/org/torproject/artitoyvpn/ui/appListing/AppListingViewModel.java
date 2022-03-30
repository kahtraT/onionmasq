package org.torproject.artitoyvpn.ui.appListing;

import android.app.Application;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.graphics.drawable.Drawable;
import android.util.Pair;

import androidx.annotation.NonNull;
import androidx.lifecycle.AndroidViewModel;
import androidx.lifecycle.LiveData;
import androidx.lifecycle.MutableLiveData;

import org.torproject.artitoyvpn.utils.PreferenceHelper;

import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

/**
 * View model fom App list fragment. Used AndroidViewModel as context is required.
 */
public class AppListingViewModel extends AndroidViewModel {
    private final MutableLiveData<Pair<Boolean, List<DataItem>>> appList = new MutableLiveData<>();
    private final MutableLiveData<Integer> installedAppCount = new MutableLiveData<>();
    private final MutableLiveData<Integer> itemChanged = new MutableLiveData<>();
    private final MutableLiveData<Boolean> isLoading = new MutableLiveData<>();
    private final MutableLiveData<Boolean> isAllAppsSelected = new MutableLiveData<>();
    private PreferenceHelper preferenceHelper;

    public AppListingViewModel(@NonNull Application application) {
        super(application);
        preferenceHelper = new PreferenceHelper(application);
        isLoading.setValue(true);
        //Dirty way to multi-thread!! but, until we finalise something..
        //the app loading is a heavy process if there are lots of apps(my phone has 400+ apps, including all system apps).
        new Thread(() -> {
            List<DataItem> list = new ArrayList<>();
            PackageManager pm = getApplication().getPackageManager();
            List<ApplicationInfo> appInfos = pm.getInstalledApplications(PackageManager.GET_META_DATA);
            Set<String> selectedApps = preferenceHelper.getSelectedApps();
            boolean isAllAppsSelected = true;

            for (int i = 0; i < appInfos.size(); i++) {
                String appName = (String) pm.getApplicationLabel(appInfos.get(i));
                Drawable appIcon = appInfos.get(i).loadIcon(pm);
                int appUID = appInfos.get(i).uid;
                String packageName = appInfos.get(i).packageName;
                boolean isAppSelected = selectedApps.contains(packageName);
                list.add(DataItem.createAppItem(appName, appIcon,appUID, packageName ,isAppSelected));

                //if one of the app installed is not selected, we mark all app selected checkbox false.
                if (!isAppSelected){
                    isAllAppsSelected = false;
                }
            }
            installedAppCount.postValue(appInfos.size());
            isLoading.postValue(false);
            Collections.sort(list);
            appList.postValue(new Pair<>(isAllAppsSelected, list));
        }).start();
    }

    public LiveData<Pair<Boolean, List<DataItem>>> getList() {
        return appList;
    }

    public LiveData<Integer> getItemChanged() {
        return itemChanged;
    }

    public LiveData<Boolean> isLoading() {
        return isLoading;
    }

    public LiveData<Integer> getAppCount() {
        return installedAppCount;
    }

    public void rowClicked(int pos, boolean checked) {
        appList.getValue().second.get(pos).isSelected = checked;
        itemChanged.setValue(pos);
        saveUserSelection();
    }

    public void selectAllRowClicked(boolean checked) {
        List<DataItem> allApps = appList.getValue().second;
        for (int i = 0; i < allApps.size(); i++) {
            allApps.get(i).isSelected = checked;
        }
        appList.setValue(new Pair<>(checked, allApps));
        saveUserSelection();
    }


    private void saveUserSelection() {
        List<DataItem> allApps = appList.getValue().second;
        HashSet<String> allAppsSet = new HashSet<>();
        for (int i = 0; i < allApps.size(); i++) {
            if (allApps.get(i).packageName != null && allApps.get(i).isSelected) {
                allAppsSet.add(allApps.get(i).packageName);
            }
        }
        preferenceHelper.setSelectedApps(allAppsSet);
    }


}


