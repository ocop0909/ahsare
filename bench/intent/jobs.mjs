// Identical inputs for the paired models and the direct checked path.
export function job(i) {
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
