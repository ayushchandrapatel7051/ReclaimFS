#!/usr/bin/env bash
# Only the test driver needs these libraries. The app and Git inherit no library path.
set -eu
driver=$(dirname "$0")/../target/appimage-driver
exec /lib64/ld-linux-x86-64.so.2 --library-path "$driver" "$driver/WebKitWebDriver" "$@"
