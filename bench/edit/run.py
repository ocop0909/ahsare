"""Gives six jobs to Claude Code (`claude -p`), with its own tools alone and with Ahsare's skill page.

python3 run.py <kit|libraries|mixed> <times> <out.json> [<path to ahsare>]
"""
import json,os,random,secrets,shutil,statistics as st,subprocess,sys
from concurrent.futures import ThreadPoolExecutor
HERE=os.path.dirname(os.path.realpath(__file__));sys.path.insert(0,HERE)
SET,REPS,OUT=sys.argv[1],int(sys.argv[2]),sys.argv[3]
BIN=os.path.realpath(sys.argv[4] if len(sys.argv)>4 else shutil.which('ahsare'))
jobs=__import__(SET);WORK=os.path.join(HERE,'w');os.makedirs(WORK,exist_ok=True)
Q='Make the changes below in this folder and nothing else. They will be tested afterwards by others: write no tests and no files of your own. When you are done, answer with the one word `done`.\n\n'
PAGE=open(HERE+'/../../skills/ahsare/SKILL.md').read().split('---\n',2)[2].strip()+'\n\n'
def run(x):
    n,arm,k=x;d=f'{WORK}/{secrets.token_hex(5)}';os.mkdir(d);jobs.make(d,k)
    e={**{a:v for a,v in os.environ.items() if a!='CLAUDECODE'},'DISABLE_AUTOUPDATER':'1','AHSARE_UNDO_DIR':WORK+'/undo'}
    if arm=='ahsare':e['PATH']=os.path.dirname(BIN)+':'+e['PATH']
    try:o=json.loads(subprocess.run(['claude','-p',(PAGE if arm=='ahsare' else '')+Q+jobs.J[k][1],'--model','sonnet','--allowedTools','Bash,Read,Edit,Write,Grep,Glob','--disallowedTools','Agent','--output-format','json'],cwd=d,env=e,stdin=subprocess.DEVNULL,capture_output=True,text=True,timeout=420).stdout)
    except Exception as ex:return x,None,str(ex)[:150]
    u=o['usage'];v=jobs.check(d,k)
    return x,dict(turns=o['num_turns'],out=u['output_tokens'],read=u['cache_read_input_tokens']+u['cache_creation_input_tokens']+u['input_tokens'],cost=o['total_cost_usd'],secs=o['duration_ms']/1000,ok=v=='ok',said=v),''
ARMS=('plain','ahsare');todo=[(n,a,k) for n in range(REPS) for k in jobs.J for a in ARMS];random.Random(5).shuffle(todo);R={}
with ThreadPoolExecutor(8) as ex:
    for x,r,err in ex.map(run,todo):
        if r is None:print('LOST',x,err)
        else:
            R[x]=r
            if not r['ok']:print('WRONG',x,r['said'][-160:].replace('\n',' | '))
json.dump([[*k,v] for k,v in R.items()],open(OUT,'w'))
for k in [*jobs.J,'ALL']:
    for a in ARMS:
        q=[R[x] for x in R if x[1]==a and k in(x[2],'ALL')]
        if q:m=lambda f:st.mean(r[f] for r in q);print(f"{k:8} {a:7}{sum(r['ok'] for r in q)}/{len(q)} turns {m('turns'):4.1f} written {m('out'):5.0f} read {m('read'):7.0f} ${m('cost'):.4f} {m('secs'):3.0f} s")
P=[(n,k) for n,a,k in R if a=='plain' and (n,'ahsare',k) in R];rnd=random.Random(1)
for f in('cost','read','out','turns','secs'):
    d=lambda p:sum(R[n,'ahsare',k][f] for n,k in p)/sum(R[n,'plain',k][f] for n,k in p)-1
    z=sorted(d([rnd.choice([q for q in P if q[1]==k]) for k in {q[1] for q in P} for _ in range(REPS)]) for _ in range(2000));print(f'{f:6}{d(P):+.1%}   90% of resamples: {z[100]:+.1%} .. {z[1900]:+.1%}')
