# Six jobs in code by others: PostCSS (npm, MIT) and modules of Python's own library.
import glob,os,subprocess,sys
N=os.environ.get('NODE_LIBS') or os.path.expanduser('~/node_modules')
P=os.path.dirname(os.__file__)
F={'package.json':'{"private":true}\n'}
for f in glob.glob(N+'/postcss/lib/*.js'):F['web/css/lib/'+os.path.basename(f)]=open(f).read()
F['web/css/package.json']=open(N+'/postcss/package.json').read().replace('"type"','"kind"')
for l in('picocolors','source-map-js','nanoid'):
    for f in glob.glob(f'{N}/{l}/**/*',recursive=True):
        if f.endswith(('.js','.cjs','.json')):F[f'web/node_modules/{l}/'+os.path.relpath(f,f'{N}/{l}')]=open(f).read()
for a,b in dict(plists='plistlib',rotate='logging/handlers',links='urllib/parse',nets='ipaddress',tar='tarfile',boxes='mailbox',ftp='ftplib',mail='smtplib',imap='imaplib',cookies='http/cookies',pages='html/parser').items():F[f'tools/{a}.py']=open(f'{P}/{b}.py').read()
F['tools/__init__.py']='"""Tools of the house."""\n'
H='const assert=require("node:assert");const css=require("./web/css/lib/postcss");\n'
I="import sys,os\nsys.path.insert(0,'.')\n"
A='`web` holds a JavaScript library for style sheets, `tools` a Python package. '
J={
'names':(F,A+'''In the style sheet library: the methods that walk all declarations, all at-rules and all rules, and take a name or a regular expression to choose by, also take an array of names and regular expressions: what fits one of them is given to the callback, each node once. An empty array fits nothing.''',H+'''
const r=css.parse("a{color:red;margin-top:1px;margin-left:2px;top:0}@media x{b{color:blue}}@font-face{top:1}@page{}");
const g=(m,x)=>{const l=[];r[m](x,n=>{l.push(n.prop||n.name||n.selector)});return l.join()};
assert.equal(g("walkDecls",["color",/^margin/,/top$/]),"color,margin-top,margin-left,top,color,top");assert.equal(g("walkDecls",[]),"");assert.equal(g("walkDecls","top"),"top,top");assert.equal(g("walkDecls",/^m/),"margin-top,margin-left");
assert.equal(g("walkAtRules",["page",/^med/]),"media,page");assert.equal(g("walkRules",["b",/z/]),"b");assert.equal(g("walkRules",["a","b"]),"a,b");assert.equal(g("walkAtRules",[]),"");
let n=0;r.walkDecls(()=>{n++});assert.equal(n,6);n=0;r.walkDecls(["color","top"],()=>{n++;return false});assert.equal(n,1)'''),
'level':(F,A+'''In the style sheet library: a warning gets a `level`: 'info', 'warning' or 'error', given in the options of the call that adds it; without one it is 'warning'; any other throws a TypeError `Unknown level: abc`. The method of a result that lists its warnings takes a level and then lists only the warnings of this level; it does so too on the result that is worked out only when it is asked for.''',H+'''
const p=()=>({postcssPlugin:"p",Once(r,{result}){r.first.warn(result,"one",{level:"info"});r.first.warn(result,"two");result.warn("three",{level:"error"})}});
const l=css([p()]).process("a{b:c}",{from:undefined});const t=w=>w.map(x=>x.text).join();
assert.equal(t(l.warnings()),"one,two,three");assert.equal(t(l.warnings("info")),"one");assert.equal(t(l.warnings("warning")),"two");
const r=l.sync();assert.equal(t(r.warnings("error")),"three");assert.equal(r.warnings()[1].level,"warning");assert.equal(r.warnings()[0].level,"info");
assert.throws(()=>r.warn("x",{level:"abc"}),e=>e instanceof TypeError&&e.message==="Unknown level: abc");assert.equal(r.warnings().length,3);assert.equal(css().process("a{}",{from:undefined}).warnings("info").length,0)'''),
'span':(F,A+'''In the style sheet library: the message of its error for faulty style sheets names the place as `file:line:column`. When the error knows where it ends, and that is another place than where it begins, the message names the end too: `a.css:1:3-1:9: Bad value`. Otherwise it stays as it is.''',H+'''
const r=css.parse("a{color:red}",{from:undefined}),d=r.first.first;
assert.equal(d.error("Bad value").message,"<css input>:1:3-1:12: Bad value");assert.equal(d.error("Bad",{word:"red",plugin:"p"}).message,"p: <css input>:1:9-1:12: Bad");
assert.throws(()=>css.parse("a{",{from:"/x/a.css"}),e=>e.message==="/x/a.css:1:1: Unclosed block");
const E=css.CssSyntaxError;assert.equal(new E("m",{line:2,column:4},{line:2,column:4}).message,"<css input>:2:4: m");assert.equal(new E("m",{line:2,column:4},{line:3,column:4},"","f").message,"f:2:4-3:4: m");assert.equal(new E("m").message,"<css input>: m")'''),
'lines':(F,A+'''In the Python package: the log handler that begins a new file when the file has reached a size also takes `maxLines` (last argument, 0: no limit). A record that would make the file hold more than that many lines goes to a new file, with the old ones kept as for the size. A record may have several lines; lines that were in the file before it was opened count; one record that is longer than the limit still goes into an empty file. Both limits may be used together.''',I+'''
import logging,tempfile
from tools import rotate as r
d=tempfile.mkdtemp()
def run(name,msgs,**k):
    p=os.path.join(d,name);h=r.RotatingFileHandler(p,**k);h.setFormatter(logging.Formatter('%(message)s'))
    for m in msgs:h.emit(logging.LogRecord('x',20,'f',1,m,(),None))
    h.close();return [open(q).read() for q in [p]+[p+'.%d'%i for i in range(1,9)] if os.path.exists(q)]
assert run('a','abcde',maxLines=2,backupCount=5)==['e\\n','c\\nd\\n','a\\nb\\n'],run('a2','abcde',maxLines=2,backupCount=5)
open(d+'/b','w').write('1\\n2\\n')
assert run('b','xy',maxLines=3,backupCount=5)==['y\\n','1\\n2\\nx\\n']
assert run('c',['1\\n2','3','4\\n5\\n6','7'],maxLines=2,backupCount=5)==['7\\n','4\\n5\\n6\\n','3\\n','1\\n2\\n']
assert run('d','abc',backupCount=5)==['a\\nb\\nc\\n'] and run('e',['aaaa','b','c'],maxBytes=6,maxLines=9,backupCount=5)==['b\\nc\\n','aaaa\\n']
assert run('f','abcde',maxLines=2,backupCount=1)==['e\\n','c\\nd\\n']
assert run('g','abc',maxLines=2,backupCount=5,delay=True)==['c\\n','a\\nb\\n']'''),
'none':(F,A+'''In the Python package: writing property lists gets the option `skipnone` (False by default). With it entries of dictionaries whose value is None are left out, at every depth and in both formats (XML and binary); a dictionary that holds nothing else is written as an empty one. None in a list stays what it is today.''',I+'''
import io
from tools import plists as p
v={'b':None,'a':{'x':None},'c':[1,{'y':None,'z':2}],'d':'t'};w={'a':{},'c':[1,{'z':2}],'d':'t'}
for f in(p.FMT_XML,p.FMT_BINARY):
    for s in(True,False):
        assert p.dumps(v,fmt=f,skipnone=True,sort_keys=s)==p.dumps(w,fmt=f,sort_keys=s),(f,s)
        assert p.loads(p.dumps(v,fmt=f,skipnone=True,sort_keys=s))==w
    o=io.BytesIO();p.dump(v,o,fmt=f,skipnone=True);assert p.loads(o.getvalue())==w
    try:p.dumps({'a':None})
    except TypeError:pass
    else:assert 0
    assert p.dumps({3:None,'a':1},fmt=f,skipnone=True,skipkeys=True)==p.dumps({'a':1},fmt=f)
assert v['a']=={'x':None}'''),
'query':(F,A+'''In the Python package: the function that makes a query string from a dictionary or pairs takes `skip_none` (last argument, False by default): pairs whose value is None are left out, and so is None inside a sequence when each of its elements becomes a pair of its own. The two functions that read a query string take `max_length` (last argument, None by default): a value that has more characters than that after decoding raises a ValueError `Value too long: name`.''',I+'''
from tools import links as l
assert l.urlencode({'a':None,'b':1,'c':''},skip_none=True)=='b=1&c=' and l.urlencode({'a':None})=='a=None'
assert l.urlencode([('a',[1,None,2]),('b',None),('c','x')],doseq=True,skip_none=True)=='a=1&a=2&c=x' and l.urlencode({'a':[None]},doseq=True)=='a=None'
assert l.urlencode({'a':(1,None)},skip_none=True)=='a=%281%2C+None%29'
assert l.parse_qsl('a=%41%42&b=c',max_length=2)==[('a','AB'),('b','c')] and l.parse_qs('a=1&a=22',max_length=2)=={'a':['1','22']}
for f in(l.parse_qs,l.parse_qsl):
    try:f('a=1&b+c=123',max_length=2)
    except ValueError as e:assert str(e)=='Value too long: b c',e
    else:assert 0
assert l.parse_qsl('a='+'x'*99)==[('a','x'*99)]'''),
}
def make(d,k):
    for f,t in F.items():
        p=os.path.join(d,f);os.makedirs(os.path.dirname(p),exist_ok=True);open(p,'w').write(t)
def check(d,k):
    t=J[k][2];js=t.startswith('const');p=os.path.join(d,'zz_check.'+('cjs' if js else 'py'));open(p,'w').write(t)
    try:r=subprocess.run(['node',p] if js else ['python3',p],cwd=d,capture_output=True,text=True,timeout=8,stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:return 'it never ends'
    finally:os.remove(p)
    return 'ok' if r.returncode==0 else r.stderr[-700:]
