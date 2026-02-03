#!/usr/bin/env bash

set -euo pipefail

# Definition of global variables.
BASE="$(git rev-parse --show-toplevel)"
DATA_DIR="${BASE}/tests/data/$(date +%s)"
LOG_DIR="${DATA_DIR}/log"
FAILURE_FILE="${DATA_DIR}/.failure"
NETWORK="basic-dual-stack"
TESTS=( "dns.sh" "udp.py" "udp6.py" "isolation_cookie.py" )
export DUMMY0_IP4="172.23.39.177"
export DUMMY0_IP6="fd5b:955e:ad4d::"
export NO_COLOR="1"
export CHUTNEY_DATA_DIR="${CHUTNEY_DATA_DIR:-${DATA_DIR}/chutney}"
export CHUTNEY_BOOTSTRAP_TIME=360

# Set and fully resolve chutney bin if not already set,
: "${CHUTNEY_BIN:=$(type -P chutney)}"
if [ -z "${CHUTNEY_BIN:-}" ]; then
	echo "Couldn't locate chutney bin. Ensure it's on PATH or set CHUTNEY_BIN."
	echo "You can install with:"
	echo "python3 -m pip install git+https://gitlab.torproject.org/tpo/core/chutney.git"
	exit 1
fi

# Setup directories.
mkdir -p "${DATA_DIR}"
mkdir -p "${LOG_DIR}"
mkdir -p "${CHUTNEY_DATA_DIR}"
echo "data directory at ${DATA_DIR}"

# Setup the networking.
echo -n "setting up networking ... "
ip link set lo up
ip link add dummy0 type dummy
ip link set dummy0 up
ip addr add "${DUMMY0_IP4}/12" dev dummy0
ip addr add "${DUMMY0_IP6}/48" dev dummy0
echo "ok"

echo -n "starting dnsmasq ... "
dnsmasq --no-daemon -C "${BASE}/tests/dnsmasq.conf" &> "${LOG_DIR}/dnsmasq" &
DNSMASQ=$!
echo "ok (PID: ${DNSMASQ})"

echo -n "starting coturn ... "
turnserver -c "${BASE}/turn.conf" &> "${LOG_DIR}/coturn" &
COTURN=$!
echo "ok (PID: ${COTURN})"

# Start chutney.
echo -n "starting chutney (this will take time) ... "
CHUTNEY_RESOLV_CONF="$(mktemp)"
echo "nameserver 127.0.0.1" > "${CHUTNEY_RESOLV_CONF}"
"${CHUTNEY_BIN}" configure "${NETWORK}" &> "${LOG_DIR}/chutney"
unshare --mount bash <<:
mount --bind "${CHUTNEY_RESOLV_CONF}" /etc/resolv.conf
"${CHUTNEY_BIN}" start "${NETWORK}" &>> "${LOG_DIR}/chutney"
:
CHUTNEY_START_TIME=180 "${CHUTNEY_BIN}" wait_for_bootstrap "${NETWORK}" &>> "${LOG_DIR}/chutney"
"${CHUTNEY_BIN}" verify "${NETWORK}" &>> "${LOG_DIR}/chutney"
echo "ok"

echo -n "starting onionmasq ... "
# TODO: It is kinda ugly having to start this here ...
"${BASE}/maint/with_coverage" -o "coverage/integration" -c "${BASE}/target/debug/onionmasq" -a "${CHUTNEY_DATA_DIR}/nodes/arti.toml" --disable-fs-permission-checks --turn-server 127.0.0.1:3478 --turn-secret foobar &> "${LOG_DIR}/onionmasq" &
ONIONMASQ=$!
sleep 5
echo "ok (PID: ${ONIONMASQ})"

echo -n "configuring the onionmasq interface ... "
ip link set onion0 up
ip addr add 169.254.42.1/24 dev onion0
ip addr add fe80:1337:1337:1337::1/64 dev onion0
ip route add 10.0.0.0/8 dev onion0
ip -6 route add ::/0 dev onion0
sysctl net.ipv4.conf.onion0.accept_local=1 &> "${LOG_DIR}/sysctl"
echo "ok"

ONIONMASQ_RESOLV_CONF="$(mktemp)"
echo "nameserver 169.254.42.53" > "${ONIONMASQ_RESOLV_CONF}"
echo "nameserver fe80:1337:1337:1337::53" >> "${ONIONMASQ_RESOLV_CONF}"

unshare --mount bash <<:
mount --bind "${ONIONMASQ_RESOLV_CONF}" /etc/resolv.conf
for test in ${TESTS[@]}
do
	echo -n "executing ${BASE}/tests/\$test ... "
	"${BASE}/tests/\$test" &> "${LOG_DIR}/\$test"

	if [ "\$?" -eq "0" ]
	then
		echo "ok"
	else
		echo "failed"
		echo "----- BEGIN \"${LOG_DIR}/\$test\" -----"
		cat "${LOG_DIR}/\$test"
		echo "----- END \"${LOG_DIR}/\$test\" -----"
		touch "${FAILURE_FILE}"
	fi
done
:

# Perform a cleanuo.
echo -n "shutting down ... "
killall -s SIGINT onionmasq
while ps -p ${ONIONMASQ} > /dev/null
do
	sleep 1
done
"${CHUTNEY_BIN}" stop "${NETWORK}" &>> "${LOG_DIR}/chutney"
kill "${DNSMASQ}"
kill "${COTURN}"
rm "${CHUTNEY_RESOLV_CONF}"
rm "${ONIONMASQ_RESOLV_CONF}"
echo "ok"

# TODO: Actually store which tests failed inside the failure file.
if [ ! -f "${FAILURE_FILE}" ]
then
	echo "all tests succeeded"
	exit 0
else
	echo "there were failures"
	exit 1
fi
