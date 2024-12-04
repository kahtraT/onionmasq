#!/usr/bin/env bash

set -euo pipefail

echo -n "starting HTTP server ... "
./tests/httpd.py &> /dev/null &
pid=$!
sleep 1
echo "ok (pid: $pid)"

echo -n "performing a simple HTTP request ... "
resp=$(curl --interface onion0 --silent "http://127.0.0.1:8080")
if [[ "$resp" != "127.0.0.1" ]]; then
	echo "error: did not received a 127.0.0.1 back"
	kill -9 $pid
	exit 1
fi
echo "ok"

echo -n "terminating HTTP server ... "
kill $pid
while ps -p $pid > /dev/null; do
	sleep 1
done
echo "ok"
