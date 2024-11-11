package org.torproject.artitoyvpn.ui.home;

import static androidx.test.core.app.ApplicationProvider.getApplicationContext;
import static androidx.test.espresso.Espresso.onView;
import static androidx.test.espresso.action.ViewActions.click;
import static androidx.test.espresso.assertion.ViewAssertions.matches;
import static androidx.test.espresso.matcher.ViewMatchers.isDisplayed;
import static androidx.test.espresso.matcher.ViewMatchers.withId;
import static androidx.test.espresso.matcher.ViewMatchers.withText;
import static androidx.test.platform.app.InstrumentationRegistry.getInstrumentation;
import static org.torproject.artitoyvpn.utils.CustomInteractions.tryResolve;

import android.Manifest;
import android.net.VpnService;

import androidx.test.ext.junit.rules.ActivityScenarioRule;
import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.filters.LargeTest;
import androidx.test.rule.GrantPermissionRule;
import androidx.test.uiautomator.UiDevice;
import androidx.test.uiautomator.UiObject;
import androidx.test.uiautomator.UiObjectNotFoundException;
import androidx.test.uiautomator.UiSelector;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.torproject.artitoyvpn.MainActivity;
import org.torproject.artitoyvpn.R;

@RunWith(AndroidJUnit4.class)
@LargeTest
public class HomeFragmentTest {

    @Rule
    public ActivityScenarioRule<MainActivity> rule =
            new ActivityScenarioRule<>(MainActivity.class);

    @Rule
    public GrantPermissionRule notificationRule = GrantPermissionRule.grant(Manifest.permission.POST_NOTIFICATIONS);

    public UiDevice device;
    @Before
    public void setup() {
        device =  UiDevice.getInstance(getInstrumentation());
    }


    @Test
    public void test01ExperimentalDialog() {

        onView(withId(R.id.button_main)).check(matches(isDisplayed()));
        onView(withId(R.id.text_vpn_state)).check(matches(withText(getInstrumentation().getTargetContext().getString(R.string.state_description_off))));

        boolean hasVPNPermission = VpnService.prepare(getApplicationContext()) == null;
        onView(withId(R.id.button_main)).perform(click());
        handlePermissions(hasVPNPermission);

        onView(withId(R.id.text_vpn_state)).check(matches(withText(getInstrumentation().getTargetContext().getString(R.string.state_description_starting))));
        tryResolve(
                onView(withId(R.id.text_vpn_state)),
                matches(withText(R.string.state_description_running)),
                120
        );

    }


    private void handlePermissions(boolean hasVPNPermission) {

        if (!hasVPNPermission) {
            // handle VPN permission dialog
            UiObject okButton = device.findObject(new UiSelector().packageName("com.android.vpndialogs").resourceId("android:id/button1"));
            okButton.waitForExists(30000);
            try {
                okButton.click();
            } catch (UiObjectNotFoundException e) {
                e.printStackTrace();
            }
            device.waitForWindowUpdate("com.android.vpndialogs", 1000);
        }
    }
}