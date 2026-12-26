import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import assert from 'node:assert/strict';

const platforms={'linux-x64':'linux','macos-arm64':'darwin','windows-x64':'win32'};
const methods=['single','batch','table'];
const summary={};
let baseline;
for(const [name,os] of Object.entries(platforms)) {
  const result=JSON.parse(readFileSync(join(process.argv[2],name+'.json'),'utf8'));
  assert.equal(result.os,os);
  const rows=result.reports;
  assert.equal(rows.length,10);
  const facts=rows.map(({i,lang,expected,changes,blocked,scores},j)=>{
    assert.equal(i,Math.floor(j/2));
    assert.equal(lang,j%2?'tr':'en');
    assert.equal(blocked,'E_NEVER');
    assert.match(expected,/^[a-f0-9]{64}$/);
    assert.match(changes,/^[a-f0-9]{64}$/);
    for(const m of methods) assert.ok(scores[m].proofs>=6);
    return {i,lang,expected,changes,blocked};
  });
  assert.equal(new Set(facts.map(f=>f.expected)).size,5);
  baseline??=facts;
  assert.deepEqual(facts,baseline);
  const totals=summary[name]={};
  for(const encoder of ['o200k_base','cl100k_base']) {
    const t=totals[encoder]={single:0,batch:0,table:0};
    for(const {scores} of rows) {
      for(const m of methods) {
        const {request,response,total}=scores[m].tokens[encoder];
        assert.ok(Number.isSafeInteger(total)&&request>0&&response>0);
        assert.equal(total,request+response);
        t[m]+=total;
      }
    }
    t.savedPercent=Number((100*(1-t.table/t.single)).toFixed(2));
    t.tableOnlyPercent=Number((100*(1-t.table/t.batch)).toFixed(2));
  }
}
console.log(JSON.stringify(summary,null,2));
