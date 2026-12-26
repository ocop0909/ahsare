import {expandTable} from './table.mjs';
import {join} from 'node:path';
import {readFileSync,writeFileSync,renameSync,unlinkSync,realpathSync} from 'node:fs';
import {spawnSync} from 'node:child_process';
import assert from 'node:assert/strict';
import {fileURLToPath} from 'node:url';
import {project} from '../../bench/intent/fixture.mjs';
import {service} from './service.mjs';
import {mcp} from '../intent.mjs';
import {ahs,invoke,inspect,checked,row,langs,meter,issue,messages} from './engine.mjs';
import {privateStore,snapshotFiles} from './state.mjs';

const read=file=>readFileSync(file,'utf8');
const write=(file,text)=>writeFileSync(file,text);
const ready=r=>{assert.equal(r.status,'ready',JSON.stringify(r));return r;};
const denied=(r,code)=>{assert.equal(r.code,code,JSON.stringify(r));assert.ok(!r.revision&&!r.grant);};
const authorize=(step,r)=>step({op:'authorize',ref:r.ref,revision:r.revision});
function commit(step,r) {
  const a=authorize(step,ready(r));
  assert.equal(a.status,'approved',JSON.stringify(a));
  const req={op:'apply',grant:a.grant};
  const applied=step(req);
  assert.equal(applied.status,'applied',JSON.stringify(applied));
  denied(step(req),'E_AUTH');
}
function adapter(step,req) {
  const msg={id:1,method:'tools/call',params:{name:'ahsare_intent',arguments:req}};
  return JSON.parse(mcp(step,msg).result.content[0].text);
}
function serviceProcess(cli,root,channel,req) {
  const script=fileURLToPath(new URL('../intent.mjs',import.meta.url));
  const result=spawnSync(process.execPath,[script,cli,root,channel],
    {input:row(req),timeout:30000,encoding:'utf8'});
  assert.equal(result.status,0,result.stderr);
  return JSON.parse(result.stdout);
}

export function projectChecks(cli,dir) {
  const root=join(dir,'workflow'),other=join(dir,'other');
  const {glossary}=project(root,0);
  project(other,1);
  const local=service(cli,root),peer=service(cli,other);
  const gate=join(root,'gates.ahs'),cap=join(root,'caps.ahs'),terms=join(root,'intent.json');
  const gate0=read(gate),cap0=read(cap),terms0=read(terms);
  const reset=()=>{write(cap,cap0);write(gate,gate0);};
  const en='Set delivery for gold members to 300',tr='Altın üyeler için teslimat 300 yap';
  const base={op:'plan',lang:'en',text:en};
  const translate={...base,lang:'tr',text:tr};
  const plan=ready(local(base));
  assert.equal(ready(local(translate)).revision,plan.revision);
  assert.deepEqual(plan.changes[0].tests,[[299,false,false],[300,false,true],[301,false,true],[499,false,true],[500,true,true],[501,true,true]]);
  const table=ready(adapter(local,{...translate,format:'table'}));
  assert.deepEqual(expandTable(table),{...plan,ref:table.ref});
  const required=meter(cli,row(table));
  denied(local({...base,format:'table',budget:required-1}),'E_BUDGET');
  ready(local({...base,format:'table',budget:required}));
  denied(local({...base,format:'invalid'}),'E_REQUEST');
  table.rows[0].pop();
  assert.throws(()=>expandTable(table),/E_TABLE/);
  const eq=[
    'set delivery for gold members to 300','set delivery to 300 only for gold members',
    'set delivery to 300 for gold members','only for gold members set delivery to 300',
    'for gold members set delivery to 300','change delivery for gold members to 300',
    'reduce delivery for gold members by 40%','lower delivery for gold members by 200',
    'lower delivery for gold members from 500 to 300','delivery for gold members at least 300',
    'altın üyeler için teslimat 300 yap','altın üyeler için teslimat 300 olsun',
    'sadece altın üyeler için teslimat 300 yap','yalnız altın üyeler için teslimat 300 yap',
    'yalnızca altın üyeler için teslimat 300 yap','altın üyeler için teslimat sınırını 300 yap',
    'altın üyeler için teslimat %40 azalt','altın üyeler için teslimat 200 düşür',
    'altın üyeler için teslimat 500 liradan 300 liraya çek','altın üyeler için teslimat 300 ve üzeri'
  ];
  for(const [i,text] of eq.entries()) {
    const r=ready(local({op:'plan',lang:i<10?'en':'tr',text}));
    assert.equal(r.revision,plan.revision);
    assert.equal(r.model_calls,0);
  }
  for(const lang of langs) {
    const isTr=lang==='tr';
    const ask={op:'plan',lang,text:isTr?'teslimat 300 yap':'set delivery to 300'};
    const q=local(ask);
    assert.equal(q.status,'ask');
    const answer={op:'answer',lang,ref:q.ref,answer:isTr?'sadece altın üyeler':'only gold members'};
    denied(peer(answer),'E_ANSWER');
    denied(local({...answer,answer:'guest'}),'E_ANSWER');
    assert.equal(ready(local(answer)).revision,plan.revision);
    denied(local(answer),'E_ANSWER');
    const cancel=local(ask);
    assert.equal(local({op:'cancel',ref:cancel.ref}).status,'cancelled');
    denied(local({...answer,ref:cancel.ref}),'E_ANSWER');
    const stale=local(ask);
    write(cap,cap0.replace('80','90'));
    denied(local({...answer,ref:stale.ref}),'E_STALE');
    reset();
  }
  const bad={...base,budget:1};
  const shortage=local(bad);
  denied(shortage,'E_BUDGET');
  assert.equal(shortage.minimum,shortage.extra+1);
  assert.ok(shortage.missing.includes('changes')&&shortage.missing.includes('proofs'));
  const fits=ready(local({...base,budget:shortage.minimum}));
  assert.equal(meter(cli,row(fits)),shortage.minimum);
  denied(local({...base,budget:shortage.minimum-1}),'E_BUDGET');
  denied(local({...base,text:'reduce delivery for gold members by 35 TL; delete'}),'E_GRAMMAR');
  denied(local({...base,text:'change delivery for gold members from 600 to 300'}),'E_OLD');
  denied(local({...base,text:'increase capacity by 1.5'}),'E_AMOUNT');
  denied(local({...base,text:'lower delivery for gold members from 500 to 600'}),'E_DIRECTION');
  denied(local({...base,text:'increase capacity by 999999999'}),'E_RANGE');
  denied(local({...base,text:'reduce capacity by 1%'}),'E_FRACTION');
  const neverBeforeModel=service(cli,root,join(dir,'does-not-exist'));
  for(let i=0;i<20;i++) {
    const value=100+i;
    const r=neverBeforeModel({...base,mode:'model',text:'set delivery for gold members to '+value});
    denied(r,'E_NEVER');
    const supported=ready(neverBeforeModel({...base,mode:'hybrid',text:'set delivery for gold members to '+(value+100)}));
    assert.equal(supported.model_calls,0);
  }
  assert.equal(read(gate),gate0);
  // A refusal in the second file must leave the entire batch unchanged.
  denied(local({...base,text:['set capacity to 99','set delivery for gold members to 150']}),'E_NEVER');
  assert.equal(read(cap),cap0);assert.equal(read(gate),gate0);
  const multi=ready(local({...base,text:['set capacity to 99',en]}));
  commit(local,multi);
  assert.equal(read(cap),cap0.replace('80','99'));
  assert.equal(read(gate),gate0.replace('500','300'));
  reset();
  const relative={...base,text:'reduce capacity by 3'};
  commit(local,local(relative));
  assert.equal(read(cap),cap0.replace('80','77'));
  assert.equal(local(relative).status,'already_applied');
  assert.equal(local({...relative,lang:'tr',text:'kapasite 3 azalt'}).status,'already_applied');
  assert.equal(local({...relative,text:'lower capacity by 3'}).status,'already_applied');
  assert.equal(read(cap),cap0.replace('80','77'));
  ready(local({...relative,task:'intentional'}));
  assert.equal(local({...base,text:'set capacity to 77'}).status,'unchanged');
  reset();
  const discount={...base,text:'reduce delivery for gold members by 20%'};
  commit(local,local(discount));
  assert.equal(local({...translate,text:'altın üyeler için teslimat %20 azalt'}).status,'already_applied');
  assert.equal(read(gate),gate0.replace('500','400'));
  ready(local({...base,text:'reduce delivery for gold members by 20'}));
  reset();
  const edit=serviceProcess(cli,root,'editor',base);
  const instruction={op:'authorize',ref:edit.ref,revision:edit.revision};
  denied(adapter(local,instruction),'E_AUTH');
  denied(local(instruction,'editor'),'E_AUTH');
  denied(local({...instruction,revision:'00'}),'E_AUTH');
  const approved=serviceProcess(cli,root,'cli',instruction);
  const apply={op:'apply',grant:approved.grant};
  denied(adapter(peer,apply),'E_AUTH');
  assert.equal(adapter(local,apply).status,'applied');
  denied(adapter(local,apply),'E_AUTH');
  assert.equal(read(gate),gate0.replace('500','300'));
  reset();
  const replaySafe={...base,task:'new'};
  const policy=join(root,'ahsare.never'),policy0=read(policy);
  for(const [file,before,after] of [[cap,cap0,cap0.replace('80','79')],[policy,policy0,policy0.replace('199','198')],[terms,terms0,terms0.replace('capacity','size')]]) {
    const proposal=ready(local(replaySafe)),auth=authorize(local,proposal);
    write(file,after);
    denied(local({op:'apply',grant:auth.grant}),'E_STALE');
    write(file,before);
    denied(local({op:'apply',grant:auth.grant}),'E_AUTH');
    assert.equal(read(gate),gate0);
  }
  const one=ready(local({op:'plan',text:'set capacity to 90'}));
  const two=ready(peer({op:'plan',text:'set capacity to 90'}));
  assert.deepEqual([one.changes[0].id,two.changes[0].id],['A0','A1']);
  const cfg=structuredClone(glossary);
  const duplicate=join(root,'similar.ahs');
  cfg.ALT=cfg.A0;
  write(terms,JSON.stringify(cfg));
  for(let i=0;i<20;i++) {
    write(duplicate,cap0.replace('A0','ALT').replace('cap(','similar'+i+'('));
    const r=local({op:'plan',text:'set capacity to 90'});
    assert.equal(r.status,'ask',JSON.stringify(r));
    assert.deepEqual(r.choices.map(c=>c.id),['A0','ALT']);
    assert.equal(read(cap),cap0);
  }
  write(duplicate,cap0);
  assert.equal(local({op:'plan',text:'set capacity to 90'}).status,'stop');
  unlinkSync(duplicate);write(terms,terms0);
  for(let i=0;i<20;i++) {
    const moved=join(root,'rule'+i+'.ahs');
    renameSync(cap,moved);write(moved,cap0.replace('cap(','renamed'+i+'('));
    const r=ready(local({op:'plan',text:'set capacity to 90'}));
    assert.equal(r.changes[0].id,'A0');
    renameSync(moved,cap);reset();
  }
  return {equivalent:eq.length,renamed:20,ties:20,neverRejected:20,neverAllowed:20,oneUse:true};
}

export function groupChecks(cli,dir) {
  const root=join(dir,'groups');
  project(root,0);
  const gate=join(root,'gates.ahs'),original=read(gate),step=service(cli,root);
  // Only the fixed, local fixture is executed. Exercise both branches on
  // both sides of each cutoff, including equality, after a real write.
  const test=join(dir,'guard.ahs');
  for(let n=300;n<320;n++) {
    const lang=n%2?'en':'tr';
    const text=lang==='en'?'set delivery for gold members to '+n:'altın üyeler için teslimat '+n+' yap';
    const r=ready(step({op:'plan',lang,text}));
    assert.equal(r.changes[0].guard,'gold=true');
    commit(step,r);
    assert.equal(read(gate),original.replace('500',String(n)));
    write(test,read(gate)+'\nfn main():\n    for x in ['+[n-1,n,n+1,499,500,501].join(',')+']:\n        assert not gate(false,x), "group"\n        assert gate(true,x)==(x>='+n+'), "boundary"\n    print("ok")\n');
    assert.equal(invoke(cli,['run','--interp','--all-checks','--no-return-value',test]).trim(),'ok');
    write(gate,original);
  }
  return {writes:20,guardCases:240};
}

export function dependentChecks(cli,dir) {
  const root=join(dir,'dependent');
  project(root,0);
  const cap=join(root,'caps.ahs'),partner=join(root,'partner.ahs'),terms=join(root,'intent.json');
  const glossary=JSON.parse(read(terms));
  glossary.P={unit:'count',terms:{en:['partner'],tr:['ortak']}};
  write(terms,JSON.stringify(glossary));
  write(partner,'# @id P\nfn partner(n: Int) -> Bool:\n    return n <= 80\n');
  write(join(root,'consumer.ahs'),'import "caps"\nimport "partner"\n# @id BOTH\nfn mismatch(n: Int) -> Bool:\n    return (cap(n) and not partner(n)) or (partner(n) and not cap(n))\n');
  const before=[read(cap),read(partner)],step=service(cli,root);
  const req={op:'plan',text:'set capacity to 90'};
  for(const text of [req.text,[req.text,'set partner to 91']]) {
    const r=step({...req,text});
    denied(r,'E_PRESERVE');
    assert.match(r.witness,/mismatch/);
    assert.deepEqual([read(cap),read(partner)],before);
  }
  const both=ready(step({...req,text:[req.text,'set partner to 90']}));
  assert.ok(both.proofs>=3);
  commit(step,both);
  assert.deepEqual([read(cap),read(partner)],before.map(s=>s.replace('80','90')));
  assert.equal(step({op:'plan',lang:'tr',text:['ortak 90 yap','kapasite 90 yap']}).status,'already_applied');
  return {blocked:2,accepted:1,replay:'already_applied'};
}

export function memoryChecks(cli,dir) {
  const root=join(dir,'memoryProject');
  project(root,0);
  const step=service(cli,root);
  const cap=join(root,'caps.ahs'),cap0=read(cap);
  const child=join(root,'child.ahs'),parent=join(root,'parent.ahs');
  write(child,'import "caps"\n# @id CHILD\nfn child(n: Int) -> Bool:\n    return cap(n) and n <= 70\n');
  write(parent,'import "child"\n# @id PARENT\nfn parent(n: Int) -> Bool:\n    return child(n)\n');
  assert.deepEqual(step({op:'impact',from:'PARENT',to:'A0'}).path,['PARENT','CHILD','A0']);
  const bad=step({op:'plan',text:'set capacity to 65'});
  denied(bad,'E_PRESERVE');
  assert.match(bad.witness,/n=66 .*child.*cap/);
  const near=step({op:'plan',text:'set capacity to 65',suggest:true});
  denied(near,'E_PRESERVE');
  assert.equal(near.witness,bad.witness);
  assert.equal(near.suggestion.to,'n<=70');
  assert.equal(near.ref,undefined);
  assert.equal(read(cap),cap0);
  ready(step({op:'plan',text:'set capacity to 70'}));
  let full='',delta='',last=step({op:'context'});
  for(let i=0;i<20;i++) {
    write(cap,cap0.replace('80',String(90+i)));
    const next=serviceProcess(cli,root,'editor',{op:'context',baseline:last.baseline});
    const all=step({op:'context'});
    assert.deepEqual(next.rows.map(r=>r.id).sort(),['A0','CHILD','PARENT']);
    assert.equal(next.baseline,all.baseline);
    const previous=new Map(last.rows.map(r=>[r.id,r]));
    for(const r of next.rows) previous.set(r.id,r);
    assert.deepEqual([...previous.values()],all.rows);
    full+=row(all);delta+=row(next);
    last=all;
  }
  assert.equal(step({op:'context',baseline:last.baseline}).rows.length,0);
  write(join(root,'cycle.ahs'),'# @id LOOP\nfn looped(n: Int) -> Bool:\n    return looped(n)\n');
  const cycle=step({op:'impact',from:'LOOP',to:'A0'});
  assert.deepEqual(cycle.cyclic,['LOOP']);assert.ok(cycle.unknown.includes('LOOP'));
  return {handoffs:20,misremembered:0,full:meter(cli,full),delta:meter(cli,delta)};
}

export function cooperation(cli,dir) {
  const root=join(dir,'together');
  project(root,0);
  const step=service(cli,root);
  const cap=join(root,'caps.ahs'),gate=join(root,'gates.ahs'),shared=join(root,'shared.ahs');
  const originals=[read(cap),read(gate)];
  const reset=()=>{write(cap,originals[0]);write(gate,originals[1]);};
  const snapshot=()=>[read(cap),read(gate)];
  const commands=i=>['set capacity to '+(90+i),'set delivery for gold members to '+(300+i)];
  const request=(text,task)=>({op:'plan',text,task});
  write(shared,'import "caps"\nimport "gates"\n# @id BOTH\nfn both(n: Int) -> Bool:\n    return cap(n) and gate(true,n)\n');
  for(let i=0;i<15;i++) {
    const [a,b]=commands(i).map(text=>ready(step(request(text,'conflict'))));
    const r=step({op:'compare',left:a.ref,right:b.ref});
    assert.equal(r.status,'conflict');assert.deepEqual(r.overlap,['BOTH']);
    assert.deepEqual(snapshot(),originals);
  }
  unlinkSync(shared);
  for(let i=0;i<15;i++) {
    const [x,y]=commands(i);
    const [a,b]=[x,y].map(text=>ready(step(request(text,'forward'))));
    assert.equal(step({op:'compare',left:a.ref,right:b.ref}).status,'independent');
    commit(step,a);
    denied(authorize(step,b),'E_STALE');
    commit(step,step(request(y,'forward')));
    const first=snapshot();
    reset();
    commit(step,step(request(y,'reverse')));
    commit(step,step(request(x,'reverse')));
    assert.deepEqual(snapshot(),first);
    assert.deepEqual(first,[originals[0].replace('80',String(90+i)),originals[1].replace('500',String(300+i))]);
    reset();
  }
  // Recreate process interruption at every boundary of the two-file write.
  // Immutable snapshots are the ones prepared from the native preview.
  const store=privateStore(realpathSync(root));
  const multi=ready(step(request(commands(0),'recover')));
  const record=store.get('plan-'+multi.ref);
  const proof=checked(inspect(cli,realpathSync(root)),record.plans);
  const files=snapshotFiles(root,proof.edits);
  assert.equal(files.length,2);
  for(const count of [0,1,2]) {
    store.put('journal',{request:record.request,files,committed:false});
    for(const entry of files.slice(0,count)) write(join(root,entry.path),entry.after);
    denied(step(request(commands(0),'new')),'E_RECOVERY');
    const recovered=serviceProcess(cli,root,'cli',{op:'recover'});
    assert.equal(recovered.status,'restored');
    assert.equal(recovered.restored.length,count);
    assert.deepEqual(snapshot(),originals);
  }
  store.put('journal',{request:record.request,files,committed:false});
  write(cap,originals[0]+'\n# other writer\n');
  denied(step({op:'recover'}),'E_RECOVERY');
  assert.equal(read(cap),originals[0]+'\n# other writer\n');
  reset();
  assert.equal(step({op:'recover'}).status,'restored');
  for(const entry of files) write(join(root,entry.path),entry.after);
  store.put('journal',{request:record.request,files,committed:true});
  assert.equal(step({op:'recover'}).status,'committed');
  assert.equal(step(request(commands(0),'recover')).status,'already_applied');
  return {conflicts:15,independent:15,restored:[0,1,2],protectedExternal:true};
}

export function questions(cli) {
  const cases=Array.from({length:25},(_,n)=>['infer',[['>=',n],['>',n]],[]]);
  const replies=ahs(cli,'decide',cases);
  replies.forEach((v,n)=>assert.deepEqual(v.question.best,[n,1]));
  const candidates=Array.from({length:16},(_,i)=>['>=',i]);
  const rounds={};
  for(const mode of ['first','best']) {
    let todo=candidates.map(([,n])=>({n,examples:[]}));
    let count=0;
    while(todo.length) {
      const results=ahs(cli,'decide',todo.map(t=>['infer',candidates,t.examples]));
      const next=[];
      results.forEach((v,i)=>{
        const t=todo[i];
        if(v.candidates.length===1) {assert.equal(v.candidates[0][1],t.n);return;}
        const x=v.question[mode][0];
        t.examples.push([x,x>=t.n]);
        assert.ok(t.examples.length<=16);
        next.push(t);count++;
      });
      todo=next;
    }
    rounds[mode]=count/16;
  }
  assert.ok(rounds.best<rounds.first);
  const mutant=ahs(cli,'decide',Array.from({length:20},(_,i)=>['edges','>=',400,i+1]));
  for(const [i,tests] of mutant.entries()) assert.ok(tests.some(([x,,v])=>(x>i+1)!==v));
  return {distinguished:25,rounds,mutants:mutant.length};
}

export function diagnostics(cli,dir) {
  const root=join(dir,'errors');
  project(root,0);
  const step=service(cli,root);
  const counts={};
  for(const lang of langs) {
    const tr=lang==='tr';
    const examples=[
      ['set unknown to 3','bilinmeyen 3 yap'],['increase capacity by 1.5','kapasite 1,5 artır'],
      ['capacity above 10','kapasite 10 üzeri'],['reduce capacity by 90','kapasite 90 azalt'],
      ['set capacity to 4%','kapasite %4 yap'],['reduce capacity by 1%','kapasite %1 azalt'],
      ['change capacity from 70 to 60',"kapasite 70'ten 60'a çek"],['do not set capacity to 1','kapasite 1 yapma'],
      ['set delivery for gold members to 100','altın üyeler için teslimat 100 yap'],
      ['x'.repeat(513),'x'.repeat(513)],
      ['set capacity to -2','kapasite -2 yap'],
      ['set capacity to 25 TL','kapasite 25 TL yap'],
      ['reduce capacity by 101%','kapasite %101 azalt'],
      ['lower capacity from 80 to 90',"kapasite 80’den 90’a indir"],
      ['set capacity to 1/2','kapasite 1/2 yap'],
      ['change capacity from 60 to 70',"kapasite 60’tan 70’e çek"],
      ['set capacity to 40; delete','kapasite 40 yap; sil'],
      ['set delivery for gold members to 150','altın üyeler için teslimat 150 yap'],
      ['set capacity to 20 except gold','altın hariç kapasite 20 yap'],
      ['set capacity to 9999999999','kapasite 9999999999 yap']
    ];
    let full='',small='';
    const repaired=[0,0];
    for(const pair of examples) {
      const req={op:'plan',lang,text:pair[Number(tr)]};
      const verbose=step(req),compact=step({...req,compact:true});
      assert.equal(verbose.status,'stop',JSON.stringify(verbose));
      assert.ok(Array.isArray(compact),JSON.stringify(compact));
      assert.equal(compact[0],verbose.code);
      assert.equal(compact[2],verbose.message);
      assert.equal(compact[3],verbose.witness);
      // A scripted client is given an explicit replacement by the fixture.
      // Check transport parity only. This does not measure human repair rates.
      for(const [i,reply] of [verbose,compact].entries()) {
        const code=Array.isArray(reply)?reply[0]:reply.code;
        const shipping=code==='E_NEVER';
        const text=shipping?(tr?'altın üyeler için teslimat 300 yap':'set delivery for gold members to 300'):
          (tr?'kapasite 70 yap':'set capacity to 70');
        const result=ready(step({...req,text,compact:Boolean(i)}));
        assert.equal(result.changes[0].to,shipping?'total>=300':'n<=70');
        repaired[i]++;
      }
      full+=row(verbose);small+=row(compact);
    }
    counts[lang]={full:meter(cli,full),compact:meter(cli,small),repaired};
  }
  for(const code of Object.keys(messages)) assert.notEqual(issue('en',code).message,issue('tr',code).message);
  return counts;
}
