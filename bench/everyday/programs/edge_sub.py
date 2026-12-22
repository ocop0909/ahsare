import subprocess, os
r = subprocess.run(["sh", "-c", "echo out; echo err >&2; exit 4"], capture_output=True, text=True)
print(r.returncode, repr(r.stdout), repr(r.stderr))
print("first", flush=True)
subprocess.run(["echo", "between"])
print("last")
r = subprocess.run(["cat"], input="fed", capture_output=True, text=True)
print(r.stdout)
try:
    subprocess.run(["sleep", "5"], timeout=0.05)
except subprocess.TimeoutExpired:
    print("late")
try:
    subprocess.run(["no-such-program-x"])
except FileNotFoundError:
    print("missing")
print(subprocess.run("echo $FOO", shell=True, env={**os.environ, "FOO": "bar"}, capture_output=True, text=True).stdout.strip())
try:
    subprocess.check_output(["sh", "-c", "echo hi; exit 2"], text=True)
except subprocess.CalledProcessError as e:
    print(e, e.output.strip())
