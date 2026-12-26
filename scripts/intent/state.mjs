import {existsSync,readFileSync,writeFileSync,mkdirSync,renameSync,unlinkSync,rmdirSync,realpathSync,lstatSync,openSync,closeSync,fsyncSync} from 'node:fs';
import {join,resolve,dirname,relative,isAbsolute} from 'node:path';
import {randomBytes} from 'node:crypto';
import {homedir,hostname} from 'node:os';
import {fail,hash,inside,checked,inspect} from './engine.mjs';

export const uid=()=>randomBytes(16).toString('hex');
export function privateStore(root) {
  const parent=resolve(process.env.AHSARE_INTENT_DIR||join(homedir(),'.ahsare','intent'));
  mkdirSync(parent,{mode:0o700,recursive:true});
  const base=realpathSync(parent);
  const rel=relative(root,base);
  if(!rel||(!rel.startsWith('..')&&!isAbsolute(rel))) fail('E_CONFIG');
  const dir=join(base,hash(root));
  mkdirSync(dir,{mode:0o700,recursive:true});
  if(realpathSync(dir)!==dir) fail('E_CONFIG');
  const path=key=>{
    if(!/^[a-z]+(-[0-9a-f]{32,64})?$/.test(key)) fail('E_AUTH');
    return join(dir,key+'.json');
  };
  return {
    has:key=>existsSync(path(key)),
    get(key,code='E_AUTH') {
      if(!existsSync(path(key))) fail(code);
      const file=inside(dir,path(key));
      return JSON.parse(readFileSync(file,'utf8'));
    },
    put(key,data) {atomic(path(key),JSON.stringify(data),0o600);},
    remove(key) {unlinkSync(path(key));}
  };
}

function atomic(path,data,mode) {
  const file=join(dirname(path),'.intent-'+uid());
  const fd=openSync(file,'wx',mode);
  try {
    try {writeFileSync(fd,data);fsyncSync(fd);} finally {closeSync(fd);}
    renameSync(file,path);
  } finally {if(existsSync(file)) unlinkSync(file);}
}

export function locked(root,recover,work) {
  const lock=join(root,'.ahsare-change.lock'),pid=join(lock,'owner');
  try { mkdirSync(lock,{mode:0o700}); }
  catch(e) {
    if(e.code!=='EEXIST') throw e;
    if(!recover||realpathSync(lock)!==lock||!existsSync(pid)) fail('E_BUSY');
    const owner=JSON.parse(readFileSync(inside(lock,pid),'utf8'));
    if(owner.host!==hostname()||!Number.isSafeInteger(owner.pid)||owner.pid<=0) fail('E_BUSY');
    try {process.kill(owner.pid,0);fail('E_BUSY');}
    catch(err) {if(err.code!=='ESRCH') fail('E_BUSY');}
    // An exclusive claim prevents two recovery clients reclaiming this lock.
    const claim=join(lock,'recover');
    writeFileSync(claim,'',{flag:'wx',mode:0o600});
    if(readFileSync(pid,'utf8')!==JSON.stringify(owner)) {unlinkSync(claim);fail('E_BUSY');}
    unlinkSync(pid);unlinkSync(claim);
  }
  writeFileSync(pid,JSON.stringify({host:hostname(),pid:process.pid}),{mode:0o600,flag:'wx'});
  try {return work();} finally {unlinkSync(pid);rmdirSync(lock);}
}

export function snapshotFiles(root,edits) {
  const changes=new Map();
  for(const edit of edits) {
    if(!edit.path.endsWith('.ahs')||edit.kind!=='threshold'||/[\r\n]/.test(edit.new)) fail('E_CONFIG');
    const file=inside(root,edit.path);
    if(!changes.has(file)) {
      const buf=readFileSync(file),before=buf.toString('utf8');
      if(!Buffer.from(before).equals(buf)||lstatSync(file).nlink!==1) fail('E_CONFIG');
      changes.set(file,{path:edit.path,before,after:before});
    }
    const change=changes.get(file),lines=change.after.split('\n'),line=lines[edit.line-1];
    if(line===undefined||line.replace(/\r$/,'')!==edit.old) fail('E_STALE');
    lines[edit.line-1]=edit.new+(line.endsWith('\r')?'\r':'');
    change.after=lines.join('\n');
  }
  return [...changes.values()];
}

// A journal survives process termination. Restore only exact postimages.
// Unrecognized content stays untouched and keeps the journal for review.
export function recover(root,store) {
  if(!store.has('journal')) return {status:'clean'};
  const {files,request,committed}=store.get('journal','E_RECOVERY');
  const conflicts=[],restored=[];
  for(const {path,before,after} of files) {
    const file=inside(root,path);
    const current=readFileSync(file);
    if(current.equals(Buffer.from(committed?after:before))) continue;
    if(!committed&&current.equals(Buffer.from(after))&&lstatSync(file).nlink===1) {
      atomic(file,before,lstatSync(file).mode&0o777);
      restored.push(path);
    } else conflicts.push(path);
  }
  if(conflicts.length) fail('E_RECOVERY',conflicts.join(','));
  if(committed) store.put('done-'+request,{applied:true});
  store.remove('journal');
  return {status:committed?'committed':'restored',restored};
}

export function applyPlan(cli,root,store,key) {
  const record=store.get('grant-'+key);
  store.remove('grant-'+key);
  const p=inspect(cli,root);
  if(record.version!==p.version||record.expires<Date.now()) fail('E_STALE');
  if(store.has('done-'+record.request)) fail('E_STALE');
  const proof=checked(p,record.plans);
  if(proof.revision!==record.revision) fail('E_STALE');
  const files=snapshotFiles(root,proof.edits);
  const journal={files,request:record.request,committed:false};
  store.put('journal',journal);
  try {
    const result=checked(p,record.plans,record.revision);
    if(result.applied!==record.revision) fail('E_STALE');
    for(const entry of files) {
      if(!readFileSync(inside(root,entry.path)).equals(Buffer.from(entry.after))) fail('E_RECOVERY');
    }
    store.put('journal',{...journal,committed:true});
    store.put('done-'+record.request,{applied:true});
    store.remove('journal');
    return {status:'applied',revision:result.applied};
  } catch(e) {recover(root,store);throw e;}
}
