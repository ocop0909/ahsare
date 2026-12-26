// Run only bounded integer expressions produced by the Ahsare renderer.
// The CLI handles syntax, static diagnostics and interpreted evaluation.
import {spawnSync} from 'node:child_process';
import {mkdtempSync,rmSync,writeFileSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {fileURLToPath,pathToFileURL} from 'node:url';
import {tmpdir} from 'node:os';

export const examples = fileURLToPath(new URL('../examples/ai/code/',import.meta.url));
export function invoke(cli,args,input='') {
  const result = spawnSync(resolve(cli),args,{input,encoding:'utf8',timeout:30000,
    env:{...process.env,AHSARE_PYTHON:'0',AHSARE_JIT:'0',AHSARE_TOOLS:''}});
  if(result.error) throw result.error;
  if(result.signal) throw Error(result.signal);
  return result;
}
export function run(cli,file,args=[],input='') {
  const r = invoke(cli,['run','--interp','--no-return-value',file,'--',...args],input);
  if(r.status!==0) throw Error(r.stderr.slice(0,600));
  return r.stdout;
}
export function proposals(cli,model,requests) {
  const input = requests.map(({prompt,kind})=>JSON.stringify([prompt,kind])).join('\n')+'\n';
  const lines = run(cli,join(examples,'propose.ahs'),[model],input).trim().split('\n');
  if(lines.length!==requests.length) throw Error('E_BATCH');
  return lines.map(line=>{
    const candidates = JSON.parse(line);
    if(!Array.isArray(candidates)||candidates.length!==3) throw Error('E_BEAM');
    return candidates;
  });
}

// Independent allowlist for the small output language. Exactly one
// variable, one to three operations, no free identifiers or effects.
function grammar(kind) {
  const n='(?:0|-?[1-9][0-9]{0,2})';
  let prev='x';
  const ints=[],bools=[];
  for(let i=0;i<3;i++) {
    bools.push('\\('+prev+' (?:>|<|==) '+n+'\\)');
    prev='(?:\\('+prev+' [*+-] '+n+'\\)|\\('+n+' - '+prev+'\\)|m(?:ax|in)\\('+prev+', '+n+'\\)|abs\\('+prev+' - '+n+'\\))';
    ints.push(prev);
  }
  return new RegExp('^(?:'+(kind==='Int'?ints:bools).join('|')+')$');
}
const intPattern=grammar('Int'), boolPattern=grammar('Bool');
export function permitted(source,kind) {
  if(typeof source!=='string'||source.length>256||!['Int','Bool'].includes(kind)) return false;
  const header='fn apply(x: Int) -> '+kind+':\n    return ';
  if(!source.startsWith(header)) return false;
  const body=source.slice(header.length);
  return !/[\r\n]/.test(body) && (kind==='Int'?intPattern:boolPattern).test(body);
}
export function validExamples(rows,kind) {
  return ['Int','Bool'].includes(kind)&&Array.isArray(rows)&&rows.length>0&&rows.length<=65&&
    rows.every(r=>Array.isArray(r)&&r.length===2&&Number.isInteger(r[0])&&Math.abs(r[0])<=10000&&
      (kind==='Int'?Number.isSafeInteger(r[1]):typeof r[1]==='boolean'))&&
    new Set(rows.map(r=>r[0])).size===rows.length;
}

export function withChecker(cli,callback) {
  const dir=mkdtempSync(join(tmpdir(),'ahsare-code-'));
  const file=join(dir,'candidate.ahs');
  try {
    function inspect(source,kind) {
      if(!permitted(source,kind)) return {parsed:false,checked:false};
      writeFileSync(file,source+'\n');
      const r=invoke(cli,['check','--json',file]);
      const info=JSON.parse(r.stdout);
      const parsed=info.completed_phases.includes('parse');
      const fn=info.declarations?.functions?.[0];
      const checked=parsed&&r.status===0&&info.completed_phases.includes('check')&&
        info.counts.errors===0&&fn?.returns===kind&&fn.uses.length===0;
      return {parsed,checked};
    }
    function execute(source,kind,xs) {
      if(!permitted(source,kind)) throw Error('E_INPUT');
      const inputs=JSON.stringify(xs);
      writeFileSync(file,source+'\n\nfn main():\n    print(json_encode([apply(x) for x in '+inputs+']))\n');
      const result=invoke(cli,['run','--interp','--no-return-value',file]);
      if(result.status!==0) return [];
      const actual=JSON.parse(result.stdout);
      if(!Array.isArray(actual)||actual.length!==xs.length||
         !actual.every(v=>kind==='Int'?Number.isSafeInteger(v):typeof v==='boolean')) return [];
      return actual;
    }
    function evaluate(source,kind,rows) {
      if(!validExamples(rows,kind)) throw Error('E_INPUT');
      const actual=execute(source,kind,rows.map(r=>r[0]));
      return {typed:actual.length>0,match:rows.every((r,i)=>actual[i]===r[1])};
    }
    // Probe the same fixed interval for every task. Neither the learner
    // nor the selector receives any additional expected values.
    function choose(candidates,kind,rows) {
      if(!validExamples(rows,kind)) throw Error('E_EXAMPLES');
      const xs=rows.map(r=>r[0]);
      for(let i=0;i<=32;i++) {
        for(const x of [-i,i]) if(!xs.includes(x)) xs.push(x);
      }
      const attempts=[], outputs=[];
      for(const source of candidates.slice(0,3)) {
        const check=inspect(source,kind);
        const row=check.checked?execute(source,kind,xs):[];
        attempts.push({...check,typed:row.length>0,match:false});
        outputs.push(row);
      }
      const payload=JSON.stringify([xs,rows.map(r=>r[1]),outputs]);
      const [matches,witness]=JSON.parse(run(cli,join(examples,'verify.ahs'),[],payload+'\n'));
      for(const i of matches) attempts[i].match=true;
      const firstMatch=matches.length?candidates[matches[0]]:null;
      return {source:witness.length?null:firstMatch,firstMatch,witness,attempts};
    }
    return callback({choose,inspect,evaluate});
  } finally { rmSync(dir,{recursive:true,force:true}); }
}

if(process.argv[1]&&pathToFileURL(resolve(process.argv[1])).href===import.meta.url) {
  try {
    const [cli,model,kind,prompt,tests]=process.argv.slice(2);
    if(!tests) throw Error('expected CLI MODEL Int|Bool PROMPT EXAMPLES_JSON');
    const rows=JSON.parse(tests);
    if(!validExamples(rows,kind)) throw Error('E_EXAMPLES');
    const [options]=proposals(cli,model,[{prompt,kind}]);
    const decision=withChecker(cli,c=>c.choose(options,kind,rows));
    if(decision.witness.length) throw Error('E_AMBIGUOUS '+JSON.stringify(decision.witness));
    if(!decision.source) throw Error('E_NO_MATCH');
    console.error('attempts='+decision.attempts.length+' examples='+rows.length);
    console.log(decision.source);
  } catch(e) { console.error(e.message); process.exitCode=1; }
}
