import {examples,run} from './checked_code.mjs';
import {spawn} from 'node:child_process';
import {mkdirSync,readFileSync,writeFileSync,mkdtempSync,rmSync,rmdirSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {tmpdir} from 'node:os';
import assert from 'node:assert/strict';

const cli=resolve(process.argv[2]);
const dir=mkdtempSync(join(tmpdir(),'ahsare-contracts-'));
const root=join(dir,'project');
const path=name=>join(root,name);
const wrapper=fileURLToPath(new URL('./guarded_change.mjs',import.meta.url));
const original=readFileSync(new URL('../lib/ai/code_limits.ahs',import.meta.url),'utf8');
const env={...process.env,AHSARE_MEMORY_DIR:join(dir,'memory'),AHSARE_UNDO_DIR:join(dir,'undo')};
const target=path('code_limits.ahs'), other=path('other.ahs'), callers=path('caller.ahs');
const shadow='# @id OTHER\nfn code_upper(n: Int) -> Bool:\n    return n <= 888\n';
const contracts='import "code_limits"\n'+Array.from({length:20},(_,i)=>
  '\n# @id C'+i+'\nfn call'+i+'(n: Int) -> Bool:\n    return code_upper(n) and n <= '+(856+i)+'\n').join('');
function verify(text) {
  for(const [file,expected] of [[target,text],[other,shadow],[callers,contracts]])
    assert.deepEqual(readFileSync(file),Buffer.from(expected));
}
const goals=new Map();
function start(action,lo,revision) {
  return new Promise((ok,fail)=>{
    const p=spawn(process.execPath,[wrapper,cli,root,action,...revision?[revision]:[]],{env});
    let stdout='',stderr='';
    p.on('error',fail);
    p.stdout.on('data',v=>stdout+=v);
    p.stderr.on('data',v=>stderr+=v);
    p.stdin.on('error',e=>{ if(e.code!=='EPIPE') fail(e); });
    p.stdin.end(goals.get(lo)??'');
    p.on('close',status=>ok({status,stdout,stderr,lo}));
  });
}
function success(r) {
  assert.equal(r.status,0,r.stderr);
  return JSON.parse(r.stdout);
}
function rejected(r,...codes) {
  assert.notEqual(r.status,0);
  assert.equal(r.stdout,'');
  const reason=JSON.parse(r.stderr);
  assert.ok(codes.includes(reason.error),r.stderr);
  return reason;
}
async function preview(lo) {
  const result=success(await start('preview',lo));
  assert.equal(result.proofs,21);
  assert.equal(result.strict,true);
  assert.equal(result.files,1);
  assert.deepEqual(result.edits,[{id:'CODE_HIGH',kind:'threshold',line:3,path:'code_limits.ahs',
    old:'    return n <= 999',new:'    return n <= '+(lo-1)}]);
  verify(original);
  return result.revision;
}
try {
  mkdirSync(path('.git'),{recursive:true});
  writeFileSync(target,original);
  writeFileSync(other,shadow);
  writeFileSync(callers,contracts);
  const model=join(dir,'order.json');
  writeFileSync(model,run(cli,join(examples,'order_train.ahs'),[join(examples,'order.txt'),'789','order']));
  const suggest=(id,field,phrase,n)=>run(cli,join(examples,'suggest.ahs'),[model,id,field,phrase,String(n)]);
  for(const lo of [800,900,950]) {
    const goal=suggest('CODE_HIGH','n','en çok',lo-1);
    assert.equal(goal.trim(),'goal @id:CODE_HIGH n<='+(lo-1));
    goals.set(lo,goal);
  }
  assert.throws(()=>suggest('CODE_HIGH\ngoal','n','en çok',899),/E_NAME/);
  assert.throws(()=>suggest('CODE_HIGH','n>','en çok',899),/E_NAME/);
  assert.throws(()=>suggest('CODE_HIGH','n','en çok',-2),/E_RANGE/);
  goals.set('op',suggest('CODE_HIGH','n','en az',899));
  rejected(await start('preview','op'),'E_GOAL');
  const failure=rejected(await start('preview',800),'E_PRESERVE');
  assert.match(failure.message,/n=8\d\d .*true->false .*call\d+/);
  verify(original);
  const first=await preview(900), second=await preview(950);
  const external=original+'\n# external change\n';
  writeFileSync(target,external);
  rejected(await start('apply',900,first),'E_STALE');
  verify(external);
  writeFileSync(target,original);
  const lock=path('.ahsare-change.lock');
  mkdirSync(lock);
  rejected(await start('apply',900,first),'E_BUSY');
  rmdirSync(lock);
  verify(original);
  const race=await Promise.all([start('apply',900,first),start('apply',950,second)]);
  assert.equal(race.filter(r=>r.status===0).length,1,JSON.stringify(race));
  const winner=race.find(r=>r.status===0), loser=race.find(r=>r.status!==0);
  assert.equal(success(winner).applied,winner.lo===900?first:second);
  const blocked=rejected(loser,'E_BUSY','E_STALE');
  rejected(await start('apply',loser.lo,loser.lo===900?first:second),'E_STALE');
  verify(original.replace('<= 999','<= '+(winner.lo-1)));
  const undo=await start('undo');
  assert.equal(undo.status,0,undo.stderr);
  verify(original);
  console.log(JSON.stringify({unchangedCallers:20,wrongModule:0,restored:true,
    incompatible:failure.message,stale:true,writers:2,accepted:1,blocked:blocked.error}));
} finally { rmSync(dir,{recursive:true,force:true}); }
