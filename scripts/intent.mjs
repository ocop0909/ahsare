import {createInterface} from 'node:readline';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {service} from './intent/service.mjs';
import {train,issue} from './intent/engine.mjs';

export function mcp(handle,message) {
  const {id,method,params}=message;
  if(id===undefined) return null;
  const envelope={jsonrpc:'2.0',id};
  if(method==='initialize') return {...envelope,result:{protocolVersion:params?.protocolVersion==='2024-11-05'?'2024-11-05':'2025-03-26',
    capabilities:{tools:{}},serverInfo:{name:'ahsare-intent',version:'1.0.0'}}};
  if(method==='ping') return {...envelope,result:{}};
  if(method==='tools/list') return {...envelope,result:{tools:[{name:'ahsare_intent',
    description:'Preview in English or Turkish. Türkçe veya İngilizce önizle. Local approval required for apply.',
    inputSchema:{type:'object',properties:{op:{enum:['plan','answer','cancel','context','compare','rank','impact','infer','apply']},
      lang:{enum:['en','tr']},format:{enum:['full','table']},suggest:{type:'boolean'},task:{type:'string'},mode:{enum:['rule','hybrid','model']},
      text:{oneOf:[{type:'string'},{type:'array',items:{type:'string'}}]},grant:{type:'string'},
      ref:{type:'string'},answer:{type:'string'},budget:{type:'integer'},baseline:{type:'string'},
      from:{type:'string'},to:{type:'string'},left:{type:'string'},right:{type:'string'},
      candidates:{type:'array'},examples:{type:'array'}},required:['op']}}]}};
  if(method!=='tools/call'||params?.name!=='ahsare_intent') return {...envelope,error:{code:-32601,message:'Unknown method or tool'}};
  const reply=handle(params.arguments,'mcp');
  return {...envelope,result:{content:[{type:'text',text:JSON.stringify(reply)}],isError:reply.status==='stop'}};
}
if(process.argv[1]&&pathToFileURL(resolve(process.argv[1])).href===import.meta.url) {
  try {
    const [cli,root,channel='cli',model]=process.argv.slice(2);
    if(!cli||!root||!['cli','editor','mcp'].includes(channel)) throw Error('CLI ROOT [cli|editor|mcp] [MODEL]');
    if(root==='train') process.stdout.write(train(cli));
    else {
      const handle=service(cli,root,model);
      const lines=createInterface({input:process.stdin,crlfDelay:Infinity});
      for await(const line of lines) {
        try {
          if(line.length>65536) throw Error();
          const msg=JSON.parse(line);
          const out=channel==='mcp'?mcp(handle,msg):handle(msg,channel);
          if(out) console.log(JSON.stringify(out));
        } catch {console.log(JSON.stringify(channel==='mcp'?{jsonrpc:'2.0',id:null,error:{code:-32700,message:'Parse error'}}:issue('en','E_REQUEST')));}
      }
    }
  } catch(e) {console.error(e.reason??e.message);process.exitCode=1;}
}
