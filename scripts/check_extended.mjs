import {mkdirSync,readFileSync,writeFileSync,mkdtempSync,rmSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {tmpdir} from 'node:os';
import {createHash} from 'node:crypto';
import assert from 'node:assert/strict';
import {isDeepStrictEqual} from 'node:util';
import {examples,invoke,run,proposals,withChecker,permitted} from './checked_code.mjs';

const read = file=>JSON.parse(readFileSync(file,'utf8'));
if(process.argv[2]==='compare') {
  const [linux,mac,win]=['linux','darwin','win32'].map(os=>read(join(process.argv[3],'extended-'+os+'.json')));
  assert.deepEqual(mac,linux);
  assert.deepEqual(win,linux);
  console.log('Extended predictions, generated outputs and mismatches agree on all three platforms');
  process.exit(0);
}
const cli=resolve(process.argv[2]);
const dir=mkdtempSync(join(tmpdir(),'ahsare-order-'));
const src=name=>join(examples,name);
const base=join(dir,'base.json');
const report={};
const models={};
const digest=text=>createHash('sha256').update(text).digest('hex');
const requests=rows=>rows.map(r=>JSON.stringify(r)).join('\n')+'\n';
function predict(mode,rows) {
  const answers=run(cli,src('structured.ahs'),[models[mode],base],requests(rows));
  const sources=answers.trim().split('\n').map(s=>JSON.parse(s));
  assert.equal(sources.length,rows.length);
  return sources;
}

// Validate the complete grammar before writing a generated function to disk.
function safe(source,req) {
  assert.ok(typeof source==='string' && source.length<=300 && !source.includes('\r'));
  const [head,body,...extra]=source.split('\n    return ');
  assert.ok(body && !body.includes('\n') && !extra.length);
  if(req[0]==='pair') {
    const [,a,b]=req;
    assert.ok(/^[a-z]+$/.test(a)&&/^[a-z]+$/.test(b)&&a!==b);
    const [left,op,right,...rest]=body.split(' ');
    assert.ok(!rest.length&&['-','<','>'].includes(op));
    assert.deepEqual([left,right].sort(),[a,b].sort());
    assert.equal(head,'fn apply('+a+': Int, '+b+': Int) -> '+(op==='-'?'Int':'Bool')+':');
  } else if(req[0]==='if') {
    assert.equal(head,'fn apply(x: Int) -> Int:');
    assert.match(body,/^(0|-?[1-9]\d{0,2}) if x (?:>|<|>=|<=) (0|-?[1-9]\d{0,2}) else (0|-?[1-9]\d{0,2})$/);
  } else {
    assert.equal(req[0],'map');
    assert.equal(head,'fn apply(xs: List) -> List:');
    assert.ok(body.startsWith('[')&&body.endsWith(' for x in xs]'));
    assert.ok(permitted('fn apply(x: Int) -> Int:\n    return '+body.slice(1,-' for x in xs]'.length),'Int'));
  }
}

function score(name,rows,sources) {
  const file=join(dir,'batch.ahs');
  const functions=[],calls=[];
  for(const [i,row] of rows.entries()) {
    safe(sources[i],row.req);
    functions.push(sources[i].replace('fn apply(','fn task'+i+'('));
    const expr=row.inputs.map(args=>'task'+i+'('+args.map(v=>JSON.stringify(v)).join(',')+')');
    calls.push('    print(json_encode(['+expr.join(',')+']))');
  }
  writeFileSync(file,functions.join('\n\n')+'\n\nfn main():\n'+calls.join('\n')+'\n');
  const check=invoke(cli,['check','--json',file]);
  assert.equal(check.status,0,check.stderr+check.stdout.slice(-600));
  const info=JSON.parse(check.stdout);
  assert.ok(info.completed_phases.includes('check')&&info.counts.errors===0);
  assert.equal(info.declarations.functions.filter(fn=>fn.name!=='main' && !fn.uses.length).length,rows.length);
  const actual=run(cli,file).trim().split('\n').map(line=>JSON.parse(line));
  assert.equal(actual.length,rows.length);
  const errors=[];
  let passed=0,tests=0;
  for(const [i,row] of rows.entries()) {
    assert.equal(actual[i].length,row.expected.length);
    tests+=row.expected.length;
    passed+=row.expected.filter((v,j)=>isDeepStrictEqual(v,actual[i][j])).length;
    if(!isDeepStrictEqual(row.expected,actual[i])) errors.push({index:i,...row,source:sources[i],actual:actual[i]});
  }
  const metrics={tasks:rows.length,correct:rows.length-errors.length,tests,passed};
  report[name]={...metrics,errors,sources,actual};
  console.log(name,JSON.stringify(metrics));
  if(errors.length&& !name.startsWith('bag')) console.error(JSON.stringify(errors.slice(0,2)));
  return metrics;
}

function external() {
  const ops=['subtract','gt','lt'];
  const reqs=Array.from({length:6},(_,i)=>['pair',...(i%2?['b','a']:['a','b']),'a '+ops[i%3]+' b']);
  const predictions={};
  const hashes={order:'201be8f79b923b01b265fc2a0a3814b5c124a6928dcefb4c8b3c5678fcab6fe0',
    bag:'17f0fd56c4f017bc9bec339fa95b006cc3cf3d111f59036db71d071247531794'};
  for(const mode of ['order','bag']) {
    predictions[mode]=predict(mode,reqs);
    assert.equal(digest(requests(predictions[mode])),hashes[mode]);
  }
  const gold=read(src('external.json'));
  const rows=reqs.map((req,i)=>{
    const project=i<3?'ramda':'lodash';
    const cases=gold[project][ops[i%3]];
    return {project,req,inputs:cases.map(([a,b])=>i%2?[b,a]:[a,b]),expected:cases.map(c=>c[2])};
  });
  for(const mode of ['bag','order']) {
    const result=score(mode+'External',rows,predictions[mode]);
    assert.equal(result.tests,14);
    if(mode==='order') assert.equal(result.correct,6);
  }
}

// Separate probe with the verbatim task descriptions. Unsupported prompts
// should be visible in the report, never replaced with a normalized request.
function descriptions() {
  const cases=readFileSync(src('descriptions.jsonl'),'utf8').trim().split(/\r?\n/).map(line=>JSON.parse(line));
  assert.equal(cases.length,6);
  report.descriptions=cases.map(req=>{
    try {
      return {req,source:predict('order',[req])[0]};
    } catch(e) {
      if(!e.message.includes('E_PAIR')) throw e;
      return {req,rejected:'E_PAIR'};
    }
  });
  const rejected=report.descriptions.filter(r=>r.rejected).length;
  console.log('Original descriptions rejected:',rejected,'of',cases.length);
  assert.equal(rejected,6,'Newly supported descriptions require external grading');
}

function pairs() {
  const names=['price tax','amount limit','total fee','income cost','score target','left right','credit debit','x y','a b','first second'];
  const rows=[];
  for(const [i,group] of names.entries()) {
    const [a,b]=group.split(' ');
    for(const [op,calc] of [['eksi',(x,y)=>x-y],['küçüktür',(x,y)=>x<y],['büyüktür',(x,y)=>x>y]]) {
      for(const reverse of [false,true]) {
        const inputs=[[-7,2],[0,0],[11,-4],[i,3+i]];
        const expected=inputs.map(([x,y])=>reverse?calc(y,x):calc(x,y));
        const phrase=[reverse?b:a,op,reverse?a:b].join(' ');
        rows.push({req:['pair',a,b,phrase],inputs,expected});
      }
    }
  }
  for(const mode of ['bag','order']) {
    const result=score(mode+'Pairs',rows,predict(mode,rows.map(r=>r.req)));
    assert.equal(result.correct,mode==='bag'?30:60);
  }
}

function thresholds() {
  const rules=[['üstünde',(x,n)=>x>n],['altında',(x,n)=>x<n],['en az',(x,n)=>x>=n],['en çok',(x,n)=>x<=n]];
  const rows=Array.from({length:30},(_,i)=>{
    const [word,predicate]=rules[i%4], n=i===29?999:i===0?-999:(i-15)*31;
    const yes=i+1,no=0-i;
    const inputs=[[n-1],[n],[n+1]];
    return {req:['if',word,n,yes,no],inputs,expected:inputs.map(([x])=>predicate(x,n)?yes:no)};
  });
  assert.equal(score('thresholds',rows,predict('order',rows.map(r=>r.req))).passed,90);
}

function maps() {
  const ops=[['ekle',(x,n)=>x+n],['çıkar',(x,n)=>x-n],['ile çarp',(x,n)=>0+x*n],
    ['en az olsun',Math.max],['en çok olsun',Math.min],['ters fark',(x,n)=>n-x],
    ['mutlak farkı al',(x,n)=>Math.abs(x-n)]];
  const rows=Array.from({length:30},(_,i)=>{
    const [word,calc]=ops[i%ops.length], n=i-15;
    const inputs=[[[]],[[i-10]],[[n,n,-5,0,10,-5]]];
    return {req:['map',n+' '+word],inputs,expected:inputs.map(([xs])=>xs.map(x=>calc(x,n)))};
  });
  assert.equal(score('maps',rows,predict('order',rows.map(r=>r.req))).passed,90);
}

function limits() {
  const values=[-999,-998,-100,-10,-1,0,1,10,100,998,999];
  const results=proposals(cli,base,values.map(v=>({kind:'Int',prompt:v+' ekle'})));
  withChecker(cli,c=>values.forEach((v,i)=>{
    const source=results[i][0];
    assert.ok(c.inspect(source,'Int').checked);
    assert.ok(c.evaluate(source,'Int',[[-1,v-1],[0,v],[1,v+1]]).match);
  }));
  report.limits=results;
  for(const x of ['-1000','1000','-0','01','+1','-','0 0','1.2','99999999999999999999999999999']) {
    const r=invoke(cli,['run','--interp','--no-return-value',src('complete.ahs'),'--',base,'Int',x+' ekle']);
    assert.ok(r.status!==0&&/E_RANGE|E_CONSTANT|E_WORD/.test(r.stderr),r.stderr);
    assert.ok(!permitted('fn apply(x: Int) -> Int:\n    return (x + '+x+')','Int'));
  }
  for(const row of [['pair','a','a','a eksi a'],['pair','a','b','a eksi a'],['pair','a','x)','a eksi x)'],
    ['pair','a','b','a eksi c'],['if','en az',1000,1,0],['map','2 büyük mü'],['if','sil',2,1,0]]) {
    assert.throws(()=>predict('order',[row]),/E_NAME|E_PAIR|E_RANGE|E_TYPE_CONFLICT|E_WORD/);
  }
}

try {
  writeFileSync(base,run(cli,src('train.ahs'),[src('train.txt'),'789']));
  for(const mode of ['order','bag']) {
    models[mode]=join(dir,mode+'.json');
    const raw=run(cli,src('order_train.ahs'),[src('order.txt'),'789',mode]);
    writeFileSync(models[mode],raw);
    const state=JSON.parse(raw);
    assert.equal(state.samples,30);
    assert.equal(state.weights.flat().length,690);
    assert.ok(state.after<state.before);
  }
  const serialized=readFileSync(models.order,'utf8');
  for(const [field,code] of [['weights',/E_SHAPE/],['classes',/E_MODEL/],['ordered',/E_MODEL/]]) {
    const bad=JSON.parse(serialized);
    if(field==='weights') bad.weights.pop();
    if(field==='classes') bad.classes.reverse();
    if(field==='ordered') bad.ordered=1;
    writeFileSync(models.order,JSON.stringify(bad));
    assert.throws(()=>predict('order',[['if','üstünde',0,1,2]]),code);
  }
  writeFileSync(models.order,serialized);
  external();
  descriptions();
  pairs();
  thresholds();
  maps();
  limits();
  if(process.argv[3]) {
    mkdirSync(process.argv[3],{recursive:true});
    writeFileSync(join(process.argv[3],'extended-'+process.platform+'.json'),JSON.stringify(report));
  }
} finally { rmSync(dir,{recursive:true,force:true}); }
