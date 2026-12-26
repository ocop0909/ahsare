#!/bin/sh
set -eu
cp -R /repo /tmp/tree
cd /tmp/tree
export PYTHONPATH=$PWD/src
printf '__version__ = "4.17.1.dev0"\n' > src/humanize/_version.py
pybabel --quiet compile --directory src/humanize/locale --domain humanize
if [ "$1" = suite ]; then
    exec python -m pytest -q --tb=short --benchmark-disable -p no:cacheprovider
fi
exec python /checks.py "$@"
