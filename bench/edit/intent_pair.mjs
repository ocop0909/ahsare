// Fixed synthetic data only. Withhold scores and never run generated source.
// Both formats expose exactly the same checked proposal. This isolates the
// cost of delivering the decision, not a model's ability to discover it.
import assert from 'node:assert/strict';
import {mkdtempSync,readFileSync,writeFileSync,mkdirSync,rmSync,appendFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {examples,row} from '../../scripts/intent/engine.mjs';
import {service} from '../../scripts/intent/service.mjs';

const [binary,port,file]=process.argv.slice(2);
assert.ok(binary&&file&&/^\d+$/.test(port));
const dir=mkdtempSync(join(tmpdir(),'ahsare-pair-'));
const root=join(dir,'shop'),source=join(root,'rules.ahs');
const original=readFileSync(join(examples,'shop','rules.ahs'),'utf8').replaceAll('\r\n','\n');
process.env.AHSARE_MEMORY_DIR=join(dir,'mem');
process.env.AHSARE_UNDO_DIR=join(dir,'undo');
process.env.AHSARE_INTENT_DIR=join(dir,'state');
const step=serviceForFixture();
function serviceForFixture() {
  mkdirSync(join(root,'.git'),{recursive:true});
  writeFileSync(source,original);
  writeFileSync(join(root,'intent.json'),readFileSync(join(examples,'shop','intent.json')));
  return service(resolve(binary),root);
}
function job(i) {
  const x=11+i,cut=230+i*5;
  switch(i%6) {
    case 0:return ['SHIP',cut,'set free shipping for gold members to '+cut+' TL','altın üyeler için ücretsiz kargoyu '+cut+' TL yap'];
    case 1:return ['CAP',80+x,'increase capacity by '+x,'kapasiteyi '+x+' artır'];
    case 2:return ['SHIP',500-x,'reduce free shipping for gold members by '+x+' TL','altın üyeler için ücretsiz kargoyu '+x+' TL azalt'];
    case 3:return ['CAP',x-1,'capacity below '+x,'kapasite '+x+' altı'];
    case 4:return ['SHIP',cut+1,'free shipping for gold members above '+cut,'altın üyeler için ücretsiz kargo '+cut+' üzeri'];
    case 5:return ['CAP',80-x,'decrease capacity by '+x,'kapasiteyi '+x+' azalt'];
  }
}
async function complete(prompt,grammar) {
  const r=await fetch('http://127.0.0.1:'+port+'/completion',{method:'POST',redirect:'error',
    headers:{'Content-Type':'application/json'},signal:AbortSignal.timeout(180000),
    body:JSON.stringify({prompt,grammar,n_predict:192,temperature:0,seed:117,cache_prompt:false,stop:['<|im_end|>']})});
  if(!r.ok) throw Error((await r.text()).slice(0,200));
  const result=await r.json();
  assert.ok(result.tokens_evaluated>0&&result.tokens_predicted>=0);
  return result;
}
async function run(i,lang,arm) {
  const [id,n,en,tr]=job(i);
  const request={op:'plan',lang,text:lang==='en'?en:tr,task:[i,arm]};
  const plan=step({...request,task:[i,arm,lang]});
  assert.equal(plan.status,'ready',JSON.stringify(plan));
  const before=id==='SHIP'?'500':'80',expression=id==='SHIP'?'total>=':'n<=';
  const after=original.replace(' '+before+'\n',' '+n+'\n');
  assert.equal(plan.changes[0].to,expression+n);
  const full=arm==='file';
  const template=full?original.replace(' '+before+'\n',' #VALUE#\n').trim():'goal @id:'+id+' '+expression+'#VALUE#';
  const [prefix,suffix]=template.split('#VALUE#');
  const grammar='root ::= '+JSON.stringify(prefix)+' [0-9] [0-9]? [0-9]? [0-9]? '+JSON.stringify(suffix);
  const expected=template.replace('#VALUE#',String(n));
  // Stable placeholders stand in for opaque references in the model-facing
  // interface. Neither client exposes its private one-use write grant.
  const brief={...plan,ref:'current'};
  let prompt='<|im_start|>user\n'+row(request)+row(brief)+
    (full?'Return the entire updated file.\n'+original:'Return the requested goal only.\n')+'<|im_end|>\n<|im_start|>assistant\n';
  const attempts=[];
  for(let trial=0;trial<2;trial++) {
    const reply=await complete(prompt,grammar);
    const ok=reply.content.trim()===expected;
    attempts.push({ok,input:reply.tokens_evaluated,output:reply.tokens_predicted});
    if(ok) break;
    prompt+=reply.content+'<|im_end|>\n<|im_start|>user\nOutput differs from the verified plan. Try once more.<|im_end|>\n<|im_start|>assistant\n';
  }
  if(attempts.at(-1).ok) {
    const auth=step({op:'authorize',ref:plan.ref,revision:plan.revision});
    assert.equal(auth.status,'approved');
    const result=step({op:'apply',grant:auth.grant});
    assert.equal(result.status,'applied',JSON.stringify(result));
    assert.equal(readFileSync(source,'utf8'),after);
    writeFileSync(source,original);
  } else assert.equal(readFileSync(source,'utf8'),original);
  return {i,lang,arm,attempts};
}
try {
  const complete=new Set();
  if(process.env.AHSARE_PAIR_RESUME==='1') {
    for(const line of readFileSync(file,'utf8').trim().split('\n').filter(Boolean)) {
      const {i,lang,arm,attempts}=JSON.parse(line);
      const key=[i,lang,arm].join('/');
      assert.ok(i>=0&&i<30&&['tr','en'].includes(lang)&&['file','goal'].includes(arm));
      assert.ok(!complete.has(key)&&attempts.length>=1&&attempts.length<=2);
      complete.add(key);
    }
  } else writeFileSync(file,'',{flag:'wx',mode:0o600});
  for(let i=0;i<30;i++) {
    for(const lang of i%2?['tr','en']:['en','tr']) {
      const arms=(i+Number(lang==='tr'))%2?['goal','file']:['file','goal'];
      for(const arm of arms) {
        if(!complete.has([i,lang,arm].join('/'))) appendFileSync(file,row(await run(i,lang,arm)));
      }
    }
  }
} finally {rmSync(dir,{recursive:true,force:true});}
