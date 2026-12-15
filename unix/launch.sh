#!/bin/sh
set -eu
/usr/bin/sudo -v
exec /opt/splitter/splitter --routing

