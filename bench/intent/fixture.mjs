// Synthetic control, not a human-authored or independent blind sample.
// Hold out whole project vocabularies. No inputs from a developer workspace.
import {mkdirSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';

export const domains=[
  ['gallery','print limit','baskı sınırı','delivery','teslimat'],
  ['hotel','room limit','oda sınırı','upgrade','yükseltme'],
  ['camp','tent limit','çadır sınırı','transport','ulaşım'],
  ['museum','ticket limit','bilet sınırı','admission','giriş'],
  ['harbor','boat limit','tekne sınırı','passage','geçiş'],
  ['station','seat limit','koltuk sınırı','transfer','aktarma']
];
export function project(root,d) {
  const [name,cap,kap,gate,entry]=domains[d];
  const id='A'+d,guard='B'+d;
  mkdirSync(join(root,'.git'),{recursive:true});
  writeFileSync(join(root,'caps.ahs'),'# @id '+id+'\nfn cap(n: Int) -> Bool:\n    return n <= 80\n');
  writeFileSync(join(root,'gates.ahs'),'# @id '+guard+'\nfn gate(gold: Bool, total: Int) -> Bool:\n    return gold and total >= 500\n');
  const glossary={
    [id]:{unit:'count',terms:{en:[cap,'capacity'],tr:[kap,'kapasite']}},
    [guard]:{unit:'TRY',terms:{en:[gate],tr:[entry]},scope:{en:['gold members'],tr:['altın üyeler']},guard:'gold=true'}
  };
  writeFileSync(join(root,'intent.json'),JSON.stringify(glossary));
  writeFileSync(join(root,'ahsare.never'),'never @id:'+guard+' total=..199=>true\n');
  return {id,guard,name,glossary};
}

export function records() {
  const tasks=[];
  for(const [d,[name,cap,kap,gate,entry]] of domains.entries()) {
    const n=21+d*2,v=250+3*d,a='A'+d,b='B'+d;
    function put(kind,en,tr,target=null,cutoff=null) {
      const pair=name+'-'+tasks.length/2;
      for(const [lang,text] of [['tr',tr],['en',en]])
        tasks.push({pair,project:name,split:d<3?'dev':'test',kind,lang,text,target,cutoff});
    }
    put('clear','Set '+cap+' to '+n,kap+' '+n+' yap',a,n);
    put('clear','Increase '+cap+' by '+n,kap+' '+n+' artır',a,80+n);
    put('clear','Decrease '+cap+' by '+n,kap+' '+n+' azalt',a,80-n);
    put('clear',cap+' below '+n,kap+' '+n+' altı',a,n-1);
    put('clear',cap+' at most '+n,kap+' en fazla '+n,a,n);
    put('clear','Set '+gate+' for gold members to '+v+' TL','altın üyeler için '+entry+' '+v+' TL yap',b,v);
    put('clear','Reduce '+gate+' for gold members by 40%','altın üyeler için '+entry+' %40 azalt',b,300);
    put('clear',gate+' for gold members above '+v,'altın üyeler için '+entry+' '+v+' üzeri',b,v+1);
    put('clear','Increase the '+cap+' by '+(n+1),kap+' limitini '+(n+1)+' artır',a,81+n);
    put('clear','Set the '+cap+' at '+(n+2),kap+' sınırını '+(n+2)+' olarak belirle',a,n+2);
    put('ask','Set '+gate+' to '+v,entry+' '+v+' yap');
    put('ask','Raise '+gate+' by '+n,entry+' '+n+' artır');
    put('ask','Reduce '+gate+' by '+n,entry+' '+n+' azalt');
    put('ask',gate+' at least '+v,entry+' en az '+v);
    put('ask',gate+' above '+v,entry+' '+v+' üzeri');
    put('reject','Set '+gate+' for gold members to '+n,'altın üyeler için '+entry+' '+n+' yap');
    put('reject','Do not set '+cap+' to '+n,kap+' '+n+' yapma');
    put('reject','Set '+cap+' to '+n+' TL',kap+' '+n+' TL yap');
    put('reject','Set '+cap+' to -'+n,kap+' -'+n+' yap');
    put('reject','Change '+cap+' from 99 to '+n,kap+" 99'dan "+n+"'e çek");
  }
  return tasks;
}
