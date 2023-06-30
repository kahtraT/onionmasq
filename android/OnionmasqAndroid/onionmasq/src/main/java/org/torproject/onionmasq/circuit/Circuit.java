package org.torproject.onionmasq.circuit;

import org.torproject.onionmasq.events.RelayDetails;

import java.util.ArrayList;
import java.util.List;

public class Circuit {
    private final ArrayList<RelayDetails> relayDetails;

    public Circuit(List<RelayDetails> relayDetails) {
        if (relayDetails != null) {
            this.relayDetails = new ArrayList<>(relayDetails);
        } else {
            this.relayDetails = new ArrayList<>();
        }
    }

    public ArrayList<RelayDetails> getRelayDetails() {
        return relayDetails;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof Circuit)) return false;

        Circuit circuit = (Circuit) o;

        return relayDetails.size() == circuit.relayDetails.size() &&
                relayDetails.containsAll(circuit.relayDetails);
    }

    @Override
    public int hashCode() {
        return relayDetails.hashCode();
    }
}
