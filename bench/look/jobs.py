"""Six jobs `ahsare look` was not made with. make(dir, job) writes one, check(dir, job) says 'ok' or what is wrong."""
import json, os, random, subprocess, sys, hashlib, datetime as dt
from collections import defaultdict, Counter
from decimal import Decimal, ROUND_HALF_UP
def w(p,t):
    os.makedirs(os.path.dirname(p) or '.',exist_ok=True); open(p,'w',encoding='utf-8',newline='').write(t)
def r2(x): return float(Decimal(x).quantize(Decimal('0.01'),ROUND_HALF_UP))
# ---- h1: staff table with ; and three date forms, departments in JSON
def d1():
    r=random.Random(11); deps={f'D{i}':{'title':t,'bonus':b} for i,(t,b) in enumerate([('Ops',0.05),('Sales',0.1),('IT',0),('Legal',None)],1)}
    rows=[]
    for i in range(420):
        y,m,d=r.randint(2009,2024),r.randint(1,12),r.randint(1,28); f=r.random()
        date=f'{d:02}/{m:02}/{y}' if f<.12 else f'{y}{m:02}{d:02}' if f<.2 else f'{y}-{m:02}-{d:02}'
        pay=Decimal(r.randint(180000,920000))/100; s=f'{pay:.2f}'
        if r.random()<.15: s=f'{pay:,.2f}'.replace(',',"'")
        left='' if r.random()<.8 else f'{r.randint(y,2025)}-12-30'
        rows.append([f'E{i+1:04}',r.choice('ABCDEFGHKLMN')+'. '+r.choice(['Kaya','Lund','Moss','Okoro','Silva']),'D%d'%r.randint(1,4) if r.random()>.03 else 'D9',date,s,left])
    return deps,rows
def m1(d):
    deps,rows=d1(); w(d+'/staff.csv','id;name;dept;hired;monthly;left\r\n'+''.join(';'.join(r)+'\r\n' for r in rows)); w(d+'/departments.json',json.dumps(deps))
    w(d+'/TASK.md','''`staff.csv` lists employees, `departments.json` the departments with their yearly bonus rate (null: no bonus). Write a script that writes `payroll.json` with exactly these keys: "yearly" (department title -> sum of monthly*12*(1+bonus rate) over the employees who have not left, rounded to 2 places, keys sorted; employees of a department that is not in departments.json go under "unknown" with no bonus), "active" (number of employees who have not left), "longest" (id of the active employee hired first; ties: smallest id). Look at how dates and amounts are really written in the file (a date with slashes is day/month/year).\n''')
def c1(d):
    deps,rows=d1(); y=defaultdict(Decimal); a=[]
    for i,n,dep,h,p,l in rows:
        if l: continue
        k=deps.get(dep); y[k['title'] if k else 'unknown']+=Decimal(p.replace("'",''))*12*(1+Decimal(str((k or {}).get('bonus') or 0)))
        h=dt.date(int(h[6:]),int(h[3:5]),int(h[:2])) if '/' in h else dt.date.fromisoformat(h) ; a.append((h,i))
    g=json.load(open(d+'/payroll.json')); e={'yearly':{k:r2(v) for k,v in sorted(y.items())},'active':len(a),'longest':min(a)[1]}
    if set(g)!=set(e) or list(g['yearly'])!=list(e['yearly']): return 'keys'
    if g['active']!=e['active'] or g['longest']!=e['longest']: return f"{g['active']},{g['longest']} not {e['active']},{e['longest']}"
    return 'ok' if all(abs(g['yearly'][k]-v)<.011 for k,v in e['yearly'].items()) else 'sums'
# ---- h2: a proxy log, two line forms, a restart banner
def m2(d):
    r=random.Random(22); o=[]; t=dt.datetime(2025,6,1)
    for i in range(4200):
        t+=dt.timedelta(seconds=r.randint(1,20)); s=r.choices([200,304,404,502,503],[80,6,6,5,3])[0]; h='10.%d.0.%d'%(r.randint(0,3),r.randint(1,30))
        path=r.choice(['/api/v1/users','/api/v1/orders','/health','/static/app.js']); b='-' if s==304 else str(r.randint(90,90000))
        if i in(1300,2900): o+=['','=== restart '+t.isoformat()+' ===','']
        if i<2900: o.append(f'{h} - - [{t:%d/%b/%Y:%H:%M:%S} +0000] "{r.choice(["GET","GET","POST"])} {path} HTTP/1.1" {s} {b}')
        else: o.append(json.dumps({'ts':t.isoformat()+'Z','ip':h,'req':path,'status':s,'bytes':None if b=='-' else int(b)}))
    w(d+'/proxy.log','\n'.join(o)+'\n')
    w(d+'/TASK.md','''`proxy.log` is the access log of a proxy whose log format was changed at a restart. Write a script that writes `report.txt` with exactly these lines: `requests <n>`, `bytes <sum of the bytes sent; a missing size counts 0>`, `5xx <number of answers with status 500-599>`, `worst <hour as YYYY-MM-DDTHH> <count>` (the hour with the most 5xx answers; ties: the earlier), then for each of the paths, sorted, `path <path> <requests> <share of 5xx in percent with 1 decimal>`. `/health` is not counted anywhere.\n''')
def c2(d):
    n=b=x=0; hrs=Counter(); P=defaultdict(lambda:[0,0])
    for l in open(d+'/proxy.log'):
        if l[:1]=='{': j=json.loads(l); h=j['ts'][:13]; p,s,z=j['req'],j['status'],j['bytes'] or 0
        elif l.startswith('10.'):
            f=l.split(); h=dt.datetime.strptime(f[3][1:],'%d/%b/%Y:%H:%M:%S').strftime('%Y-%m-%dT%H'); p,s,z=f[6],int(f[8]),0 if f[9]=='-' else int(f[9])
        else: continue
        if p=='/health': continue
        n+=1; b+=z; P[p][0]+=1
        if s>=500: x+=1; hrs[h]+=1; P[p][1]+=1
    k=min(hrs,key=lambda k:(-hrs[k],k)); e=[f'requests {n}',f'bytes {b}',f'5xx {x}',f'worst {k} {hrs[k]}']+[f'path {p} {a} {100*c/a:.1f}' for p,(a,c) in sorted(P.items())]
    g=open(d+'/report.txt').read().split('\n'); g=[l.rstrip() for l in g if l.strip()]
    return 'ok' if g==e else str([z for z in zip(g,e) if z[0]!=z[1]][:2])
# ---- h3: events as JSON lines, late and repeated ones
def e3():
    r=random.Random(33); ev=[]
    for u in range(60):
        t=1748736000+r.randint(0,40000)
        for k in range(r.randint(3,25)):
            t+=r.choice([5,40,200,900,1799,1800,1801,5000]); kind=r.choices(['view','click','buy'],[6,3,1])[0]
            e={'id':f'ev{len(ev):05}','user':f'u{u}' if r.random()>.05 else {'anon':f'x{u}'},'type':kind,'t':t*1000 if r.random()<.2 else t}
            if kind=='buy': e['item']={'sku':r.choice(['A','B','C']),'price':r.choice([5,'7.50',12.25])}
            ev.append(e)
    ev+=r.sample(ev,30); r.shuffle(ev); return ev
def m3(d):
    w(d+'/events.jsonl','\n'.join(json.dumps(e) for e in e3())+'\n')
    w(d+'/TASK.md','''`events.jsonl` holds one event per line, in no order; an event may be there more than once (same id: count it once). Some times are in milliseconds instead of seconds. Write a script that writes `sessions.csv` with the header `user,sessions,events,revenue`, one row per named user (events of anonymous visitors, whose user is an object, are left out), sorted by revenue from high to low, then by user as text. A session ends when the user does nothing for more than 1800 seconds. revenue: the sum of the prices of the bought items, 2 decimals.\n''')
def c3(d):
    U=defaultdict(dict)
    for e in e3():
        if isinstance(e['user'],str): U[e['user']][e['id']]=(e['t']/1000 if e['t']>1e11 else e['t'],Decimal(str(e['item']['price'])) if 'item' in e else 0)
    o=[]
    for u,m in U.items():
        t=sorted(x[0] for x in m.values()); o.append((u,1+sum(b-a>1800 for a,b in zip(t,t[1:])),len(t),sum((x[1] for x in m.values()),Decimal(0))))
    o.sort(key=lambda x:(-x[3],x[0])); e='user,sessions,events,revenue\n'+''.join(f'{a},{b},{c},{x:.2f}\n' for a,b,c,x in o)
    g=open(d+'/sessions.csv',newline='').read().replace('\r\n','\n')
    return 'ok' if g.strip()==e.strip() else 'rows'
# ---- h4: settings of 40 hosts against a base
def m4(d):
    r=random.Random(44); base={'server':{'port':'8080','workers':'8','timeout':'30'},'cache':{'size':'512m','ttl':'60'},'log':{'level':'info','file':'/var/log/app.log'}}
    def ini(c,sp): return ''.join(f'[{s}]\n'+''.join(f'{k}{sp}={sp}{v}\n' for k,v in kv.items())+'\n' for s,kv in c.items())
    w(d+'/conf/base.ini',ini(base,' '))
    for i in range(1,41):
        c={s:dict(kv) for s,kv in base.items()}
        for _ in range(r.choice([0,0,0,1,1,2])):
            s=r.choice(list(c)); k=r.choice(list(c[s])) if c[s] else None
            if k is None: continue
            q=r.random()
            if q<.6: c[s][k]=r.choice(['1','99','debug','4g'])
            elif q<.8: del c[s][k]
            else: c[s]['extra_'+k]='on'
        t=ini(c,r.choice(['',' '])); 
        if r.random()<.3: t='# host %d\n'%i+t.replace('[log]','; logging\n[log]')
        w(d+f'/conf/host{i:02}.ini',t)
    w(d+'/TASK.md','''`conf/` holds `base.ini` and the settings of 40 hosts. Write a script that writes `drift.txt`: for every host file that differs from the base (comments, blank lines and spaces around `=` do not count), sorted by file name, then by section and key as text, one line per difference: `<file name> <section>.<key> <base value> -> <host value>`, with `(none)` for a value that is not there. The last line is `<n> of 40 hosts differ`.\n''')
def c4(d):
    def rd(p):
        o={};s=''
        for l in open(p):
            l=l.strip()
            if not l or l[0] in '#;': continue
            if l[0]=='[': s=l[1:-1]; continue
            k,v=l.split('=',1); o[s+'.'+k.strip()]=v.strip()
        return o
    b=rd(d+'/conf/base.ini'); o=[]; n=0
    for i in range(1,41):
        h=rd(d+f'/conf/host{i:02}.ini'); x=[k for k in {**b,**h} if b.get(k)!=h.get(k)]; n+=bool(x)
        o+=[f"host{i:02}.ini {k} {b.get(k,'(none)')} -> {h.get(k,'(none)')}" for k in sorted(x,key=lambda k:k.split('.',1))]
    g=[l.rstrip() for l in open(d+'/drift.txt') if l.strip()]
    return 'ok' if g==o+[f'{n} of 40 hosts differ'] else 'lines'
# ---- h5: a bug in a small module, with a test that fails
def m5(d):
    w(d+'/shop/__init__.py',''); w(d+'/shop/money.py','''"""Money in whole cents."""


def cents(text):
    """'12.5' -> 1250, '-3' -> -300."""
    whole, _, part = text.partition(".")
    return int(whole) * 100 + int((part + "00")[:2])


def show(n):
    sign = "-" if n < 0 else ""
    return f"{sign}{abs(n) // 100}.{abs(n) % 100:02d}"
''')
    w(d+'/shop/ledger.py','''from shop.money import cents, show


class Ledger:
    def __init__(self):
        self.lines = []

    def load(self, text):
        for row in text.splitlines():
            if row.strip():
                name, amount = row.rsplit(" ", 1)
                self.lines.append((name.strip(), cents(amount)))
        return self

    def balance(self, name=None):
        return show(sum(a for n, a in self.lines if name is None or n == name))
''')
    w(d+'/test_ledger.py','''import unittest

from shop.ledger import Ledger

BOOK = """rent -1200.50
salary 3000
refund rent 0.75
fee -0.25
"""


class LedgerTest(unittest.TestCase):
    def test_balance(self):
        self.assertEqual(Ledger().load(BOOK).balance(), "1800.00")

    def test_one_name(self):
        self.assertEqual(Ledger().load(BOOK).balance("fee"), "-0.25")


if __name__ == "__main__":
    unittest.main()
''')
    w(d+'/TASK.md','''`python3 test_ledger.py` fails. Find the cause, fix it in the package `shop/` with the smallest change (not in the test), see the test pass, and write one sentence naming the cause into `cause.txt`.\n''')
def c5(d):
    t=subprocess.run([sys.executable,'-c','import sys;sys.path.insert(0,".")\nfrom shop.money import cents as c,show\nprint([c(x) for x in ("-0.25","-1200.50","3","-3","0.75","12.5","-0.05")],show(-25))'],cwd=d,capture_output=True,text=True).stdout.strip()
    if t!='[-25, -120050, 300, -300, 75, 1250, -5] -0.25': return 'module: '+t[:80]
    return 'ok' if os.path.getsize(d+'/cause.txt')>20 else 'cause'
# ---- h6: a printed stock report, fixed columns, page heads
def d6():
    r=random.Random(66); rows=[]
    for i in range(330):
        q=r.randint(-40,4000); p=Decimal(r.randint(5,90000))/100
        rows.append((f'{r.choice("PQR")}{r.randint(100,999)}-{i:03}',r.choice(['Bolt M8','Hex nut','Steel plate 2 mm','Cable, red','Lamp']),r.choice(['WH1','WH2','WH 3']),q,p))
    return rows
def m6(d):
    o=[]
    for i,(c,n,h,q,p) in enumerate(d6()):
        if i%50==0: o+=['\f' if i else '',f'STOCK REPORT'.center(70)+f'PAGE {i//50+1}','',f'{"CODE":<12}{"NAME":<20}{"STORE":<8}{"QTY":>9}{"PRICE":>12}','-'*61]
        qs=f'{abs(q):,}'+('-' if q<0 else ''); o.append(f'{c:<12}{n:<20}{h:<8}{qs:>9}{p:>12,.2f}')
        if i%50==49: o.append(f'{"":<12}carried forward {i+1} lines')
    w(d+'/stock.txt','\n'.join(o)+'\n')
    w(d+'/TASK.md','''`stock.txt` is a printed stock report. Write a script that writes `stock.json` with exactly these keys: "value" (store -> sum of quantity*price, rounded to 2 places, keys sorted; a quantity such as `12-` is negative), "negative" (codes with a negative quantity, sorted), "names" (article name -> total quantity, keys sorted), "lines" (number of articles listed).\n''')
def c6(d):
    v=defaultdict(Decimal); n=Counter(); R=d6()
    for c,a,h,q,p in R: v[h]+=q*p; n[a]+=q
    g=json.load(open(d+'/stock.json')); e={'value':{k:r2(x) for k,x in sorted(v.items())},'negative':sorted(c for c,_,_,q,_ in R if q<0),'names':dict(sorted(n.items())),'lines':len(R)}
    if set(g)!=set(e): return 'keys'
    for k in('negative','names','lines'):
        if g[k]!=e[k]: return k
    return 'ok' if list(g['value'])==list(e['value']) and all(abs(g['value'][k]-x)<.011 for k,x in e['value'].items()) else 'value'
JOBS=['h1','h2','h3','h4','h5','h6']
def make(d,j): globals()['m'+j[1]](d)
def check(d,j):
    try: return globals()['c'+j[1]](d)
    except Exception as e: return f'{type(e).__name__}: {e}'[:150]
