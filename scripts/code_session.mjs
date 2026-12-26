// One JSON line per request. Keep unsuccessful candidate bodies local unless
// the caller explicitly requests a trace. No source from stdin is executed.
import {createInterface} from 'node:readline';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {proposals,withChecker,validExamples} from './checked_code.mjs';

export function answer(options,decision,trace=false) {
  const reply=decision.witness.length?{ask:decision.witness}:
    decision.source?{code:decision.source}:{error:'E_NO_MATCH'};
  if(trace) reply.trace=options.map((source,i)=>[source,decision.attempts[i]]);
  return reply;
}

// A pending question is local to this process. A null cancels it. Only
// the requested input is accepted and only once in the current example set.
export function session(cli,model,mode) {
  let pending;
  return input=>{
    let rows,kind,options;
    if(pending) {
      if(input===null) { pending=undefined; return {cancelled:true}; }
      if(!Array.isArray(input)||input[0]!==pending.x) throw Error('E_ANSWER');
      ({kind,options}=pending);
      rows=[...pending.rows,input];
      if(!validExamples(rows,kind)) throw Error('E_ANSWER');
    } else {
      if(!Array.isArray(input)||input.length!==3) throw Error('E_REQUEST');
      const [prompt,k,examples]=input;
      if(typeof prompt!=='string'||prompt.length>192||!validExamples(examples,k)) throw Error('E_REQUEST');
      kind=k;
      rows=examples;
      [options]=proposals(cli,model,[{prompt,kind}]);
    }
    const decision=withChecker(cli,c=>c.choose(options,kind,rows));
    if(mode==='--dialog'&&decision.witness.length) {
      if(rows.length===65) {
        pending=undefined;
        return {error:'E_LIMIT'};
      }
      pending={x:decision.witness[0],rows,kind,options};
    } else pending=undefined;
    return answer(options,decision,mode==='--trace');
  };
}

if(process.argv[1]&&pathToFileURL(resolve(process.argv[1])).href===import.meta.url) {
  try {
    const [cli,model,mode]=process.argv.slice(2);
    if(!cli||!model||![undefined,'--trace','--dialog'].includes(mode))
      throw Error('expected CLI MODEL [--trace|--dialog]');
    const step=session(cli,model,mode);
    const lines=createInterface({input:process.stdin,crlfDelay:Infinity});
    let count=0;
    for await(const line of lines) {
      if(++count>200||line.length>4096) throw Error('E_LIMIT');
      console.log(JSON.stringify(step(JSON.parse(line))));
    }
  } catch(e) { console.error(e.message); process.exitCode=1; }
}
