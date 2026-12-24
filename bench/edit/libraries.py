import os,subprocess,glob
N=(os.environ.get('NODE_LIBS') or os.path.expanduser('~/node_modules'))+'/'
F={'package.json':'{"private":true}\n'}
for lib,to in(('semver','versions'),('picomatch','globs'),('ws','sockets'),('source-map-js','maps')):
    for f in glob.glob(N+lib+'/**/*.js',recursive=True):
        F['src/'+to+'/'+os.path.relpath(f,N+lib)]=open(f).read()
    F['src/'+to+'/package.json']=open(N+lib+'/package.json').read()
H='const assert=require("node:assert");const thr=(f,r)=>assert.throws(f,r);\n'
J={
'strict':(F,'''In `src` there are four JavaScript libraries. In the one for version numbers: the question whether a version lies in a range takes the option `strict`. With `strict: true` a range that cannot be read throws the TypeError its class throws, and a version that cannot be read throws a TypeError `Invalid Version: abc`. Without the option it stays false in both cases.''','''
const v=require("./src/versions");
assert.equal(v.satisfies("1.2.3","^1"),true);assert.equal(v.satisfies("1.2.3","a b c"),false);assert.equal(v.satisfies("abc","^1"),false);
thr(()=>v.satisfies("1.2.3","a b c",{strict:true}),TypeError);thr(()=>v.satisfies("abc","^1",{strict:true}),e=>e instanceof TypeError&&/^Invalid Version: abc$/.test(e.message));
assert.equal(v.satisfies("1.2.3","^2",{strict:true}),false);assert.equal(v.satisfies("1.2.3-a","^1.2.3-0",{strict:true,includePrerelease:true}),true);assert.equal(v.satisfies(new v.SemVer("1.5.0"),"^1",{strict:true}),true)'''),
'build':(F,'''In `src` there are four JavaScript libraries. In the one for version numbers: the function that names the kind of difference between two versions returns 'build' (and no longer null) when they differ only in their build metadata. The function that increases a version also takes 'build' as the kind: it sets the build metadata to 1, or, when the last part of it is a number, to one more (`1.0.0+5` becomes `1.0.0+6`, `1.0.0+a.5` becomes `1.0.0+a.6`, `1.0.0+a` becomes `1.0.0+a.1`) and changes nothing else.''','''
const v=require("./src/versions");
assert.equal(v.diff("1.2.3+a","1.2.3+b"),"build");assert.equal(v.diff("1.2.3+a","1.2.3"),"build");assert.equal(v.diff("1.2.3+a","1.2.3+a"),null);assert.equal(v.diff("1.2.3","1.2.4+a"),"patch");
const r=x=>new v.SemVer(x).inc("build").raw;
assert.equal(r("1.0.0+5"),"1.0.0+6");assert.equal(r("1.0.0+a.5"),"1.0.0+a.6");assert.equal(r("1.0.0+a"),"1.0.0+a.1");assert.equal(r("1.0.0"),"1.0.0+1");assert.equal(r("1.0.0-rc.1+9"),"1.0.0-rc.1+10");
assert.equal(v.inc("1.2.3","minor"),"1.3.0");assert.equal(v.inc("1.2.3","nope"),null)'''),
'unique':(F,'''In `src` there are four JavaScript libraries. In the one for version numbers: both functions that sort a list of versions (upwards and downwards) also take an object as their second argument, with `loose` and `unique`; with `unique: true` a version that is there more than once (build metadata counts) stays only once, the first of them. The list itself is changed and returned, as before. A boolean as the second argument still means `loose`.''','''
const v=require("./src/versions");
let l=["2.0.0","1.0.0+b","1.0.0","2.0.0","1.0.0+b"];assert.deepEqual(v.sort([...l]),["1.0.0","1.0.0+b","1.0.0+b","2.0.0","2.0.0"]);
let m=[...l],o=v.sort(m,{unique:true});assert.equal(o,m);assert.deepEqual(m,["1.0.0","1.0.0+b","2.0.0"]);
m=[...l];o=v.rsort(m,{unique:true});assert.equal(o,m);assert.deepEqual(m,["2.0.0","1.0.0+b","1.0.0"]);
assert.deepEqual(v.sort(["=1.0.1","v1.0.0"],true),["v1.0.0","=1.0.1"]);assert.deepEqual(v.sort(["1.2.3beta","1.0.0"],{loose:true}),["1.0.0","1.2.3beta"]);thr(()=>v.sort(["1.2.3beta","1.0.0"],{unique:true}))'''),
'long':(F,'''In `src` there are four JavaScript libraries. In the one that matches file names with patterns: a pattern that is too long is refused with an error that tells the two lengths. The message ends from now on with `: ` and the first 20 characters of the pattern in double quotes, followed by `...`. That holds wherever this error is thrown. The most characters a pattern may have by default is 32768 instead of 65536.''','''
const p=require("./src/globs");
for(const f of [()=>p("a".repeat(30),{maxLength:25}),()=>p.parse("a".repeat(30),{maxLength:25}),()=>p.makeRe("*".repeat(30),{maxLength:25})])thr(f,e=>/exceeds maximum allowed length: 25: "[a*]{20}"\\\\.\\\\.\\\\.$/.test(e.message));
thr(()=>p("a".repeat(32769)),/length: 32768: "a{20}/);assert.equal(p("*.js")("a.js"),true);p("a".repeat(32768))'''),
'index':(F,'''In `src` there are four JavaScript libraries. In the one for web sockets, the readers of the two headers (extensions and subprotocols) throw an error with the index of a character that does not belong there. From now on the message also tells the character as JSON: `Unexpected character "=" at index 3`. The other messages stay.''','''
const e=require("./src/sockets/lib/extension"),s=require("./src/sockets/lib/subprotocol");
const bad=["=","a;=","a,,b","a b","a; b=\\\\"c d","a;b=\\\\"\\\\\\\\é","a;b c","a;b=,",";","a;b=c d;","é"];let n=0;
for(const h of bad)try{e.parse(h)}catch(x){const m=/^Unexpected character (".*") at index (\\\\d+)$/s.exec(x.message);if(m){n++;assert.equal(JSON.parse(m[1]),h[+m[2]],h)}else assert.equal(x.message,"Unexpected end of input")}
assert(n>=8,n);thr(()=>s.parse("a b"),/^SyntaxError: Unexpected character "b" at index 2$/);thr(()=>s.parse(",a"),/^SyntaxError: Unexpected character "," at index 0$/);thr(()=>s.parse(""),/Unexpected end of input/)
const t=require("node:fs").readFileSync("src/sockets/lib/extension.js","utf8");assert(!/Unexpected character at/.test(t))'''),
'vlq':(F,'''In `src` there are four JavaScript libraries. In the one for source maps:
1. the function that encodes a number for the mappings throws a TypeError `not a whole number: 1.5` for a value that is no safe integer;
2. the generator takes the option `skipContent` for its constructor; with it the JSON of the map has no field `sourcesContent`, whatever was set;
3. the generator gets a method `hasSourceContent(source)`, true when content was set for this source (written as given to `setSourceContent`).''','''
const m=require("./src/maps"),q=require("./src/maps/lib/base64-vlq");
assert.equal(q.encode(16),"gB");assert.equal(q.encode(-1),"D");thr(()=>q.encode(1.5),e=>e instanceof TypeError&&e.message==="not a whole number: 1.5");thr(()=>q.encode(NaN),/not a whole number: NaN/);thr(()=>q.encode(undefined),TypeError);
const g=o=>{const g=new m.SourceMapGenerator({file:"o.js",...o});g.addMapping({generated:{line:1,column:0},original:{line:1,column:0},source:"a.js"});g.setSourceContent("a.js","x");return g};
assert.deepEqual(g().toJSON().sourcesContent,["x"]);assert(!("sourcesContent" in g({skipContent:true}).toJSON()));assert(!/sourcesContent/.test(g({skipContent:true}).toString()));
const h=g({sourceRoot:"/r"});assert.equal(h.hasSourceContent("a.js"),true);assert.equal(h.hasSourceContent("b.js"),false);h.setSourceContent("/r/c.js","y");assert.equal(h.hasSourceContent("/r/c.js"),true);h.setSourceContent("/r/c.js",null);assert.equal(h.hasSourceContent("/r/c.js"),false);assert.equal(new m.SourceMapGenerator().hasSourceContent("a.js"),false)'''),
}
def make(d,k):
    for f,t in F.items():
        p=os.path.join(d,f);os.makedirs(os.path.dirname(p),exist_ok=True);open(p,'w').write(t)
def check(d,k):
    # the check runs outside of what the answer may have left behind
    p=os.path.join(d,'zz_check.cjs');open(p,'w').write(H+J[k][2].replace('\\\\','\\'))
    try:r=subprocess.run(['node',p],cwd=d,capture_output=True,text=True,timeout=8,stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:return 'it never ends'
    finally:os.remove(p)
    return 'ok' if r.returncode==0 else r.stderr[-700:]
