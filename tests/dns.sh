#!/usr/bin/env bash

set -euo pipefail

dns4="169.254.42.53"
dns6="fe80:1337:1337:1337::53"

echo -n "basic DNS check ... "
first=$(dig +short @$dns4 A example.home.arpa)
second=$(dig +short @$dns6 A example.home.arpa)
if [[ "$first" == "$second" ]]
then
	echo "error: IP addresses are the same"
	exit 1
fi
echo "ok"

# Check if unsupported DNS record types yield the NOTIMP status.
echo -n "checking unsupported DNS record types ... "
unsupported=("TXT" "SOA" "MX" "HTTPS" "SVCB")
for rtype in "${unsupported[@]}"
do
	host="$(uuid).arpa"
	res=$(dig @$dns4 "$rtype" "$host" | grep -c "status: NOTIMP")
	if [[ "$res" != "1" ]]
	then
		echo "error: missing NOTIMP while requesting $rtype"
		exit 1
	fi
done
echo "ok"
