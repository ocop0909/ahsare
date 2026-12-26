// Exercise the complete workflow without relabelling synthetic examples.
import {createHash} from 'node:crypto';
import {writeFileSync,mkdtempSync,realpathSync,rmSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {tmpdir} from 'node:os';
import assert from 'node:assert/strict';
import {evaluate,isolated,partition} from './blind.mjs';
import {train,row} from '../../scripts/intent/engine.mjs';
import {records,domains,project} from './fixture.mjs';
const cli=resolve(process.argv[2]);
const dir=realpathSync(mkdtempSync(join(tmpdir(),'ahsare-seal-')));
const origin='synthetic';
const run=stage=>isolated(()=>evaluate(stage,cli,dir,origin));
const save=(file,data)=>writeFileSync(join(dir,file),data);
try {
  domains.forEach(([name],d)=>project(join(dir,'projects',name),d));
  const rows=[],key=[];
  for(const t of records()) {
    const {lang,project,split,text,kind,target,cutoff}=t;
    const id=t.pair+'-'+lang;
    rows.push({id,lang,project,split,text,origin,family:t.pair,author:project,source:'fixture',permission:'fixture',allowed:true});
    const cap=target?.startsWith('A');
    const change={id:target,guard:cap?'':'gold=true',unit:cap?'count':'TRY',
      from:cap?'n<=80':'total>=500',to:(cap?'n<=':'total>=')+cutoff,preserve:'otherwise'};
    if(split==='test') key.push({id,kind,changes:target?[change]:[],reviewer:'fixture',review:'resolved',reason:'synthetic control'});
  }
  assert.throws(()=>partition(rows,'human'));
  for(const field of ['project','author','family','text']) {
    const clone=structuredClone(rows);
    clone[120][field]=clone[0][field];
    assert.throws(()=>partition(clone,origin),/Split overlap/);
  }
  const gold=key.map(row).join('');
  save('gold.sha256',createHash('sha256').update(gold).digest('hex'));
  save('requests.jsonl',rows.map(row).join(''));
  const model=train(cli);
  save('model.json',model);
  run('freeze');
  save('model.json',model+' ');
  assert.throws(()=>run('predict'),/Frozen inputs changed/);
  save('model.json',model);
  save('gold.jsonl',gold);
  assert.throws(()=>run('predict'),/Withhold/);
  rmSync(join(dir,'gold.jsonl'));
  run('predict');
  assert.throws(()=>run('predict'),/Withhold/);
  save('gold.jsonl',gold);
  const result=run('score');
  assert.equal(result.origin,origin);
  assert.equal(result.scores.en.correct,30);
  assert.equal(result.scores.tr.correct,27);
  for(const s of Object.values(result.scores)) assert(s.pass);
  console.log(JSON.stringify(result));
} finally {rmSync(dir,{recursive:true,force:true});}
