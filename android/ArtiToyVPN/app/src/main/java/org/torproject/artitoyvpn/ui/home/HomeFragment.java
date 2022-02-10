package org.torproject.artitoyvpn.ui.home;

import android.os.Bundle;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.TextView;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.fragment.app.Fragment;
import androidx.lifecycle.Observer;
import androidx.lifecycle.ViewModelProvider;

import org.torproject.artitoyvpn.R;
import org.torproject.artitoyvpn.databinding.FragmentHomeBinding;
import org.torproject.artitoyvpn.utils.Utils;
import org.torproject.artitoyvpn.vpn.VpnStatusObservable;
import org.torproject.artitoyvpn.vpn.VpnStatusObservable.Status;

import java.util.Timer;
import java.util.TimerTask;

public class HomeFragment extends Fragment {

    private HomeViewModel homeViewModel;
    private FragmentHomeBinding binding;

    public View onCreateView(@NonNull LayoutInflater inflater,
                             ViewGroup container, Bundle savedInstanceState) {
        homeViewModel =
                new ViewModelProvider(this).get(HomeViewModel.class);

        binding = FragmentHomeBinding.inflate(inflater, container, false);
        View root = binding.getRoot();

        final TextView textView = binding.textVpnState;
        homeViewModel.getText().observe(getViewLifecycleOwner(), s -> textView.setText(s));

        final Button vpnButton = binding.buttonMain;
        VpnStatusObservable.getStatus().observe(getViewLifecycleOwner(), status -> homeViewModel.update(status, getContext()));
        homeViewModel.getButtonText().observe(getViewLifecycleOwner(), text -> vpnButton.setText(text));
        homeViewModel.isButtonEnabled().observe(getViewLifecycleOwner(), enabled -> vpnButton.setEnabled(enabled));

        vpnButton.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View view) {
                // TODO: start/stop VPN here
                Status status = VpnStatusObservable.getStatus().getValue();
                if (status == Status.RUNNING) {
                    VpnStatusObservable.update(Status.STOPPING);
                    Utils.runWithDelay(1000, () -> VpnStatusObservable.update(Status.STOPPED));
                } else if (status == Status.STOPPED) {
                    VpnStatusObservable.update(Status.STARTING);
                    Utils.runWithDelay(1000, () -> VpnStatusObservable.update(Status.RUNNING));
                }
            }
        });
        return root;
    }

    @Override
    public void onViewCreated(@NonNull View view, @Nullable Bundle savedInstanceState) {
        super.onViewCreated(view, savedInstanceState);
        homeViewModel.stateText.setValue(getContext().getString(R.string.state_description_off));
        homeViewModel.buttonText.setValue(getContext().getString(R.string.start));
    }

    @Override
    public void onDestroyView() {
        super.onDestroyView();
        binding = null;
    }
}