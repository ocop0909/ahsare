import subprocess
r = subprocess.run(["echo", "hello"], capture_output=True, text=True)
print(r.returncode, r.stdout.strip())
out = subprocess.check_output("ls data | wc -l", shell=True, text=True)
print(int(out))
