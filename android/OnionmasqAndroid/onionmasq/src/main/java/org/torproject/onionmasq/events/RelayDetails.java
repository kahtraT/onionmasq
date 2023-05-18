package org.torproject.onionmasq.events;

import androidx.annotation.Nullable;

import java.util.List;

/**
 * Information about a relay inside a connection's circuit.
 */
public class RelayDetails {
    /**
     * The RSA identity of the relay, if it has one.
     */
    @Nullable
    public String rsa_identity;
    /**
     * The Ed25519 identity of the relay, if it has one.
     */
    @Nullable
    public String ed_identity;
    /**
     * A list of IP address:port combinations this relay is reachable at.
     */
    public List<String> addresses;
}
