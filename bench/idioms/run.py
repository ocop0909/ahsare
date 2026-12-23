"""Each snippet run by CPython and Ahsare; prints those that differ."""
import subprocess, sys, tempfile, os
from concurrent.futures import ThreadPoolExecutor
exe=sys.argv[1]
text=open(os.path.join(os.path.dirname(__file__),"snips.txt")).read()
sn=[x.strip("\n") for x in text.split("\n###\n") if x.strip()]
def one(k):
    with tempfile.TemporaryDirectory() as d:
        open(d+"/s.py","w").write(sn[k]+"\n"); open(d+"/data.txt","w").write("a:1:x\nb:2:y\n\nc:3:z\n")
        r=[subprocess.run(c+["s.py"],cwd=d,capture_output=True,text=True,timeout=30,input="q w\n5\n",env=dict(os.environ,AHSARE_UNDO="0")) for c in (["python3"],[exe])]
    return k,r
bad=0
with ThreadPoolExecutor(3) as ex:
    for k,(p,a) in ex.map(one,range(len(sn))):
        if p.returncode: print("SNIPPET BROKEN",k,sn[k][:80],p.stderr[-200:]); continue
        if a.stdout!=p.stdout or a.returncode:
            bad+=1; kind="ERR " if a.returncode else "DIFF"
            print(kind,k,"|",sn[k].replace("\n"," ⏎ ")[:150]); print("     ",(a.stderr.split("\n")[0] if a.returncode else "py="+repr(p.stdout[:160])+" ah="+repr(a.stdout[:160]))[:330])
print(len(sn),"snippets,",bad,"not as in Python")
