import os,subprocess,sys
P=os.path.dirname(os.__file__)
M=dict(args='argparse',conf='configparser',stats='statistics',diff='difflib',tables='csv',words='shlex',dates='calendar',wrap='textwrap',graph='graphlib',shell='cmd',names='fnmatch',text='string',events='sched',fractions='fractions',opts='optparse',mail='mailcap' if os.path.exists(P+'/mailcap.py') else 'netrc')
F={f'kit/{a}.py':open(f'{P}/{b}.py').read() for a,b in M.items()};F['kit/__init__.py']='"""Tools of the house."""\n'
I="import sys;sys.path.insert(0,'.')\n"
J={
'choice':(F,'''In the package `kit`: when the value of a command line argument is not one of the allowed choices (in the newer of the two command line parsers), the error message ends with `, did you mean 'start'?` if one of the choices that are texts is close to it: the closest one, found with the close-match search that is also in the package. Without a close one the message stays as it is.''',I+'''
from kit import args as a
import io,contextlib
def e(v,ch,**k):
    p=a.ArgumentParser(prog="p",exit_on_error=False);p.add_argument("x",choices=ch,**k)
    f=io.StringIO()
    with contextlib.redirect_stderr(f):
        try:p.parse_args([v])
        except (a.ArgumentError,SystemExit) as x:return f.getvalue()+str(x)
    assert 0
assert "invalid choice: 'stat' (choose from 'start', 'stop'), did you mean 'start'?" in e("stat",["start","stop"]),e("stat",["start","stop"])
assert "did you" not in e("qqq",["start","stop"]) and "(choose from 1, 2)" in e("7",[1,2],type=int)
p=a.ArgumentParser();s=p.add_subparsers();s.add_parser("build");p.parse_args(["build"])'''),
'close':(F,'''In the package `kit`: the search for the close matches of a word takes a last argument `ignore_case=False`; with True, upper and lower case make no difference, and the matches come back as they were given. Asking for 0 matches gives an empty list instead of an error; a negative number stays an error.''',I+'''
from kit.diff import get_close_matches as g
assert g("APPEL",["ape","Apple","peach"],ignore_case=True)==["Apple","ape"] and g("APPEL",["ape","Apple"])==[] and g("appel",["ape","apple"])==["apple","ape"] and g("a",["a"],0)==[] and g("a",["a"],n=1,cutoff=.6)==["a"]
try:g("a",["a"],-1);assert 0
except ValueError:pass'''),
'marked':(F,'''In the package `kit`: the calendar that writes HTML gets an attribute `marked`, empty by default, with the numbers of days. The cell of such a day has the class `marked` after the class of its weekday (`<td class="mon marked">5</td>`). Days that belong to no month are never marked.''',I+'''
from kit import dates as d
c=d.HTMLCalendar();x=c.formatmonth(2024,2);assert "marked" not in x;c.marked={5,0};y=c.formatmonth(2024,2)
assert '<td class="mon marked">5</td>' in y and y.count("marked")==1 and y.replace(" marked","")==x and not d.HTMLCalendar().marked
c=d.LocaleHTMLCalendar(locale="C");c.marked=[6];assert '<td class="tue marked">6</td>' in c.formatmonth(2024,2)'''),
'percent':(F,'''In the package `kit`: when a setting of a configuration file is read as a float, a value such as `12.5%` or `12.5 %` is accepted and gives 0.125. That holds for the parser and for its section objects. Other values behave as before.''',I+'''
from kit import conf as c
p=c.RawConfigParser();p.read_string("[a]\\nx=12.5%\\ny=50 %\\nz=3.5\\nw=abc\\nv=%\\n")
assert p.getfloat("a","x")==.125 and p["a"].getfloat("y")==.5 and p.getfloat("a","z")==3.5 and p["a"].getfloat("q",7)==7 and p.getfloat("a","q",fallback=None) is None and p.get("a","x")=="12.5%"
for k in"wv":
    try:p.getfloat("a",k);assert 0
    except ValueError:pass'''),
'header':(F,'''In the package `kit`: the guess whether a sample of a table with separators begins with a header row looks at up to 50 data rows instead of 20, and is False when the sample has no data row at all (only one line).''',I+'''
from kit import tables as t
s=t.Sniffer();assert s.has_header("name,age\\nal,3\\nbo,5\\ncy,8\\n") is True and s.has_header("name,age\\n") is False
r="title,age\\n"+"".join(f"n{i:03},{i%9}\\n" for i in range(30))
q=r+"".join(f"n{i:03},x\\n" for i in range(30));assert s.has_header(r) is True
calls=[0];real=t.reader
class R:
    def __init__(self,*a):self.r=real(*a)
    def __iter__(self):return self
    def __next__(self):calls[0]+=1;return next(self.r)
t.reader=R;s.has_header("name,age\\n"+"".join(f"n{i:03},{i%9}\\n" for i in range(90)));assert 50<=calls[0]-1<=52,calls'''),
'status':(F,'''In the package `kit`: in the newer of the two command line parsers,
1. the message about missing arguments says how many there are: `the following arguments are required (2): a, b`;
2. the exit status after an error is taken from a class attribute `error_status` of the parser, 2 by default;
3. subparsers use the `error_status` that was set on the instance of the parser they were added to.''',I+'''
from kit import args as a
import io,contextlib
def e(p,v):
    f=io.StringIO()
    with contextlib.redirect_stderr(f):
        try:p.parse_args(v)
        except SystemExit as x:return x.code,f.getvalue()
p=a.ArgumentParser(prog="p");p.add_argument("a");p.add_argument("b");r=e(p,[]);assert r[0]==2 and "p: error: the following arguments are required (2): a, b" in r[1],r
class Q(a.ArgumentParser):error_status=5
q=Q();q.add_argument("a");assert e(q,[])[0]==5 and "required (1): a" in e(q,[])[1]
p=a.ArgumentParser();p.error_status=9;s=p.add_subparsers().add_parser("go");s.add_argument("z");assert e(p,["go"])[0]==9 and e(p,["no"])[0]==9
p=a.ArgumentParser();s=p.add_subparsers().add_parser("go");s.add_argument("z");assert e(p,["go"])[0]==2'''),
}
def make(d,k):
    for f,t in F.items():
        os.makedirs(os.path.dirname(f'{d}/{f}'),exist_ok=True);open(f'{d}/{f}','w').write(t)
def check(d,k):
    try:r=subprocess.run([sys.executable,'-c',J[k][2]],cwd=d,capture_output=True,text=True,timeout=8,stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:return 'it never ends'
    return 'ok' if r.returncode==0 else r.stderr.strip()[-300:]
