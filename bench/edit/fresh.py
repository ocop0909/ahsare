# Six jobs in code by others: chai, magic-string and fdir (npm, MIT) and modules of Python's own library.
import glob,os,subprocess,sys
N=os.environ.get('NODE_LIBS') or os.path.expanduser('~/node_modules')
P=os.path.dirname(os.__file__)
F={'package.json':'{"private":true}\n'}
for l,to in(('chai/index.js','expect/index.js'),('magic-string/dist/index.mjs','edits/index.mjs'),('fdir/dist/index.cjs','files/index.cjs'),('tinybench/dist/index.js','bench/index.js')):F['web/'+to]=open(f'{N}/{l}').read()
for a in('expect','bench'):F[f'web/{a}/package.json']='{"type":"module"}\n'
for f in glob.glob(N+'/@jridgewell/sourcemap-codec/**/*',recursive=True):
    if f.endswith(('.js','.mjs','.json')):F['web/node_modules/'+os.path.relpath(f,N)]=open(f).read()
for a,b in dict(folders='filecmp',cookies='http/cookies',zips='zipfile/__init__',serve='socketserver',shows='pprint',rand='random',stats='pstats',ids='uuid',words='gettext',tests='doctest',types_='dataclasses',paths='pathlib').items():F[f'tools/{a}.py']=open(f'{P}/{b}.py').read()
for f in('__init__','glob'):F[f'tools/_path/{f}.py']=open(f'{P}/zipfile/_path/{f}.py').read()
F['tools/__init__.py']='"""Tools of the house."""\n'
I="import sys,os\nsys.path.insert(0,'.')\n"
A='`web` holds JavaScript libraries, `tools` a Python package. '
J={
'near':(F,A+'''In the library for assertions: when a number is not as close to another one as it should be, the message ends with how far away it is: `expected 1.5 to be close to 1 +/- 0.1, but it is 0.5 away`; the message of the opposite stays as it is. The `assert` form of this check gets an opposite, `assert.notCloseTo(actual, expected, delta, message)`, which it lacks.''','''
import a from "node:assert";import{assert,expect}from"./web/expect/index.js";
const m=f=>{try{f()}catch(e){return e.message}return"none"};
a.equal(m(()=>expect(1.5).to.be.closeTo(1,.1)),"expected 1.5 to be close to 1 +/- 0.1, but it is 0.5 away");a.equal(m(()=>assert.closeTo(1,1.5,.1,"no")),"no: expected 1 to be close to 1.5 +/- 0.1, but it is 0.5 away");
a.equal(m(()=>expect(.3).to.be.closeTo(.1,.1)),"expected 0.3 to be close to 0.1 +/- 0.1, but it is 0.2 away");a.equal(m(()=>expect(1).not.to.be.closeTo(1,.1)),"expected 1 not to be close to 1 +/- 0.1");
a.equal(m(()=>assert.notCloseTo(1,1.05,.1,"x")),"x: expected 1 not to be close to 1.05 +/- 0.1");a.equal(m(()=>assert.notCloseTo(1,2,.1)),"none");a.equal(m(()=>assert.closeTo(1,1.05,.1)),"none")'''),
'limit':(F,A+'''In the library that edits a text and keeps its source map: the method that replaces all matches takes a third argument with options; `limit` is the most matches it replaces, counted from the beginning of the text; 0 replaces none, without it all are replaced. It holds for a text and for a regular expression to look for, also for an empty text.''','''
import a from "node:assert";import * as M from"./web/edits/index.mjs";const S=M.default||M.MagicString;
const r=(t,...x)=>new S(t).replaceAll(...x).toString();
a.equal(r("a-a-a","a","b",{limit:2}),"b-b-a");a.equal(r("a-a-a",/a/g,"b",{limit:2}),"b-b-a");a.equal(r("a-a-a","a","b"),"b-b-b");a.equal(r("a-a-a",/a/g,"b"),"b-b-b");a.equal(r("a-a-a","a","b",{}),"b-b-b");
a.equal(r("a-a","a","b",{limit:0}),"a-a");a.equal(r("a-a",/a/g,()=>"b",{limit:0}),"a-a");a.equal(r("abc","","-",{limit:2}),"-a-bc");a.equal(r("abc","","-"),"-a-b-c-");a.equal(new S("a-a").replace(/a/g,"b").toString(),"b-b");a.equal(r("a-a",/a/g,(x,i)=>i+"",{limit:1}),"0-a")'''),
'depth':(F,A+'''In the library that lists the files of a folder: the builder gets `withMinDepth(n)`: files that stand less than n folders below the root are left out (those directly in the root are 0 folders below it), but the folders are still looked into. It works together with the method for the greatest depth.''','''
import a from "node:assert";import fs from "node:fs";import os from "node:os";import path from "node:path";import f from"./web/files/index.cjs";
const d=fs.mkdtempSync(path.join(os.tmpdir(),"d-"));fs.mkdirSync(d+"/x/y/z",{recursive:true});for(const p of["a","x/b","x/y/c","x/y/z/d"])fs.writeFileSync(d+"/"+p,"");
const g=(k,b=x=>x)=>b(new f.fdir().withRelativePaths().withMinDepth(k)).crawl(d).sync().sort().join();
a.equal(g(0),"a,x/b,x/y/c,x/y/z/d");a.equal(g(1),"x/b,x/y/c,x/y/z/d");a.equal(g(2),"x/y/c,x/y/z/d");a.equal(g(4),"");a.equal(g(1,b=>b.withMaxDepth(2)),"x/b,x/y/c");a.equal(new f.fdir().withRelativePaths().withMaxDepth(1).crawl(d).sync().sort().join(),"a,x/b");
a.equal((await new f.fdir().withMinDepth(2).withFullPaths().crawl(d+"/").withPromise()).sort().join(),[d+"/x/y/c",d+"/x/y/z/d"].join());fs.rmSync(d,{recursive:true})'''),
'shallow':(F,A+'''In the Python package: the class that compares two folders gets a last argument `shallow` (True by default) with the meaning it has in the function that compares two files. It also holds for the folders below.''',I+'''
import tempfile
from tools import folders as f
a,b=tempfile.mkdtemp(),tempfile.mkdtemp()
for d,t in((a,'1'),(b,'2')):
    os.makedirs(d+'/s/t')
    for p in('x','s/y','s/t/z'):open(d+'/'+p,'w').write(t);os.utime(d+'/'+p,(5,5))
c=f.dircmp(a,b);assert c.same_files==['x'] and c.subdirs['s'].same_files==['y']
for c in(f.dircmp(a,b,shallow=False),f.dircmp(a,b,None,None,False)):
    assert c.diff_files==['x'] and not c.same_files
    s=c.subdirs['s'];assert s.diff_files==['y'] and s.subdirs['t'].diff_files==['z'] and s.subdirs['t'].same_files==[]
c=f.dircmp(a,b,ignore=['x'],shallow=False);assert c.common_files==[] and c.subdirs['s'].ignore==['x']'''),
'priority':(F,A+'''In the Python package: a cookie knows one more attribute, `Priority`, with the values Low, Medium and High. They are taken in any letter case and kept and written as here; an empty text means that it is not set; any other value raises a CookieError `Illegal priority 'abc'`. That holds however the attribute is given: alone, with others at once, as a default, or in a cookie text that is read.''',I+'''
from tools import cookies as k
def new():c=k.SimpleCookie();c['a']='1';return c['a']
m=new();m['priority']='hIGH';assert m['priority']=='High' and m.OutputString()=='a=1; Priority=High',m.OutputString()
m=new();m.update({'Priority':'low','path':'/'});assert m.OutputString()=='a=1; Path=/; Priority=Low',m.OutputString()
m=k.Morsel();dict.pop(m,'priority');assert m.setdefault('priority','MEDIUM')=='Medium' and m['priority']=='Medium'
m=new();m|={'priority':'high'};assert m['priority']=='High';m['priority']='';assert m.OutputString()=='a=1'
c=k.SimpleCookie();c.load('b=2; Priority=medium; Path=/x');assert c['b']['priority']=='Medium' and c['b']['path']=='/x'
for g in(lambda:new().__setitem__('priority','abc'),lambda:new().update({'priority':'abc'}),lambda:new().setdefault('Priority','abc')):
    try:g()
    except k.CookieError as e:assert str(e)=="Illegal priority 'abc'",e
    else:assert 0
assert new().OutputString()=="a=1"'''),
'most':(F,A+'''In the Python package: the method that unpacks a whole archive takes `max_size` (last argument, None by default). When the files to be unpacked are together larger than that many bytes, it raises a ValueError `Archive too large: 30 bytes` with the sum and writes nothing, not even a folder. The method that unpacks one member takes it too.''',I+'''
import io,tempfile
from tools import zips as z
b=io.BytesIO();w=z.ZipFile(b,'w',z.ZIP_DEFLATED);w.writestr('a','x'*10);w.writestr('d/b','y'*20);w.close()
def go(f,want):
    d=tempfile.mkdtemp()+'/o'
    try:f(z.ZipFile(b),d);got=sorted(os.path.relpath(os.path.join(r,q),d) for r,_,l in os.walk(d) for q in l)
    except ValueError as e:got=str(e);assert not os.path.exists(d)
    assert got==want,(got,want)
go(lambda a,d:a.extractall(d),['a','d/b']);go(lambda a,d:a.extractall(d,max_size=30),['a','d/b']);go(lambda a,d:a.extractall(d,max_size=29),'Archive too large: 30 bytes')
go(lambda a,d:a.extractall(d,['a'],None,10),['a']);go(lambda a,d:a.extractall(d,[a.getinfo('d/b')],max_size=5),'Archive too large: 20 bytes');go(lambda a,d:a.extractall(d,iter(['a','d/b']),max_size=99),['a','d/b'])
go(lambda a,d:a.extract('a',d,max_size=10),['a']);go(lambda a,d:a.extract('a',d,max_size=0),'Archive too large: 10 bytes');go(lambda a,d:a.extract('d/b',d),['d/b'])'''),
}
def make(d,k):
    for f,t in F.items():
        p=os.path.join(d,f);os.makedirs(os.path.dirname(p),exist_ok=True);open(p,'w').write(t)
def check(d,k):
    t=J[k][2];js='node:assert' in t;p=os.path.join(d,'zz_check.'+('mjs' if js else 'py'));open(p,'w').write(t)
    try:r=subprocess.run(['node',p] if js else ['python3',p],cwd=d,capture_output=True,text=True,timeout=8,stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:return 'it never ends'
    finally:os.remove(p)
    return 'ok' if r.returncode==0 else r.stderr[-700:]
