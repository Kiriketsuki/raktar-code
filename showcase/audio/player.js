const $=s=>document.querySelector(s), rows=historyScore, mix=ledger.names.map(()=>true);
const canvas=$('canvas'), ctx=canvas.getContext('2d'), colors=['#ebad83','#f4dca9','#c8b3dc','#86baad','#d38870','#8eafc8'];
let index=0, ac, source, running=false, origin=0, frame;
function draw(phase=0){
  ctx.clearRect(0,0,700,700);ctx.save();ctx.translate(350,350);
  const notes=ledger.events(rows[index],index,$('#state').selectedIndex);
  for(let v=0;v<6;v++){
    const r=115+v*32;ctx.strokeStyle='#334342';ctx.lineWidth=1;ctx.beginPath();ctx.arc(0,0,r,0,7);ctx.stroke();
    ctx.strokeStyle=colors[v];ctx.globalAlpha=mix[v]?1:.12;
    for(const n of notes.filter(n=>n.v===v)){
      const a=n.step*Math.PI/4-Math.PI/2;ctx.lineWidth=6;ctx.beginPath();ctx.arc(0,0,r,a,a+.045+n.length*.18);ctx.stroke();
    }ctx.globalAlpha=1;
  }
  for(let i=0;i<128;i++){const a=i*Math.PI/64;ctx.strokeStyle=i%16?'#52615d':'#e4ac86';ctx.beginPath();ctx.moveTo(296*Math.cos(a),296*Math.sin(a));const r=i%16?300:314;ctx.lineTo(r*Math.cos(a),r*Math.sin(a));ctx.stroke();}
  ctx.rotate(phase*2*Math.PI);ctx.fillStyle='#f6c095';ctx.fillRect(-1,-292,2,185);ctx.restore();ctx.textAlign='center';ctx.fillStyle='#f3deb6';ctx.font='italic 66px Georgia';ctx.fillText(String(index+1).padStart(2,'0'),350,365);ctx.font='16px monospace';ctx.fillText(rows[index].tag||'COMMIT',350,399);
}
function update(){const r=rows[index];$('#stamp').textContent=r.hash+' / '+(r.tag||'COMMIT');$('#subject').textContent=r.subject;$('#position').textContent=(index+1)+' / '+rows.length;$('#seek').value=index;draw();}
function stop(){running=false;cancelAnimationFrame(frame);if(source){source.onended=null;source.stop();source=null;}$('#play').textContent='▶ Play';draw();}
function start(offset=0){
  stop();const data=ledger.render(rows[index],index,mix,$('#state').selectedIndex);
  const buf=ac.createBuffer(2,data[0].length,ledger.rate);data.forEach((d,i)=>buf.copyToChannel(d,i));
  source=ac.createBufferSource();source.buffer=buf;source.connect(ac.destination);origin=ac.currentTime-offset;source.start(0,offset);running=true;$('#play').textContent='■ Stop';
  source.onended=()=>{source=null;if(index===rows.length-1){stop();return;}index++;update();start();};
  function tick(){draw((ac.currentTime-origin)/ledger.bar);frame=requestAnimationFrame(tick);}tick();
}
$('#play').onclick=async()=>{if(running){stop();return;}ac??=new AudioContext();await ac.resume();start();};
$('#seek').max=rows.length-1;$('#seek').oninput=e=>{index=+e.target.value;update();if(running)start();};
function remix(){if(running)start(Math.min(ledger.bar-.02,ac.currentTime-origin));else draw();}
$('#state').onchange=remix;
ledger.names.forEach((name,i)=>{const b=document.createElement('button');b.innerHTML=name+'<small>'+ledger.timbres[i]+'</small>';b.setAttribute('aria-pressed',true);b.onclick=()=>{mix[i]=!mix[i];b.setAttribute('aria-pressed',mix[i]);remix();};$('.mix').append(b);});update();
