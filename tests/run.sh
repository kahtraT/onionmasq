#!/usr/bin/env bash

if [ -z "$CHUTNEY_PATH" ]; then
	echo "\$CHUTNEY_PATH is undefined, point it to the chutney directory"
	exit 1
fi
if [ -z "$SUDO_USER" ]; then
	echo "\$SUDO_USER is undefined, you probably want to run this with sudo(1)"
	exit 1
fi
if [ ! -f "./target/debug/onionmasq" ]; then
	echo "./target/debug/onionmasq does not exist"
	exit 1
fi
# TODO: Check if binary has CAP_NET_ADMIN capability and was compiled with instructions.

echo -n "creating pid, mount, and net namespace ... "
unshare --pid --mount --net --fork --mount-proc bash <<:
echo "ok"

set -euo pipefail

# Perform action requiring root privileges.
echo -n "mounting /tmp ... "
mount -t tmpfs none /tmp
echo "ok"

echo -n "creating custom /etc/resolv.conf ... "
touch /tmp/resolv.conf
mount --bind /tmp/resolv.conf /etc/resolv.conf
echo "ok"

echo -n "setting up networking ... "
ip link set lo up
ip tuntap add name onion0 mode tun user $SUDO_USER
ip link set onion0 up
ip addr add 169.254.42.1/24 dev onion0

sysctl net.ipv4.conf.onion0.route_localnet=1 &> /dev/null
sysctl net.ipv4.conf.onion0.accept_local=1 &> /dev/null
echo "ok"

echo -n "dropping root privileges ... "
su $SUDO_USER -p -c bash <<::
echo "ok"

set -euo pipefail

export CHUTNEY_START_TIME=300
echo -n "starting chutney ... "
$CHUTNEY_PATH/chutney configure $CHUTNEY_PATH/networks/basic &> /dev/null
$CHUTNEY_PATH/chutney start $CHUTNEY_PATH/networks/basic &> /dev/null
$CHUTNEY_PATH/chutney wait_for_bootstrap $CHUTNEY_PATH/networks/basic &> /dev/null
echo "ok"

echo -n "starting coturn ... "
turnserver -c ./tests/turn.conf &> /dev/null &
turn=\\\$!
echo "ok (pid: \\\$turn)"

echo -n "starting onionmasq with coverage ... "
./maint/with_coverage -o coverage/integration -c ./target/debug/onionmasq -a $CHUTNEY_PATH/net/nodes/arti.toml --turn-server 127.0.0.1:3478 --turn-secret foobar &> /dev/null &
pid=\\\$!
# Wait a few seconds to let onionmasq start properly.
sleep 5
echo "ok (pid: \\\$pid)"

# Now execute each test.
./tests/dns.sh
./tests/http.sh
./tests/udp.py

# Terminate the inner onionmasq, that is the command spawned by with_coverage,
# but now the with_coverage command itself, which is needed for coverage report
# generation.
echo -n "terminating onionmasq ... "
killall -s SIGINT onionmasq
while ps -p \\\$pid > /dev/null; do
	sleep 1
done
echo "ok"

::

:
