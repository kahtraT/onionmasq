OnionMasq provides exactly three (3) low-level network security properties.
These properties form the foundation of the high-level properties that we will
communicate to users, via our VPN threat model
(https://gitlab.torproject.org/tpo/applications/vpn/-/issues/1).

Yes, there really are only three (3) properties. Isn't it amazing how many
meetings we had before we realized this? Here they are:

[[_TOC_]]

We must test these properties early, as any violations of them by
the Android (and iOS) APIs will inherently result in violations to the
higher-level threat model.

The theory-of-change for this effort is that while we cannot fix platform
issues that we discover here, we **can** affect change in platforms by
publicly pointing out the shortcomings of their APIs, through the combined PR
efforts of the VPN industry.

## Network Bypass Safety

**Definition**: Apps MUST NOT be able to bypass VPN when it is enabled, even
if it is not connected yet, or if the network is temporarily disconnected. The
VPN industry calls this property a "Kill Switch", "Always On", or "On Demand".

**Provided By**: On Android, this is in APIv29 (android 10). (XXX: Link to
Android Docs)

### Known Risk Areas

1. Pre-VPN bootup activity
   - During bootup, some devices may not enforce the "Always On"/"On Demand"
     property
2. System Activity
    - "Always On"/"On Demand" may exempt certain system/platform services. iOS/MacOS
      recently placed their system services under control of Network
      Extensions in MacOS 10.15/iOS 12. Not sure for Android.
3. Platform API Activity
    - Can calls to various platfom services bypass "Always On"?
4. Exotic networking
    - Multipath TCP: https://blog.disconnect.me/ios-vpn-leak-advisory/

## Network App Isolation

**Definition**: All network activity of each Tor-routed app MUST be isolated
from other apps, on its own circuit. Specific apps MAY bypass Tor entirely, if
the user chooses to allow this.

**Provided By**: XXX: dgoulet/cyberta/eta/ahf: describe how app-id's are passed
in to OnionMasq from Android APIs (also link docs)

### Known Risk Areas

1. Android Intents
   - Android Intents might allow apps to launch each other in ways that
     allow them to make connections on behalf of eachother, with identifiers
2. DNS Requests
   - Do DNS requests and system API requests get APP id information in Android
     VPN APIs?
   - Does our DNS cookie workaround help here? ISTR it does...
3. System activity
   - Platform services activity may get UID 0, and is mixed together
4. Platform API Activity
   - Can apps call Google Play APIs to cause UID 0 activity?


## Network API Safety

**Definition**: Apps MUST NOT be able to determine the device IP address, MAC
address, IMSI, phone number, or other device identifiers via unpermissioned
platform APIs.

**Provided By**: This property is provided by testing and community feedback.
We ask our community to find 0day here, and we publish it.

### Known Risk Areas

1. WebRTC IP address transmission
   - WebRTC handshakes might enumerate all interface addresses and provide
     them in the ICE handshake
2. STUN IP addresss transmission
   - NAT tunneling APIs may have similar properties
3. Push notifications
   - Push notification registration may allow connect-backs to the device IP
     address, which may reveal it to the app
4. mDNSResponder hacks
   - Registration of the device on the local network may allow weird things
     like determing MAC address, and cloud print service connect-backs.
5. Twitter bag of 0day
   - Twitter is rumored to have a bag of 0day for determining the device phone
     number and other device identifiers. Probably Facebook/WhatsApp and
     TikTok too...
