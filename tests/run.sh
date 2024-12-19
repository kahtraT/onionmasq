#!/usr/bin/env bash

if [ -z "$CHUTNEY_PATH" ]; then
	echo "\$CHUTNEY_PATH is undefined, point it to the chtuney directory"
	exit 1
fi
if [ -z "$SUDO_USER" ]; then
	echo "\$SUDO_USER is undefined, you probably want to run this with sudo(1)?"
	exit 1
fi
if [ ! -f "./target/debug/onionmasq" ]; then
	echo "./target/debug/onionmasq does not exist"
	exit 1
fi
# TODO: Check if binary has CAP_NET_ADMIN capability and was compiled with instructions.

echo -n "creating pid and net namespace ... "
unshare --pid --net --fork --mount-proc bash <<:
echo "ok"

set -euo pipefail

echo -n "setting up the loopback interface ... "
ip link set lo up
echo "ok"

./tests/chutney.sh &
sleep 10
echo -n "waiting for chutney to bootstrap ... "
sleep 170
echo -n "ok"

./tests/onionmasq.sh
:
