import json,os,subprocess,sys,glob,re,secrets,random,statistics as st
from concurrent.futures import ThreadPoolExecutor
S=os.path.dirname(os.path.realpath(__file__)); sys.path.insert(0,S); import jobs
REPS=int(sys.argv[1]); OUT=sys.argv[2]
L="Begin with `ahsare look TASK.md .` (on the PATH): in one call it prints short files whole, and of every table, JSON file and log each column or key with its kinds, ranges and counts, and the odd rows with their line numbers. It has read every row, so do not look at the data a second time."
J=' Do the job in TASK.md in this folder. Write your scripts in Python and run them with '
SAY={'pyonce':'Begin with one call that shows TASK.md and all you have to know of every file here: short files whole, and of every table, JSON file and log each column or key with its kinds, ranges and counts, and the odd rows with their line numbers. Read every row in that call, so do not look at the data a second time.'+J+'`python3`.','python':(J+'`python3`.').strip(),'lookpy':L+J+'`python3`.','look':L+J+'`ahsare job.py` or `ahsare py - <<EOF`, which runs Python files, not with python3.'}
if len(sys.argv)>3: SAY={a:SAY[a] for a in sys.argv[3].split(',')}
def run(x):
    n,arm,t=x; d=f'{S}/w/{secrets.token_hex(5)}'; jobs.make(d,t)   # a new folder each: no prompt is in the cache before
    e={k:v for k,v in os.environ.items() if k!='CLAUDECODE'}; e['PATH']=S+'/bin:'+e['PATH']; e['AHSARE_UNDO_DIR']=d+'-undo'
    try: o=json.loads(subprocess.run(['claude','-p',SAY[arm],'--model','sonnet','--allowedTools','Bash,Read,Edit,Write','--disallowedTools','Agent','--output-format','json'],cwd=d,env=e,stdin=subprocess.DEVNULL,capture_output=True,text=True,timeout=560).stdout)
    except Exception as ex: return x,None,str(ex)[:150]
    seen={}
    for f in glob.glob(os.path.expanduser('~/.claude/projects/*/'+o['session_id']+'.jsonl')):
        for l in open(f):
            m=json.loads(l).get('message') or {}
            if m.get('usage'): seen[m['id']]=m['usage']
    u=o['usage']; first=next(iter(seen.values()))
    return x,dict(dir=d,sid=o['session_id'],turns=o['num_turns'],out=u['output_tokens'],ctx=u['cache_read_input_tokens']+u['cache_creation_input_tokens']+u['input_tokens'],write=u['cache_creation_input_tokens'],firstread=first['cache_read_input_tokens'],cost=o['total_cost_usd'],verdict=jobs.check(d,t)),''
todo=[(n,a,t) for n in range(REPS) for t in jobs.JOBS for a in SAY]; random.Random(5).shuffle(todo); R={}
with ThreadPoolExecutor(6) as ex:
    for x,r,err in ex.map(run,todo):
        if r is None: print('LOST',x,err)
        else:
            R[x]=r
            if r['verdict']!='ok': print('WRONG',x,r['verdict'],r['dir'])
json.dump([[*k,v] for k,v in R.items()],open(OUT,'w'))
print('job arm    right  turns   out  tokens in  written  first read  cost$')
for t in jobs.JOBS+['ALL']:
    for a in SAY:
        k=[k for k in R if k[1]==a and t in(k[2],'ALL')]
        if k: m=lambda f:st.mean(R[q][f] for q in k); print(f"{t:4}{a:7}{sum(R[q]['verdict']=='ok' for q in k)}/{len(k)} {m('turns'):5.1f} {m('out'):6.0f} {m('ctx'):9.0f} {m('write'):8.0f} {m('firstread'):8.0f} {m('cost'):.4f}")
for f in('cost','ctx','out','turns'):
    for a in [a for a in SAY if a!='python']:
        def d(p): return sum(R[n,a,t][f] for n,t in p)/sum(R[n,'python',t][f] for n,t in p)-1
        P=[(n,t) for n in range(REPS) for t in jobs.JOBS if (n,a,t) in R and (n,'python',t) in R]; rnd=random.Random(1)
        bs=sorted(d([rnd.choice([q for q in P if q[1]==t]) for t in jobs.JOBS for _ in range(REPS)]) for _ in range(3000))
        print(f'{f:6}{a:7}{d(P):+.1%}   90%: {bs[150]:+.1%} .. {bs[2850]:+.1%}')
