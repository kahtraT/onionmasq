#!/usr/bin/env bash

set -euo pipefail

function usage()
{
	cat <<EOF
$(basename "$0"): Setup an (isolated) environment for integration tests.

Usage:
  isolation [opts] <user> <command>

Options:
  -h: Display this help and exit.
EOF
}

while getopts "dh" opt ; do
	case "$opt" in
	h)	usage
		exit 0
		;;
	*)	echo "Unknown option."
		exit 1
		;;
	esac
done

# Remove the flags we parsed.
shift $(($OPTIND-1))
user=$1
cmd=$2

# Provides namespace isolation for integration tests.

echo -n "creating pid, mount, and net namespace ... "
unshare --pid --mount --net --fork --mount-proc bash <<:
echo "ok"

set -euo pipefail

# This is inside the namespace.

# Prepare some mounts.
echo -n "mounting /tmp ... "
mount -t tmpfs none /tmp
echo "ok"

# Create a custom empty resolv.conf.
echo -n "creating custom /etc/resolv.conf ... "
touch /tmp/resolv.conf
mount --bind /tmp/resolv.conf /etc/resolv.conf
echo "ok"

# Setup networking.
echo -n "setting up networking ... "
ip link set lo up
ip tuntap add name onion0 mode tun user $user
ip link set onion0 up
ip addr add 169.254.42.1/24 dev onion0
ip addr add fe80::/10 dev onion0
echo "ok"

echo -n "starting chutney ... "
su $user -p -c "$CHUTNEY_PATH/chutney configure $CHUTNEY_PATH/networks/basic" > /dev/null
su $user -p -c "$CHUTNEY_PATH/chutney start $CHUTNEY_PATH/networks/basic" > /dev/null
echo "ok"

su $user -p -c "$cmd"
:
