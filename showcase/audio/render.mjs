import './history.js';
import './score.js';
import {writeFileSync} from 'node:fs';
const parts=[], mix=ledger.names.map(()=>true);
for(const [i,row] of historyScore.entries()){
  const [l,r]=ledger.render(row,i,mix,i>=19 && i<=21);
  const pcm=Buffer.alloc(l.length*4);
  for(let j=0;j<l.length;j++){pcm.writeInt16LE(Math.round(l[j]*32767),4*j);pcm.writeInt16LE(Math.round(r[j]*32767),4*j+2);}
  parts.push(pcm);
}
const body=Buffer.concat(parts), h=Buffer.alloc(44);
h.write('RIFF');h.writeUInt32LE(body.length+36,4);h.write('WAVEfmt ',8);h.writeUInt32LE(16,16);h.writeUInt16LE(1,20);h.writeUInt16LE(2,22);h.writeUInt32LE(ledger.rate,24);h.writeUInt32LE(ledger.rate*4,28);h.writeUInt16LE(4,32);h.writeUInt16LE(16,34);h.write('data',36);h.writeUInt32LE(body.length,40);
writeFileSync(process.argv[2],Buffer.concat([h,body]));
