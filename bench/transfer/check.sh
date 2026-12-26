#!/bin/sh
set -eu
cp -R /repo /tmp/src
cd /tmp/src
if [ "$2" != suite ]; then exec python /probes.py "$1" "$2"; fi
case "$1" in
  215|224) exec python -m nose2 ;;
  241) exec python -m pytest -q --tb=short -p no:cacheprovider ;;
  *) exec python -m pytest -q --tb=short -p no:cacheprovider tests ;;
esac
