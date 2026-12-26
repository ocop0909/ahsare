// A wire format for checked plans. The private approval record never uses
// compressed values. Keep the order of every test, including negative inputs.
const columns=['id','guard','unit','from','to','preserve','inputs','before','after'];
export function asTable({changes,...header}) {
  const rows=changes.map(({id,guard,unit,from,to,preserve,tests})=>[
    id,guard,unit,from,to,preserve,tests.map(t=>t[0]),
    tests.map(t=>Number(t[1])).join(''),tests.map(t=>Number(t[2])).join('')
  ]);
  return {...header,columns:[...columns],rows};
}

export function expandTable({columns:keys,rows,...header}) {
  if(JSON.stringify(keys)!==JSON.stringify(columns)||!Array.isArray(rows))
    throw Error('E_TABLE');
  const changes=rows.map(rec=>{
    if(!Array.isArray(rec)||rec.length!==columns.length) throw Error('E_TABLE');
    const [id,guard,unit,from,to,preserve,inputs,before,after]=rec;
    if(!Array.isArray(inputs)||!inputs.every(Number.isSafeInteger)||
       ![before,after].every(s=>typeof s==='string'&&s.length===inputs.length&&/^[01]+$/.test(s)))
      throw Error('E_TABLE');
    return {id,guard,unit,from,to,preserve,
      tests:inputs.map((x,i)=>[x,before[i]==='1',after[i]==='1'])};
  });
  return {...header,changes};
}
