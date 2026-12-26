import {readFileSync} from 'node:fs';
import assert from 'node:assert/strict';

function summarize(rows) {
  const sums={input:0,output:0,correct:0,failures:0,calls:0};
  for(const {attempts} of rows) {
    for(const a of attempts) {
      sums.input+=a.input;sums.output+=a.output;sums.failures+=Number(!a.ok);sums.calls++;
    }
    sums.correct+=Number(attempts.at(-1).ok);
  }
  sums.tokens=sums.input+sums.output;
  sums.perCorrect=sums.correct?sums.tokens/sums.correct:null;
  return sums;
}
function paired(records) {
  const cases=Array.from({length:30},(_,i)=>records.filter(r=>r.i===i));
  function estimate(rows) {
    const file=summarize(rows.filter(t=>t.arm==='file'));
    const goal=summarize(rows.filter(t=>t.arm==='goal'));
    const saving=file.perCorrect&&goal.perCorrect?1-goal.perCorrect/file.perCorrect:null;
    return {file,goal,saving,delta:goal.tokens-file.tokens};
  }
  const scores=estimate(records);
  // Resample whole task IDs, keeping both languages and both arms together.
  let seed=117;
  const sample=()=>{seed=(Math.imul(seed,1664525)+1013904223)>>>0;return cases[Math.floor(seed/2**32*30)];};
  const draws=Array.from({length:5000},()=>estimate(Array.from({length:30},sample).flat()));
  const interval=k=>{
    if(draws.some(d=>d[k]===null)) return null;
    const values=draws.map(d=>d[k]).sort((a,b)=>a-b);
    return [values[124],values[4874]];
  };
  return {...scores,delta95:interval('delta'),saving95:interval('saving'),
    lost:records.filter(r=>!r.attempts.at(-1).ok).map(r=>[r.i,r.lang,r.arm])};
}
for(const file of process.argv.slice(2)) {
  const rows=readFileSync(file,'utf8').trim().split('\n').map(s=>JSON.parse(s));
  assert.equal(rows.length,120);
  const seen=new Set();
  for(const r of rows) {
    assert.ok(Number.isInteger(r.i)&&r.i>=0&&r.i<30);
    assert.ok(['tr','en'].includes(r.lang)&&['file','goal'].includes(r.arm));
    assert.ok(r.attempts.length===1||r.attempts.length===2&&!r.attempts[0].ok);
    for(const a of r.attempts) assert.ok(a.input>0&&a.output>=0&&typeof a.ok==='boolean');
    seen.add([r.i,r.lang,r.arm].join('/'));
  }
  assert.equal(seen.size,120);
  const report={};
  for(const lang of ['en','tr','paired']) report[lang]=paired(rows.filter(r=>lang==='paired'||r.lang===lang));
  console.log(JSON.stringify(report));
}
