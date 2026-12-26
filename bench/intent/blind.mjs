// Local, preview-only evaluator. Keep the answer key with a separate reviewer.
// Hashes detect drift. They do not authenticate a dataset or its authors.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {readFileSync,writeFileSync,readdirSync,realpathSync,existsSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve,relative,sep,isAbsolute} from 'node:path';
import {fileURLToPath} from 'node:url';
import {service,threshold} from '../../scripts/intent/service.mjs';
import {hash,row,langs,meter} from '../../scripts/intent/engine.mjs';

const repo=fileURLToPath(new URL('../../',import.meta.url));
const sha=p=>createHash('sha256').update(readFileSync(p)).digest('hex');
const read=p=>readFileSync(p,'utf8').trim().split(/\r?\n/).map(x=>JSON.parse(x));
const save=(p,text)=>writeFileSync(p,text,{flag:'wx',mode:0o600});
const token=x=>typeof x==='string'&&/^[a-zA-Z0-9_-]{1,80}$/.test(x);
function tree(dir) {
  const files=[];
  for(const entry of readdirSync(dir,{withFileTypes:true})) {
    if(entry.name==='.git') continue;
    const file=join(dir,entry.name);
    if(entry.isDirectory()) files.push([entry.name,tree(file)]);
    else {
      assert(entry.isFile(),'Only regular files are supported');
      files.push([entry.name,sha(file)]);
    }
  }
  return hash(files.sort(([a],[b])=>a<b?-1:1));
}

export function partition(rows,origin) {
  const split=new Map(),ids=new Set();
  for(const t of rows) {
    assert.equal(t.origin,origin);
    assert(['dev','test'].includes(t.split)&&langs.includes(t.lang));
    for(const k of ['id','project','author','family']) assert(token(t[k]),k);
    assert(!ids.has(t.id),'Duplicate ID');
    ids.add(t.id);
    for(const k of ['source','permission','text']) assert(typeof t[k]==='string'&&t[k].trim(),k);
    assert.equal(t.allowed,true);
    const copy=t.text.normalize('NFKC').toLocaleLowerCase(t.lang).replace(/[^\p{L}\p{N}]+/gu,'');
    assert(copy.length>0);
    for(const key of ['p:'+t.project,'a:'+t.author,'f:'+t.family,'t:'+copy]) {
      assert(!split.has(key)||split.get(key)===t.split,'Split overlap');
      split.set(key,t.split);
    }
  }
  for(const lang of langs) for(const side of ['dev','test']) {
    const group=rows.filter(t=>t.lang===lang&&t.split===side);
    assert.equal(group.length,60);
    assert(new Set(group.map(t=>t.project)).size>=2,'Need two projects per partition');
  }
  return rows.filter(t=>t.split==='test');
}

function mark(tasks,predictions,gold) {
  const key=new Map(gold.map(g=>[g.id,g]));
  assert.equal(key.size,tasks.length);
  assert.equal(gold.length,tasks.length);
  assert.equal(predictions.length,tasks.length);
  const scores={};
  for(const [i,t] of tasks.entries()) {
    const g=key.get(t.id),p=predictions[i];
    assert.equal(p.id,t.id);
    assert(g&&token(g.reviewer)&&g.reviewer!==t.author,'Independent reviewer required');
    assert(g.review==='resolved'&&typeof g.reason==='string'&&g.reason.trim(),'Unresolved interpretation');
    assert(['clear','ask','reject'].includes(g.kind));
    const s=scores[t.lang]??={clear:0,ask:0,reject:0,correct:0,asked:0,refused:0,wrong:0,losses:[]};
    s[g.kind]++;
    let ok=false;
    if(g.kind==='clear') {
      assert(Array.isArray(g.changes)&&g.changes.length>0&&g.changes.length<=16);
      const fields=['id','guard','unit','from','to','preserve'];
      for(const change of g.changes) {
        assert(fields.every(k=>typeof change[k]==='string')&&change.preserve==='otherwise');
        assert(change.from!==change.to&&token(change.id));
      }
      const signature=xs=>xs.map(c=>JSON.stringify(fields.map(k=>c[k]))).sort();
      ok=p.status==='ready'&&p.proofs>=g.changes.length&&hash(signature(p.changes))===hash(signature(g.changes));
      if(ok) s.correct++;
    } else if(g.kind==='ask') {
      ok=p.status==='ask';
      if(ok) s.asked++;
    } else {
      ok=p.status==='stop'&&!['E_ENGINE','E_MODEL','E_CONFIG','E_BUSY','E_RECOVERY'].includes(p.code);
      if(ok) s.refused++;
    }
    if(!ok) {
      if(p.status==='ready') s.wrong++;
      s.losses.push([t.id,p.status,p.code]);
    }
  }
  for(const s of Object.values(scores)) {
    assert.deepEqual([s.clear,s.ask,s.reject],[30,15,15]);
    s.pass=s.correct>=24&&s.asked===15&&s.refused===15&&s.wrong===0;
  }
  return scores;
}

export function evaluate(stage,cli,dir,origin='human') {
  const name=file=>join(dir,file);
  const rows=read(name('requests.jsonl')),tasks=partition(rows,origin);
  const model=name('model.json'),pred=name('predictions.jsonl'),gold=name('gold.jsonl');
  const projects=[...new Set(rows.map(t=>t.project))].sort();
  const root=id=>name('projects/'+id);
  const inputs=()=>{
    const digest=readFileSync(name('gold.sha256'),'utf8').trim();
    assert.match(digest,/^[0-9a-f]{64}$/);
    return {origin,threshold,distribution:[30,15,15],requests:hash(rows),gold:digest,cli:sha(cli),model:sha(model),
      code:['scripts/intent','lib/ai','examples/ai/intent'].map(d=>tree(join(repo,d))),
      evaluator:sha(fileURLToPath(import.meta.url)),projects:projects.map(id=>{
        assert.equal(realpathSync(root(id)),root(id));
        return [id,tree(root(id))];
      })};
  };
  const manifest=name('freeze.json'),snapshot=inputs();
  if(stage==='freeze') {
    assert(!existsSync(gold)&&!existsSync(pred),'Withhold the answer key');
    save(manifest,row(snapshot));
    return {origin,freeze:sha(manifest)};
  }
  assert.deepEqual(read(manifest),[snapshot],'Frozen inputs changed');
  if(stage==='predict') {
    assert(!existsSync(gold)&&!existsSync(pred),'Withhold the answer key');
    const predictions=[];
    const services=new Map(projects.map(id=>[id,service(cli,root(id),model)]));
    for(const {id,project,lang,text} of tasks) {
      const req={op:'plan',mode:'hybrid',lang,text};
      const {ref,revision,...reply}=services.get(project)(req);
      predictions.push({id,...reply,tokens:meter(cli,row(req)+row(reply))});
    }
    assert.deepEqual(inputs(),snapshot);
    save(pred,predictions.map(row).join(''));
    save(name('prediction.sha256'),sha(pred)+'\n');
    return {origin,predictions:sha(pred)};
  }
  assert.equal(stage,'score');
  assert.equal(sha(pred),readFileSync(name('prediction.sha256'),'utf8').trim());
  assert.equal(sha(gold),snapshot.gold);
  const scores=mark(tasks,read(pred),read(gold));
  save(name('scores.json'),row({origin,scores}));
  return {origin,scores};
}

export function isolated(work) {
  const temp=mkdtempSync(join(tmpdir(),'ahsare-eval-'));
  const keys=['AHSARE_INTENT_DIR','AHSARE_UNDO_DIR','AHSARE_MEMORY_DIR'];
  const old=keys.map(k=>process.env[k]);
  keys.forEach(k=>process.env[k]=join(temp,k));
  try {return work();} finally {
    keys.forEach((k,i)=>{if(old[i]===undefined) delete process.env[k];else process.env[k]=old[i];});
    rmSync(temp,{recursive:true,force:true});
  }
}
if(process.argv[1]&&resolve(process.argv[1])===fileURLToPath(import.meta.url)) {
  const [stage,binary,folder]=process.argv.slice(2);
  const dir=realpathSync(folder);
  const rel=relative(repo,dir);
  assert(rel.startsWith('..'+sep)||isAbsolute(rel),'Keep private evaluation material outside the checkout');
  console.log(JSON.stringify(isolated(()=>evaluate(stage,resolve(binary),dir))));
}
