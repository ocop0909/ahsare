import {session} from './code_session.mjs';
import {codeCost} from './code_cost.mjs';
import {mkdirSync,readFileSync,writeFileSync,mkdtempSync,rmSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {tmpdir} from 'node:os';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {examples,invoke,run,proposals,withChecker,permitted,validExamples} from './checked_code.mjs';

// Include the exact decisions, not just totals that could hide offsetting
// regressions. Training losses can differ by a rounding bit across CPUs.
if(process.argv[2]==='compare') {
  const reports=['linux','darwin','win32'].map(platform=>
    JSON.parse(readFileSync(join(process.argv[3],'code-'+platform+'.json'),'utf8')));
  for(const report of reports) {
    assert.equal(report.length,4);
    for(const result of report) assert.equal(result.decisions.length,124);
    assert.deepEqual(report,reports[0]);
  }
  console.log('124 decisions agree on all three platforms for each seed and the baseline');
  process.exit(0);
}
const reports=[];
const cost=codeCost(resolve(process.argv[2]));
const cli=resolve(process.argv[2]);
const dir=mkdtempSync(join(tmpdir(),'ahsare-cases-'));
const training=join(examples,'train.txt');
const path=name=>join(examples,name+'.ahs');
const rows=readFileSync(training,'utf8').trim().split(/\r?\n/);
const phrases=new Set(rows.map(s=>s.split('|')[1]));
const probes=[-9,-1,0,3,11];
const held=Array.from({length:65},(_,i)=>i-32).filter(x=>!probes.includes(x));
function metrics() {
  return {tasks:0,parsed:0,checked:0,typed:0,first:0,selected:0,verified:0,
    rejected:0,wrongAccepted:0,attempts:0,ambiguous:0,strictCorrect:0,strictWrong:0};
}
function record(stats,first,selection,passed) {
  stats.tasks++;
  for(const key of ['parsed','checked','typed']) stats[key]+=Number(selection.attempts[0][key]);
  stats.first+=Number(first);
  stats.attempts+=selection.attempts.length;
  if(selection.witness.length) stats.ambiguous++;
  if(selection.source) {
    if(passed) stats.strictCorrect++;
    else stats.strictWrong++;
  }
  if(!selection.firstMatch) stats.rejected++;
  else {
    stats.selected++;
    if(passed) stats.verified++;
    else stats.wrongAccepted++;
  }
}
try {
  const rawCases=run(cli,path('tasks')).replaceAll('\r\n','\n');
  assert.equal(createHash('sha256').update(rawCases).digest('hex'),
    '01ba839315a39a8bed06a213ab27502edc29d5bc0a261b1cd47e1b6271e354ef');
  assert.equal(phrases.size,50);
  const classes=new Set(rows.map(r=>r.split('|')[0]));
  assert.equal(classes.size,10);
  for(const name of classes) assert.equal(rows.filter(r=>r.startsWith(name+'|')).length,5);
  const cases=rawCases.trim().split('\n').map(s=>JSON.parse(s));
  assert.equal(cases.length,100);
  assert.equal(new Set(cases.map(t=>t.prompt)).size,100);
  assert.equal(new Set(cases.map(t=>JSON.stringify([t.examples,t.expected]))).size,100);
  for(const task of cases) {
    assert.deepEqual(task.examples.map(r=>r[0]),probes);
    assert.equal(task.expected.length,held.length);
    for(const clause of task.prompt.split(' sonra ')) {
      assert.equal(phrases.has(clause.slice(2)),task.group===0);
    }
  }
  const followup=run(cli,path('fresh')).replaceAll('\r\n','\n');
  assert.equal(createHash('sha256').update(followup).digest('hex'),
    '44d86b8eb8c1649f0093f1257aefc36d4fd5faa8e2ca2a91222d338bb761cd49');
  const fresh=followup.trim().split('\n').map(s=>JSON.parse(s));
  assert.equal(fresh.length,24);
  const known=new Set(cases.map(t=>JSON.stringify([...t.examples.map(r=>r[1]),...t.expected])));
  for(const t of fresh) {
    const values=new Map([...t.examples,...t.test]);
    assert.equal(values.size,67);
    const signature=JSON.stringify([...probes,...held].map(x=>values.get(x)));
    assert.ok(!known.has(signature));
    known.add(signature);
  }
  const model=join(dir,'model.json');
  for(const seed of ['counts',123,456,789]) {
    const raw=seed==='counts'?run(cli,path('counts'),[training]):run(cli,path('train'),[training,String(seed)]);
    writeFileSync(model,raw);
    if(seed===789) assert.equal(run(cli,path('train'),[training,'789']),raw);
    const candidates=proposals(cli,model,cases);
    for(const options of candidates) assert.equal(new Set(options).size,3);
    if(seed===789) assert.deepEqual(proposals(cli,model,cases),candidates);
    const groups=[metrics(),metrics()], total=metrics();
    const errors=[], decisions=[];
    const oneAnswer={correct:0,wrong:0,unresolved:0};
    withChecker(cli,({choose,evaluate})=>{
      for(const [i,t] of cases.entries()) {
        const options=candidates[i];
        const decision=choose(options,t.kind,t.examples);
        // Only after selection, run on 60 additional points.
        const more=held.map((x,j)=>[x,t.expected[j]]);
        const first=decision.attempts[0].match&&evaluate(options[0],t.kind,more).match;
        const passed=decision.firstMatch===options[0]?first:
          !!decision.firstMatch&&evaluate(decision.firstMatch,t.kind,more).match;
        decisions.push([options[0],decision.source,decision.witness,passed]);
        for(const s of [total,groups[t.group]]) record(s,first,decision,passed);
        let followup;
        if(decision.witness.length) {
          // Explicitly separate simulated user help from autonomous results.
          // Reveal one target, then grade on the other 59 inputs.
          const question=decision.witness[0];
          const answer=more.find(([x])=>x===question);
          assert.ok(answer);
          const next=choose(options,t.kind,[...t.examples,answer]);
          const correct=!!next.source&&evaluate(next.source,t.kind,more.filter(([x])=>x!==question)).match;
          followup={answer,next,passed:correct};
          if(!next.source) oneAnswer.unresolved++;
          else if(correct) oneAnswer.correct++;
          else oneAnswer.wrong++;
        }
        if(seed===789) cost.record(t,options,first,decision,passed,followup);
        if(!passed) errors.push({index:i,prompt:t.prompt,first:options[0],selected:decision.source,witness:decision.witness});
      }
    });
    const extra=metrics();
    const extraErrors=[];
    withChecker(cli,({choose,evaluate})=>{
      for(const [index,t] of fresh.entries()) {
        // A rejected request must not erase the other follow-up tasks.
        let options;
        try { options=proposals(cli,model,[t])[0]; }
        catch(e) {
          if(!/E_TYPE_CONFLICT|E_WORD/.test(e.message)) throw e;
          decisions.push([null,null,[],false]);
          extra.tasks++;
          extra.rejected++;
          extraErrors.push({index,rejected:true});
          continue;
        }
        const decision=choose(options,t.kind,t.examples);
        const first=decision.attempts[0].match&&evaluate(options[0],t.kind,t.test).match;
        const passed=decision.firstMatch===options[0]?first:
          !!decision.firstMatch&&evaluate(decision.firstMatch,t.kind,t.test).match;
        record(extra,first,decision,passed);
        decisions.push([options[0],decision.source,decision.witness,passed]);
        if(decision.source&&!passed) extraErrors.push({index,selected:decision.source});
      }
    });
    assert.equal(extra.strictCorrect+extra.strictWrong+extra.ambiguous+extra.rejected,24);
    const result={seed,total,groups,oneAnswer,extra,decisions,errors,extraErrors};
    if(seed===789) {
      result.tokens=cost.report();
      assert.equal(result.tokens.raw.correct,total.first);
      assert.equal(result.tokens.brief.correct,total.strictCorrect+oneAnswer.correct);
      console.log('Code token report',JSON.stringify(result.tokens));
    }
    reports.push(result);
    const data=JSON.parse(raw);
    console.log(JSON.stringify({seed,before:data.before,after:data.after,total,groups,oneAnswer,errors,extra,extraErrors}));
    assert.deepEqual(groups.map(g=>g.tasks),[50,50]);
    assert.equal(total.typed,100);
    assert.equal(total.ambiguous,oneAnswer.correct+oneAnswer.wrong+oneAnswer.unresolved);
    if(seed!=='counts') {
      assert.ok(total.first>=85 && total.verified>=95);
      assert.equal(total.strictWrong,0);
      assert.ok(total.strictCorrect>=85);
    }
    assert.equal(total.strictCorrect+total.strictWrong+total.ambiguous+total.rejected,100);
    assert.equal(total.verified+total.wrongAccepted+total.rejected,100);
  }
  // Alter only two labels, never the vocabulary or the prompt.
  const swap=join(dir,'swap.txt'),control=join(dir,'control.json');
  writeFileSync(swap,rows.map(row=>row.replace(/^(add|sub)\|/,(_,op)=>
    (op==='add'?'sub':'add')+'|')).join('\n'));
  writeFileSync(control,run(cli,path('train'),[swap,'789']));
  const one=m=>run(cli,path('complete'),[m,'Int','3 ekle']).trim();
  assert.ok(one(model).endsWith('return (x + 3)'));
  assert.ok(one(control).endsWith('return (x - 3)'));
  const two=run(cli,path('complete'),[model,'Int','2 ekle sonra 4 ile çarp']);
  assert.ok(two.trim().endsWith('return ((x + 2) * 4)'));
  const repeated='4 ters farkı hesapla sonra 7 kadar düş sonra 8 ters farkı hesapla';
  const [beam]=proposals(cli,model,[{prompt:repeated,kind:'Int'}]);
  const decision=withChecker(cli,c=>c.choose(beam,'Int',[[-9,2],[-1,10],[0,11],[3,14],[11,22]]));
  assert.ok(decision.source.endsWith('return (8 - ((4 - x) - 7))'));
  assert.ok(withChecker(cli,c=>c.evaluate(decision.source,'Int',[[-12,-1]])).match);
  function rejects(name,args,code) {
    const r=invoke(cli,['run','--interp','--no-return-value',path(name),'--',...args]);
    assert.notEqual(r.status,0);
    assert.ok(r.stderr.includes(code),r.stderr);
  }
  writeFileSync(swap,rows.filter(r=>!r.startsWith('sub|')).join('\n'));
  rejects('train',[swap,'123'],'E_MISSING_CLASS');
  writeFileSync(swap,[...rows,rows[0]].join('\n'));
  rejects('train',[swap,'123'],'E_DUPLICATE');
  for(const [field,code] of [['classes','E_MODEL'],['weights','E_SHAPE']]) {
    const data=JSON.parse(readFileSync(model,'utf8'));
    if(field==='classes') data.classes.reverse();
    else data.weights.pop();
    writeFileSync(control,JSON.stringify(data));
    rejects('complete',[control,'Int','3 ekle'],code);
  }
  assert.equal(permitted('fn apply(x: Int) -> Int:\n    return (x + 1)\nprint(1)','Int'),false);
  assert.equal(permitted('fn apply(x: Int) -> Int:\n    return (x > 1)','Int'),false);
  assert.equal(validExamples([[0,true],[0,false]],'Bool'),false);
  const test='fn apply(x: Int) -> Int:\n    return ';
  withChecker(cli,({choose})=>{
    const candidates=[test+'(x + 1)',test+'(x - 1)',test+'(x * 2)'];
    assert.equal(choose(candidates,'Int',[[0,-1]]).source,candidates[1]);
    assert.equal(choose(candidates,'Int',[[1,8]]).source,null);
    const ambiguous=choose(candidates,'Int',[[1,2]]);
    assert.equal(ambiguous.source,null);
    assert.deepEqual(ambiguous.witness,[0,[1,0]]);
    assert.equal(choose(candidates,'Int',[[1,2],[0,1]]).source,candidates[0]);
  });
  const dialog=session(cli,model,'--dialog');
  const ask=['3 ekle','Int',[[0,3]]];
  assert.deepEqual(dialog(ask),{ask:[-1,[2,4]]});
  assert.throws(()=>dialog([4,7]),/E_ANSWER/);
  assert.throws(()=>dialog([-1,true]),/E_ANSWER/);
  assert.deepEqual(dialog([-1,2]),{code:test+'(x + 3)'});
  assert.deepEqual(dialog(ask),{ask:[-1,[2,4]]});
  assert.deepEqual(dialog(null),{cancelled:true});
  assert.deepEqual(dialog(['3 ekle','Int',[[0,9999]]]),{error:'E_NO_MATCH'});
  const trace=session(cli,model,'--trace')(ask);
  assert.equal(trace.trace.length,3);
  assert.deepEqual(trace.ask,[-1,[2,4]]);
  const bad=join(dir,'invalid.ahs');
  writeFileSync(bad,'fn apply(x: Int) -> Int:\n    return (x +\n');
  const syntax=invoke(cli,['check','--json',bad]);
  assert.ok(!JSON.parse(syntax.stdout).completed_phases.includes('parse'));
  for(const [kind,text,reason] of [
    ['Int','2 büyük mü sonra 5 ekle','E_TYPE_CONFLICT'],
    ['Int','5 büyük mü','E_TYPE_CONFLICT'],['Bool','3 ekle','E_TYPE_CONFLICT'],
    ['Int','5 çalıştır','E_WORD'],['Text','3 ekle','E_TYPE'],
    ['Int','3 ekle 4','E_CONSTANT'],['Int','ekle','E_CLAUSE'],
    ['Int','1 ekle sonra 2 ekle sonra 3 ekle sonra 4 ekle','E_DEPTH']
  ]) {
    rejects('complete',[model,kind,text],reason);
  }
  if(process.argv[3]) {
    mkdirSync(process.argv[3],{recursive:true});
    writeFileSync(join(process.argv[3],'code-'+process.platform+'.json'),JSON.stringify(reports));
  }
} finally { rmSync(dir,{recursive:true,force:true}); }
