/* Original stereo instruments. One immutable commit determines each measure. */
globalThis.ledger = (() => {
  const names = ['CI', 'steLint', 'Release', 'Hierarchy', 'Branching', 'Harness'];
  const timbres = ['Relay kick', 'Wire shaker', 'Glass bells', 'Root bass', 'Forked pluck', 'Air choir'];
  const rate = 32000, beat = .36, bar = 8 * beat, tau = 2 * Math.PI;
  function events(row, index, drift) {
    const seed = parseInt(row.hash, 16), root = [50,46,53,48][Math.floor(index / 2) % 4];
    const chord = [0,3,7,10], notes = [];
    function add(v, step, pitch, length, gain) { notes.push({v, step, pitch, length, gain}); }
    for (let s = 0; s < 8; s++) {
      const degree = (seed >>> (s * 3)) % 4;
      if ([0,4,6].includes(s)) add(0,s,0,.3,.24);
      if ((seed >>> s) & 1 || s % 2) add(1,s+.49,0,.1,.08);
      if (s % 2 === 0) add(4,s+.25,root+12+chord[degree],.55,.12);
      if (s === 0 || s === 4) add(3,s,root-12+(s ? 7 : 0),1.2,.21);
      if (row.tag || s === 3) add(2,s,row.tag ? [62,65,69,72,74,69,65,62][s] : root+24+chord[degree],.8,.12);
      if (s < 3) add(5,s*.12,root+chord[s]+(drift && s===1 ? 1 : 0),2.65,.07);
      if (drift && s % 2) add(1,s+.18,0,.19,.14);
    }
    return notes;
  }
  function render(row,index,enabled,drift) {
    const size = Math.round(rate*bar), left = new Float32Array(size), right = new Float32Array(size);
    for (const {v,step,pitch,length,gain} of events(row,index,drift)) {
      if (!enabled[v]) continue;
      const start = Math.round(step*beat*rate), count = Math.min(Math.round(length*rate),size-start);
      let noise = parseInt(row.hash,16)|1, prev=0;
      const hz = 440 * 2 ** ((pitch-69)/12), pan=[.5,.7,.29,.5,.66,.34][v];
      for(let i=0;i<count;i++){
        const t=i/rate, p=tau*hz*t, sin=Math.sin;
        let wave;
        if(v===0) wave=sin(tau*(47*t+1.8*(1-Math.exp(-45*t))))*Math.exp(-13*t);
        if(v===1){noise=(Math.imul(noise,1664525)+1013904223)|0;const n=noise/2147483648;wave=(n-prev)*.6*Math.exp(-29*t);prev=n;}
        if(v===2) wave=(sin(p)+.45*sin(2.71*p)*Math.exp(-5*t))*.7*Math.exp(-4*t);
        if(v===3) wave=(sin(p)+.24*sin(2*p))*.8*Math.exp(-1.8*t);
        if(v===4) wave=sin(p+2*Math.exp(-12*t)*sin(2*p))*Math.exp(-7*t);
        if(v===5) wave=(sin(p)+sin(p*1.0025))*.5*Math.sin(Math.PI*i/count)**2;
        const a=wave*gain*Math.min(1,i/75,(count-i)/220);
        left[start+i]+=a*Math.sqrt(1-pan);right[start+i]+=a*Math.sqrt(pan);
        const echo=start+i+8640;
        if(echo<size && v>=2){left[echo]+=a*.12*pan;right[echo]+=a*.12*(1-pan);}
      }
    }
    return [left,right];
  }
  return {names,timbres,rate,beat,bar,events,render};
})();
