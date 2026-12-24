#!/bin/bash
# Built programs with and without threads on macOS: one-thread cost of thread-local values,
# and the gain of four threads. Experiment only (branch mac/par-probe).
REAL=$(xcrun -f clang)
mkdir -p /tmp/fc /tmp/pc
cat > /tmp/fc/clang <<EOS
#!/bin/sh
for a in "\$@"; do case "\$a" in *.c) cp "\$a" /tmp/last_program.c;; esac; done
exec $REAL "\$@"
EOS
chmod +x /tmp/fc/clang
cargo build --release -p ahsare-cli
A=$PWD/target/release/ahsare
(cd bench/parallel && python3 make_data.py >/dev/null 2>&1 || true)
sysctl -n hw.ncpu machdep.cpu.brand_string || true
for f in bench/loops/*.ahs bench/loops/*.py bench/parallel/*.ahs bench/parallel/*.py; do
  b=$(basename $f); case $b in time.py|time_run.py|make_data.py) continue;; esac
  d=$(dirname $f | xargs basename)
  if ! PATH=/tmp/fc:$PATH $A build $f -o /tmp/pc/x > /tmp/pc/err.txt 2>&1; then echo "skip $f"; head -5 /tmp/pc/err.txt; continue; fi
  cp /tmp/last_program.c /tmp/pc/$d-$b.c
  $REAL -std=c99 -O3 -Wall -Wextra /tmp/pc/$d-$b.c -o /tmp/pc/$d-$b.one -lm -pthread 2>/dev/null
  $REAL -std=c99 -O3 -Wall -Wextra -DAHS_PAR_APPLE /tmp/pc/$d-$b.c -o /tmp/pc/$d-$b.par -lm -pthread 2>/dev/null
done
python3 - <<'EOP'
import subprocess, time, os, glob, statistics
os.chdir('bench/parallel')
def t(cmd, env):
    s = time.perf_counter(); o = subprocess.run(cmd, capture_output=True, env=env); return time.perf_counter() - s, o.stdout
base = dict(os.environ)
for exe in sorted(glob.glob('/tmp/pc/*.one')):
    name = os.path.basename(exe)[:-4]; par = exe[:-4] + '.par'
    r = {'one': [], 'par1': [], 'par': []}; outs = set()
    for k in range(5):
        for key, cmd, env in (('one', [exe], base), ('par1', [par], dict(base, AHSARE_THREADS='1')), ('par', [par], base)):
            d, o = t(cmd, env); r[key].append(d); outs.add(o)
    m = {k: round(min(v) * 1000, 1) for k, v in r.items()}
    print(f"{name:28s} one {m['one']:8.1f}  par/1thr {m['par1']:8.1f} ({m['par1']/m['one']:.2f})  par {m['par']:8.1f} ({m['one']/m['par']:.2f}x)" + ("  DIFF" if len(outs) > 1 else ""), flush=True)
EOP
