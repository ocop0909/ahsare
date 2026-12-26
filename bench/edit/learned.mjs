// Cost of the same model-suggested, caller-checked changes over two
// native CLI reply formats. Every write and undo is confined to a copy.
import {spawnSync} from 'node:child_process';
import {mkdirSync,readFileSync,writeFileSync,mkdtempSync,rmSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {tmpdir} from 'node:os';
import assert from 'node:assert/strict';
import {run,examples,invoke} from '../../scripts/checked_code.mjs';

const cli=resolve(process.argv[2]);
const dir=mkdtempSync(join(tmpdir(),'ahsare-goal-cost-'));
const cwd=join(dir,'project');
const target=join(cwd,'code_limits.ahs');
const original=readFileSync(new URL('../../lib/ai/code_limits.ahs',import.meta.url),'utf8').replaceAll('\r\n','\n');
const env={...process.env,AHSARE_UNDO:'1',AHSARE_JIT:'0',AHSARE_PYTHON:'0',
  AHSARE_MEMORY_DIR:join(dir,'memory'),AHSARE_UNDO_DIR:join(dir,'undo')};
function call(args,input='') {
  const r=spawnSync(cli,args,{input,env,cwd,timeout:30000,encoding:'utf8'});
  if(r.error) throw r.error;
  assert.ok(!r.signal);
  return r;
}
function tokens(encoding,text) {
  const r=invoke(cli,['tokens',encoding],text);
  assert.equal(r.status,0,r.stderr);
  assert.match(r.stdout.trim(),/^\d+$/);
  return Number(r.stdout);
}
function experiment(goals,incompatible,json) {
  const streams={input:'',output:'',tools:'',clarification:'',failures:''};
  let verified=0,failed=0;
  const revisions=[];
  for(const [i,{request,goal,n}] of goals.entries()) {
    const retry=i%6===0;
    streams.input+=retry?'CODE_HIGH n en çok 799\n':request;
    function exchange(source,apply='',bad=false) {
      const args=['change','-','--strict',...(json?['--json']:[]),...(apply?['--apply',apply]:['--diff'])];
      const r=call(args,source);
      const message='ahsare '+args.join(' ')+'\n'+source;
      const reply=(r.stdout+r.stderr).replaceAll('\r\n','\n');
      if(bad) {
        assert.notEqual(r.status,0);
        assert.match(reply,/E_PRESERVE .*true->false/);
        streams.failures+=message+reply;
        failed++;
        return;
      }
      assert.equal(r.status,0,reply);
      streams.output+=message;
      streams.tools+=reply;
      return reply;
    }
    if(retry) {
      exchange(incompatible,'',true);
      assert.equal(readFileSync(target,'utf8'),original);
      streams.clarification+='Çağıranı koruyacak yeni sınır?\n'+n+'\n';
    }
    const preview=exchange(goal);
    assert.equal(readFileSync(target,'utf8'),original);
    const revision=json?JSON.parse(preview).revision:preview.split(' ')[0];
    assert.match(revision,/^[0-9a-f]{16}$/);
    if(json) assert.equal(JSON.parse(preview).proofs,2);
    else assert.match(preview,/proved=2 /);
    revisions.push(revision);
    const receipt=exchange(goal,revision);
    assert.ok(receipt.includes(revision));
    assert.equal(readFileSync(target,'utf8'),original.replace('n <= 999','n <= '+n));
    verified++;
    // Fixture reset after grading is outside the task.
    const undo=call(['undo']);
    assert.equal(undo.status,0,undo.stderr);
    assert.equal(readFileSync(target,'utf8'),original);
  }
  assert.equal(verified,30);
  assert.equal(failed,5);
  const costs={};
  for(const encoding of ['cl100k_base','o200k_base']) {
    const fields=Object.fromEntries(Object.entries(streams).map(([k,v])=>[k,tokens(encoding,v)]));
    const total=Object.values(fields).reduce((a,b)=>a+b,0);
    costs[encoding]={...fields,total,perCorrect:total/verified};
  }
  return {verified,failed,costs,revisions};
}
try {
  mkdirSync(join(cwd,'.git'),{recursive:true});
  writeFileSync(target,original);
  writeFileSync(join(cwd,'caller.ahs'),'import "code_limits"\n# @id C\nfn check_old(n: Int) -> Bool:\n    return code_upper(n) and n <= 875\n');
  const model=join(dir,'order.json');
  writeFileSync(model,run(cli,join(examples,'order_train.ahs'),[join(examples,'order.txt'),'789','order']));
  function suggest(n) {
    const request='CODE_HIGH n en çok '+n+'\n';
    const goal=run(cli,join(examples,'suggest.ahs'),[model,'CODE_HIGH','n','en çok',String(n)]).replaceAll('\r\n','\n');
    assert.equal(goal,'goal @id:CODE_HIGH n<='+n+'\n');
    return {request,goal,n};
  }
  const goals=Array.from({length:30},(_,i)=>suggest(890+i));
  const incompatible=suggest(799).goal;
  const json=experiment(goals,incompatible,true),text=experiment(goals,incompatible,false);
  assert.deepEqual(json.revisions,text.revisions);
  console.log(JSON.stringify({json,text}));
} finally { rmSync(dir,{recursive:true,force:true}); }
