import {asTable} from './table.mjs';
import {resolve} from 'node:path';
import {realpathSync} from 'node:fs';
import {hash,fail,issue,langs,inspect,rank,extract,checked,ahs,meter,row} from './engine.mjs';
import {locked,privateStore,uid,applyPlan,recover} from './state.mjs';
import {context,graph} from './context.mjs';

const modes=['rule','hybrid','model'];
const ttl=15*60*1000;
const planKey=plan=>[plan.id,plan.field,plan.guard,plan.operator,plan.old,plan.value,plan.unit];
// Smallest tested confidence with no accepted development errors across
// three initializations. The grammar must also agree with the prediction.
export const threshold=0.65;
// Decimal references have stable token counts in the two supported BPEs.
// Actual one-use grants retain the full random 128 bits.
const reference=()=>BigInt('0x'+uid()).toString().slice(-32).padStart(32,'0');
// A rejected edit must never turn into an approved or silently altered
// request. Search toward the old cutoff and report only a checked example.
// Non-monotone policies can hide other answers. No optimality claim.
function alternative(p,plan) {
  let safe=plan.old,blocked=plan.value,verified=false;
  while(Math.abs(safe-blocked)>1) {
    const value=Math.floor((safe+blocked)/2);
    try {
      const probe=checked(p,[{...plan,value}]);
      if(!probe.strict||probe.edits.length!==1||!(probe.proofs>=1)) return null;
      safe=value;
      verified=true;
    } catch(e) {
      if(!['E_PRESERVE','E_NEVER'].includes(e.reason)) return null;
      blocked=value;
    }
  }
  return verified?{id:plan.id,guard:plan.guard,to:plan.field+plan.operator+safe,unit:plan.unit}:null;
}

function propose(p,req,model,store,finish) {
  const {lang}=req,mode=req.mode??'rule';
  if(!modes.includes(mode)||!['plan','answer'].includes(req.op)) fail('E_REQUEST');
  if(req.format!==undefined&&!['full','table'].includes(req.format)) fail('E_REQUEST');
  const texts=Array.isArray(req.text)?req.text:[req.text];
  if(!texts.length||texts.length>16||texts.some(t=>typeof t!=='string')) fail('E_REQUEST');
  const plans=[],review=[];
  for(const [index,text] of texts.entries()) {
    let parsed;
    try {parsed=extract(p,lang,text,mode!=='rule');}
    catch(e) {e.index=index;throw e;}
    const {candidates,alternate}=parsed;
    const ambiguous=candidates.length>1;
    const needs=ambiguous||candidates[0].status==='ask';
    let selected=candidates[0];
    if(needs) {
      const choices=candidates.map(c=>{
        const rule=p.rules.find(r=>r.id===c.id);
        return {id:c.id,scope:rule.scope?.[lang]??[],term:rule.terms[lang][0],guard:c.guard};
      });
      const response=req.answers?.[index];
      if(!response) {
        const ref=reference();
        const code=ambiguous?'E_AMBIGUOUS':'E_SCOPE';
        const question={...issue(lang,code),status:'ask',choices,ref,index,model_calls:0};
        return finish(question,()=>store.put('question-'+ref,{version:p.version,index,req,expires:Date.now()+ttl}));
      }
      const clean=response.toLowerCase().trim().replace(/^(only |sadece |yalnızca )/u,'');
      const matches=choices.map((choice,j)=>({choice,j})).filter(({choice})=>
        response===choice.id||choice.scope.includes(clean)||choice.term===clean);
      if(matches.length!==1) fail('E_ANSWER');
      selected=candidates[matches[0].j];
      if(selected.status==='ask'&&!matches[0].choice.scope.includes(clean)) fail('E_SCOPE');
    }
    if(plans.some(r=>r.id===selected.id)) fail('E_CONFLICT');
    plans.push(selected);
    if(alternate||mode==='model') review.push(selected);
  }
  // Fingerprint the requested operation, independent of language, phrasing,
  // batch order and the current cutoff. Resolve ambiguous scopes first.
  const operations=plans.map(r=>[r.id,r.field,r.guard,r.operator,r.unit,r.action,r.operand,r.percent]);
  operations.sort(([a],[b])=>a<b?-1:a>b?1:0);
  const request=hash([p.root,operations,req.task??null]);
  if(store.has('done-'+request)) return {status:'already_applied',model_calls:0};
  const changed=plans.filter(r=>r.old!==r.value);
  if(!changed.length) return {status:'unchanged',model_calls:0};
  // Always check the full candidate against project policy before inference.
  let proof;
  try {proof=checked(p,changed);}
  catch(e) {
    if(e.reason==='E_PRESERVE'&&req.suggest===true&&plans.length===1) {
      const suggestion=alternative(p,plans[0]);
      return finish(issue(lang,e.reason,{witness:e.detail,suggestion}));
    }
    throw e;
  }
  if(!proof.strict||proof.edits.length!==changed.length||proof.proofs<changed.length) fail('E_ENGINE');
  if(review.length) {
    if(!model) fail('E_MODEL');
    const predictions=ahs(p.cli,'predict',review.map(r=>[lang,r.pattern]),[model]);
    for(const [i,pred] of predictions.entries()) {
      if(pred.action!==review[i].action||pred.confidence<threshold||
         pred.roles.join('')!==review[i].spans.map(s=>s[0]).join(''))
        return {...issue(lang,'E_UNCERTAIN'),model_calls:1};
    }
  }
  const tests=ahs(p.cli,'decide',changed.map(r=>['edges',r.operator,r.old,r.value]));
  const ref=reference();
  const reply={status:'ready',ref,revision:proof.revision,proofs:proof.proofs,policies:proof.rules,
    model_calls:Number(review.length>0),changes:changed.map((r,i)=>({
      id:r.id,guard:r.guard,unit:r.unit,from:r.field+r.operator+r.old,to:r.field+r.operator+r.value,
      preserve:'otherwise',tests:tests[i].sort((a,b)=>a[0]-b[0])
    }))};
  const record={request,plans:changed,version:p.version,revision:proof.revision,expires:Date.now()+ttl};
  return finish(req.format==='table'?asTable(reply):reply,()=>store.put('plan-'+ref,record));
}

export function service(binary,project,modelPath) {
  const root=realpathSync(project),cli=resolve(binary),store=privateStore(root);
  const model=modelPath?resolve(modelPath):null;
  return function handle(input,channel='cli') {
    const lang=input?.lang??'en';
    try {
      if(!langs.includes(lang)) fail('E_LANG');
      if(!input||typeof input!=='object'||Array.isArray(input)||Object.hasOwn(input,'answers')||typeof input.op!=='string') fail('E_REQUEST');
      const {op}=input;
      if(['authorize','recover'].includes(op)&&channel!=='cli') fail('E_AUTH');
      if(input.budget!==undefined&&(!Number.isInteger(input.budget)||input.budget<1||
          !['plan','answer','context','rank','infer','impact'].includes(op))) fail('E_BUDGET');
      const finish=(reply,save)=>{
        if(input.budget!==undefined) {
          const required=meter(cli,row(reply));
          if(required>input.budget) return {...issue(lang,'E_BUDGET'),missing:Object.keys(reply),minimum:required,extra:required-input.budget};
        }
        if(save) save();
        return reply;
      };
      return locked(root,op==='recover',()=>{
        if(op==='recover') return recover(root,store);
        if(store.has('journal')) fail('E_RECOVERY');
        if(op==='apply') {
          if(!/^[a-f0-9]{32}$/.test(input.grant)) fail('E_AUTH');
          return applyPlan(cli,root,store,input.grant);
        }
        if(op==='infer') {
          const {candidates,examples:rows}=input;
          if(!Array.isArray(candidates)||!candidates.length||candidates.length>128||
             !candidates.every(c=>Array.isArray(c)&&c.length===2&&['<','<=','>','>='].includes(c[0])&&Number.isInteger(c[1])&&Math.abs(c[1])<=999999999)||
             !Array.isArray(rows)||rows.length>64||!rows.every(r=>Array.isArray(r)&&r.length===2&&Number.isSafeInteger(r[0])&&typeof r[1]==='boolean')) fail('E_REQUEST');
          const [result]=ahs(cli,'decide',[['infer',candidates,rows]]);
          return finish({status:result.candidates.length===1?'answered':result.question.best.length?'ask':'unresolved',...result,model_calls:0});
        }
        const p=inspect(cli,root);
        if(op==='plan') return propose(p,{...input,lang},model,store,finish);
        if(op==='answer') {
          const q=store.get('question-'+input.ref,'E_ANSWER');
          if(q.version!==p.version||q.expires<Date.now()||lang!==q.req.lang) fail('E_STALE');
          if(typeof input.answer!=='string'||!input.answer.trim()||input.answer.length>120) fail('E_ANSWER');
          const answers={...q.req.answers,[q.index]:input.answer};
          const result=propose(p,{...q.req,answers,op},model,store,finish);
          if(result.code!=='E_BUDGET') store.remove('question-'+input.ref);
          return result;
        }
        if(op==='cancel') {
          store.get('question-'+input.ref,'E_ANSWER');
          store.remove('question-'+input.ref);
          return {status:'cancelled'};
        }
        if(op==='authorize') {
          const record=store.get('plan-'+input.ref);
          if(record.revision!==input.revision) fail('E_AUTH');
          if(record.version!==p.version||record.expires<Date.now()) fail('E_STALE');
          if(checked(p,record.plans).revision!==record.revision) fail('E_STALE');
          const grant=uid();
          store.remove('plan-'+input.ref);
          store.put('grant-'+grant,record);
          return {status:'approved',grant};
        }
        if(op==='rank') return finish({status:'ranked',choices:rank(p,lang,input.text)});
        if(op==='impact') {
          const g=graph(p.manual);
          return finish({status:'impact',path:g.path(input.from,input.to),cyclic:g.cyclic,unknown:g.unknown});
        }
        if(op==='context') {
          const {reply,save}=context(p,store,input.baseline);
          return finish(reply,save);
        }
        if(op==='compare') {
          const a=store.get('plan-'+input.left),b=store.get('plan-'+input.right);
          if(a.version!==p.version||b.version!==p.version) fail('E_STALE');
          const g=graph(p.manual);
          const affected=plans=>g.closure(plans.map(t=>t.id),true);
          const other=affected(b.plans);
          const overlap=affected(a.plans).filter(id=>other.includes(id));
          const same=a.plans.length===b.plans.length&&a.plans.every(x=>b.plans.some(y=>hash(planKey(x))===hash(planKey(y))));
          return {status:same?'same':overlap.length?'conflict':'independent',overlap};
        }
        fail('E_REQUEST');
      });
    } catch(e) {
      const location=Number.isInteger(e.index)?{at:'text['+e.index+']'}:{};
      const response=issue(lang,e.reason??'E_ENGINE',{...location,...(e.detail?{witness:e.detail}:{})});
      if(input?.compact===true&&typeof input.op==='string'&&input.op.length<=16&&channel!=='mcp') return [response.code,response.at??input.op,response.message,...(e.detail?[e.detail]:[])];
      return response;
    }
  };
}
