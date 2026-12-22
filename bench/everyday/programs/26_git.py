import subprocess, sys
def sh(cmd):
    r = subprocess.run(cmd, shell=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    if r.returncode != 0:
        print("failed:", r.stdout.strip(), file=sys.stderr)
    return r.stdout.strip()
print(sh("printf 'a\\nb\\n' | sort -r"))
print(repr(sh("exit 3")))
try:
    subprocess.run(["false"], check=True)
except subprocess.CalledProcessError as e:
    print("code", e.returncode)
