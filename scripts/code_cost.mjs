import {invoke} from './checked_code.mjs';
import {answer} from './code_session.mjs';
import assert from 'node:assert/strict';

// Count the text exposed by the JSONL interface in each direction.
// The raw reference exposes only the input to propose and the first body.
export function codeCost(cli) {
  function ledger() {
    return {correct:0,wrong:0,questions:0,failedAttempts:0,
      streams:{input:'',output:'',clarification:'',failures:''},wire:''};
  }
  const arms={raw:ledger(),trace:ledger(),brief:ledger(),dialog:ledger()};
  const line=obj=>JSON.stringify(obj)+'\n';
  function record(t,options,first,decision,passed,followup) {
    const raw=arms.raw;
    raw.streams.input+=line([t.prompt,t.kind]);
    raw.streams[first?'output':'failures']+=line({code:options[0]});
    raw[first?'correct':'wrong']++;
    raw.failedAttempts+=Number(!first);
    for(const mode of ['trace','brief','dialog']) {
      const ledger=arms[mode], s=ledger.streams;
      s.input+=line([t.prompt,t.kind,t.examples]);
      const rounds=[[decision,passed]];
      if(followup) {
        ledger.questions++;
        rounds.push([followup.next,followup.passed]);
      }
      for(const [d,ok] of rounds) {
        const key=d.witness.length?'clarification':d.source&&ok?'output':'failures';
        s[key]+=line(answer(options,d));
        ledger.failedAttempts+=d.attempts.filter(a=>!a.match).length;
        if(mode==='trace'||mode==='brief') ledger.wire+=line(answer(options,d,mode==='trace'));
        if(!d.witness.length) ledger[d.source&&ok?'correct':'wrong']++;
        else if(d===decision && followup)
          s.clarification+=line(mode==='dialog'?followup.answer:[t.prompt,t.kind,[...t.examples,followup.answer]]);
      }
    }
  }
  function count(encoding,text) {
    if(!text) return 0;
    const r=invoke(cli,['tokens',encoding],text);
    assert.equal(r.status,0,r.stderr);
    assert.match(r.stdout.trim(),/^\d+$/);
    return Number(r.stdout);
  }
  function report() {
    const result={};
    for(const [mode,ledger] of Object.entries(arms)) {
      const {streams,wire,...stats}=ledger;
      const costs={};
      for(const encoding of ['cl100k_base','o200k_base']) {
        const fields=Object.fromEntries(Object.entries(streams).map(([k,v])=>[k,count(encoding,v)]));
        // Trace overhead is the difference of whole replies, including
        // all failed checks. Never tokenize fragments of a JSON object.
        fields.tools=mode==='trace'?count(encoding,wire)-count(encoding,arms.brief.wire):0;
        const total=Object.values(fields).reduce((a,b)=>a+b,0);
        costs[encoding]={...fields,total,perCorrect:total/stats.correct};
      }
      result[mode]={...stats,costs};
    }
    assert.equal(result.brief.correct,result.trace.correct);
    assert.equal(result.brief.correct,result.dialog.correct);
    assert.equal(result.brief.correct+result.brief.wrong,100);
    return result;
  }
  return {record,report};
}
