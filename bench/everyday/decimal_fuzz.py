"""The library's Decimal (crates/ahsare-lang/src/pylib.py) beside Python's own, on random values: python3 decimal_fuzz.py <seed> <rounds>."""
import decimal,random,sys,builtins,os
src=open(os.path.join(os.path.dirname(os.path.abspath(__file__)),'..','..','crates','ahsare-lang','src','pylib.py')).read().split('#: decimal\n')[1].split('#: collections\n')[0].replace('__pl','pl').replace('__py_lib','py_lib')
class T(str):
    pass
rt=builtins.type
def ty(o):
    k=rt(o)
    n={int:'Int',str:'String',float:'Float',bool:'Bool'}.get(k,k.__name__)
    t=T(n); t.__name__=k.__name__; return t
kept={}
def lib(w,a):
    if w=='keep': kept[a[0]]=a[1]
    else: return kept[a[0]]['value'] if a[0] in kept else a[0]
g={'type':ty,'py_lib':lib,'__py_what':lambda o:rt(o).__name__,'InvalidOperation':decimal.InvalidOperation,'DivisionByZero':decimal.DivisionByZero}
exec(src,g); L=g['pl_decimal_Decimal']; D=decimal.Decimal
modes=[m for m in dir(decimal) if m.startswith('ROUND_')]
r=random.Random(int(sys.argv[1])); bad={}; tried=0
def val():
    k=r.random()
    n=r.choice([r.randint(-999,999),r.randint(-10**6,10**6),r.randint(-10**30,10**30),r.randint(1,9)*10**r.randint(0,6),r.randint(1,40)])
    if k<.03: return r.choice(['-0','-0.00','0.0','-0E+3','0'])
    if k<.1: return str(n)
    if k<.9:
        s=str(abs(n)).zfill(8); p=r.choice([0,1,2,2,2,3,5,7]); s=s[:len(s)-p]+('.'+s[len(s)-p:] if p else '')
        return ('-' if n<0 else '')+s.lstrip('0') if s.lstrip('0') not in('','.') else '0.00'
    return f"{n}E{r.randint(-12,12)}"
def show(f):
    try: v=f()
    except Exception as e: return 'E:'+rt(e).__name__+':'+str(e)
    if rt(v) in (tuple,list): return ' '.join(map(str,v))
    return str(v)
ops={'+':lambda a,b:a+b,'-':lambda a,b:a-b,'*':lambda a,b:a*b,'/':lambda a,b:a/b,'//':lambda a,b:a//b,'%':lambda a,b:a%b,'<':lambda a,b:a<b,'<=':lambda a,b:a<=b,'>':lambda a,b:a>b,'>=':lambda a,b:a>=b,'==':lambda a,b:a==b,'max':lambda a,b:max(a,b),'cmp':lambda a,b:a.compare(b)}
one={'neg':lambda a:-a,'pos':lambda a:+a,'abs':abs,'int':int,'float':float,'round':round,'round2':lambda a:round(a,2),'repr':repr,'bool':bool,'norm':lambda a:a.normalize(),'integral':lambda a:a.to_integral_value(),'sqrt':lambda a:a.sqrt(),'tuple':lambda a:repr(a.as_tuple()),'adj':lambda a:a.adjusted(),'scale':lambda a:a.scaleb(2),'zero':lambda a:(a.is_zero(),a.is_signed())}
def zero(s): # -0 is not kept
    return s.replace('-0','0') if s.strip('-0.E+123456789')=='' and not s.strip('-').strip('0.E+-') else s
for i in range(int(sys.argv[2])):
    a,b=val(),val(); prec=r.choice([28,28,28,6,50]); mode=r.choice(['ROUND_HALF_EVEN']*3+modes)
    decimal.getcontext().prec=prec; decimal.getcontext().rounding=mode
    c=g['pl_decimal_getcontext'](); c.prec=prec; c.rounding=mode
    tests=[(k,lambda C,f=f:f(C(a),C(b))) for k,f in ops.items()]+[(k,lambda C,f=f:f(C(a))) for k,f in one.items()]
    n=r.randint(-50,50); x=r.choice([r.uniform(-100,100),0.5,1e22,0.1,2.0]); k=r.randint(-6,12); q=r.choice(['0.01','1','0.0001','1E+1','0.10']); m2=r.choice(modes)
    tests+=[('int+',lambda C:(C(a)+n,n-C(a),n*C(a),C(a)<n,C(a)==n)),('int/',lambda C:n/C(a)),('float',lambda C:(C(x),C(a)<x,C(a)==x)),('pow',lambda C:C(a)**k),('quant',lambda C:C(a).quantize(C(q),rounding=m2)),('float+',lambda C:C(a)+x),('hash',lambda C:hash(C(a))==hash(C(a+'0' if '.' in a and 'E' not in a else a)))]
    spec=r.choice(['','','0','+',' ','*>','<','^','>','=','x^'])+r.choice(['','8','12','20'])+r.choice(['',',','_'])+r.choice(['','.0','.2','.2','.3','.10'])+r.choice(['','f','f','f','%','e','E','g','G'])
    tests.append(('format '+spec,lambda C:format(C(a),spec)))
    for name,f in tests:
        tried+=1; p,l=show(lambda:f(D)),show(lambda:f(L))
        if p!=l and not(name[0:3]=='pow' and p[:12]==l[:12]):
            if p.replace('-0','0')==l.replace('-0','0'): bad.setdefault('minus zero',[]).append((name,a,b)); continue
            bad.setdefault(name.split()[0],[]).append((name,a,b if name in ops else (n,x,k,q,m2),prec,mode,p[:90],l[:90]))
print(tried,'tried',{k:len(v) for k,v in bad.items()})
for k,v in bad.items():
    for t in [t for t in v if not(k=='format' and 'invalid' in t[5] and '_' in t[0])][:12 if k in('format','pow') else 1]: print(k,t)
