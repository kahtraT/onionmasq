#!/usr/bin/env bash

unshare --mount --mount-proc --fork bash <<:
set -euo pipefail

echo -n "mounting /tmp ... "
mount -t tmpfs none /tmp
echo "ok"

echo -n "creating chutney's /etc/resolv.conf"
echo "nameserver 127.0.0.1" > /tmp/resolv.conf
mount --bind /tmp/resolv.conf /etc/resolv.conf
echo "ok"

echo -n "starting dnsmasq ... "
dnsmasq -C ./tests/dnsmasq.conf --no-daemon &> /dev/null &
echo "ok"

export CHUTNEY_START_TIME=300
echo -n "starting chutney ... "
$CHUTNEY_PATH/chutney configure $CHUTNEY_PATH/networks/ipv6-exit-min &> /dev/null
$CHUTNEY_PATH/chutney start $CHUTNEY_PATH/networks/ipv6-exit-min &> /dev/null
echo "ok"

# Endless loop here, terminate when above PID namespace ceases to exist.
while :; do sleep 1; done
:
