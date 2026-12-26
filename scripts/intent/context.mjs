import {readFileSync} from 'node:fs';
import {hash,inside,fail} from './engine.mjs';

export function graph(manual) {
  const functions=manual.functions;
  const keys=new Map(functions.map(f=>[JSON.stringify([f.path,f.name]),f.target]));
  const edges=new Map(functions.map(f=>[f.target,f.calls.map(c=>keys.get(JSON.stringify(c))??null)]));
  const unknown=functions.filter(f=>!f.isolated||edges.get(f.target).includes(null)).map(f=>f.target);
  const cyclic=[];
  function path(from,to) {
    if(!edges.has(from)||!edges.has(to)) fail('E_TARGET');
    const queue=[[from]],seen=new Set([from]);
    for(const line of queue) {
      for(const id of edges.get(line.at(-1))) {
        if(id===to) return [...line,id];
        if(id&&!seen.has(id)) {queue.push([...line,id]);seen.add(id);}
      }
    }
    return [];
  }
  for(const id of edges.keys()) if(path(id,id).length) cyclic.push(id);
  function closure(ids,reverse=false) {
    const found=new Set(ids);
    for(const id of found) {
      if(!edges.has(id)) fail('E_TARGET');
      if(reverse) {
        for(const [other,links] of edges) if(links.includes(id)) found.add(other);
      } else for(const child of edges.get(id)) if(child) found.add(child);
    }
    return [...found].sort();
  }
  return {edges,path,closure,unknown,cyclic};
}

export function context(p,store,baseline) {
  const g=graph(p.manual);
  const summaries=p.manual.functions.map(f=>({
    id:f.target,path:f.path,signature:f.signature,calls:g.edges.get(f.target),
    rule:f.rule,policy:p.manual.never.filter(r=>r.id===f.target),
    terms:p.rules.find(r=>r.id===f.target)??null
  }));
  const files=new Map();
  const current=Object.create(null);
  for(const s of summaries) {
    // Conservatively invalidate all functions in a changed file, even
    // when an unrecognized body did not change its signature.
    if(!files.has(s.path)) files.set(s.path,hash(readFileSync(inside(p.root,s.path),'utf8')));
    current[s.id]=hash([s,files.get(s.path)]);
  }
  const old=baseline?new Map(store.get('memory-'+baseline,'E_STALE')):new Map();
  const changed=Object.keys(current).filter(id=>old.get(id)!==current[id]);
  const removed=[...old.keys()].filter(id=>!Object.hasOwn(current,id));
  const affected=g.closure(changed,true);
  const rows=summaries.filter(f=>affected.includes(f.id));
  const next=hash([p.root,current]);
  return {reply:{status:'context',baseline:next,rows,removed,cyclic:g.cyclic,unknown:g.unknown},
    save:()=>store.put('memory-'+next,Object.entries(current))};
}
