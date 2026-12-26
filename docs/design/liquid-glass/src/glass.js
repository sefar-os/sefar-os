// The glass of the drawing, worked out pixel by pixel as our desktop would do it
// on the processor. Written for this page from the laws of light; no code from any library.
"use strict";
const Glass=(()=>{
 // A picture as numbers, with two blurred copies: `soft` for the bent rim, `frost` for the body.
 function box(src,w,h,r){ // three box passes, as Canvas::blur in gui/src/shapes.rs
  let a=src.slice(),b=new Uint8ClampedArray(a.length);const n=2*r+1;
  const pass=(s,d,lines,len,step,next)=>{for(let l=0;l<lines;l++){const o=l*next;for(let c=0;c<3;c++){let sum=0;
   for(let k=-r;k<=r;k++)sum+=s[o+Math.min(len-1,Math.max(0,k))*step+c];
   for(let k=0;k<len;k++){d[o+k*step+c]=sum/n;sum+=s[o+Math.min(len-1,k+r+1)*step+c]-s[o+Math.max(0,k-r)*step+c]}}}};
  for(let i=0;i<3;i++){pass(a,b,h,w,4,w*4);pass(b,a,w,h,w*4,4)}
  return a}
 async function picture(url){const im=new Image;im.src=url;await im.decode();const w=im.naturalWidth,h=im.naturalHeight,c=document.createElement('canvas');c.width=w;c.height=h;
  const x=c.getContext('2d',{willReadFrequently:true});x.drawImage(im,0,0);const px=x.getImageData(0,0,w,h).data;
  return{w,h,px,soft:box(px,w,h,1),mist:box(px,w,h,5),frost:box(px,w,h,16)}}
 // How far the light is pushed at each depth of the rim: a rounded edge of glass
 // (refraction 1.5), as a table, so each pixel costs one lookup.
 const STEPS=128;
 function table(band,thick){const t=new Float32Array(STEPS+1);
  for(let i=0;i<=STEPS;i++){const u=1-Math.max(i/STEPS,.02),q=1-u**4,slope=u**3*q**-.75*thick/band,a=Math.atan(slope),b=Math.asin(Math.sin(a)/1.5);
   t[i]=Math.tan(a-b)*thick*q**.25}
  return t}
 // The sun of the rim: where it stands and its colour at an hour of the day; the moon at night.
 function sun(hour){const day=hour>=6&&hour<19,f=day?(hour-6)/13:((hour-19+24)%24)/11,a=Math.PI*f,up=Math.sin(a);
  const mix=(p,q,k)=>p.map((v,i)=>v+(q[i]-v)*k),L=[Math.cos(a)*.95,-(up*.9+.3)],m=Math.hypot(...L);
  return{L:[L[0]/m,L[1]/m],c:day?mix([255,166,92],[255,250,240],Math.min(1,up*1.15)):[190,212,255]}}
 // Draw one pane. x,y,w,h: its place over the picture; s: pixels of the canvas per pixel of the screen.
 function draw(canvas,pic,o){
  const{x,y,w,h,s=1,band=16,thick=34,tint=[20,28,39],alpha=.7,rim=.25,split=.05,light=false,pull=null,calm=1,body='frost'}=o,r=Math.min(o.r,w/2,h/2);
  const W=Math.max(1,Math.round(w*s)),H=Math.max(1,Math.round(h*s));if(canvas.width!=W||canvas.height!=H){canvas.width=W;canvas.height=H}
  const cx=canvas.getContext('2d'),out=cx.createImageData(W,H),d=out.data,{soft,w:pw,h:ph}=pic,frost=pic[body],tab=table(band,thick),S=o.sun||sun(10),[lx,ly]=S.L,hx=w/2-r,hy=h/2-r,sat=light?1.12:1.3;
  const at=(p,u,v,c)=>{u=u<0?0:u>pw-1.001?pw-1.001:u;v=v<0?0:v>ph-1.001?ph-1.001:v;const i=u|0,j=v|0,f=u-i,g=v-j,k=(j*pw+i)*4+c,n=pw*4;
   return(p[k]*(1-f)+p[k+4]*f)*(1-g)+(p[k+n]*(1-f)+p[k+n+4]*f)*g};
  const rgb=[0,0,0];
  for(let j=0;j<H;j++){const py=(j+.5)/s-h/2,ay=Math.abs(py),qy=ay-hy;for(let i=0;i<W;i++){const qx0=(i+.5)/s-w/2,ax=Math.abs(qx0),qx=ax-hx;
   let nx=0,ny=0,dep;
   if(qx>0&&qy>0){const m=Math.hypot(qx,qy)||1;dep=r-m;nx=qx/m;ny=qy/m}else if(qx>qy){dep=r-qx;nx=1}else{dep=r-qy;ny=1}
   const cov=Math.min(1,Math.max(0,dep*s+.5));if(!cov)continue;
   if(qx0<0)nx=-nx;if(py<0)ny=-ny;
   let u=x+w/2+qx0,v=y+h/2+py;if(pull){u+=pull[0]*qx0/w;v+=pull[1]*py/h}
   const k=(j*W+i)*4,edge=dep<band?1-Math.max(0,dep)/band:0;let a=alpha;
   if(edge){const push=tab[Math.max(0,dep)/band*STEPS|0],e=edge*edge*(3-2*edge);a=alpha*(1-e)+alpha*rim*e;
    for(let c=0;c<3;c++){const p=push*(1+(c-1)*split),su=u-nx*p,sv=v-ny*p;rgb[c]=at(soft,su,sv,c)*e+at(frost,su,sv,c)*(1-e)}
   }else for(let c=0;c<3;c++)rgb[c]=at(frost,u,v,c);
   const grey=rgb[0]*.3+rgb[1]*.59+rgb[2]*.11,dot=nx*lx+ny*ly,face=dot>0?dot*dot:0,back=dot<0?dot*dot:0;
   const line=dep<1.35?(1-Math.abs(dep-.55)/.95):0,glow=edge*edge*edge;
   // A thin white line all round, the sun on the side that faces it, a little shade within the far side.
   const lit=Math.min(1,Math.max(0,line)*(.85*face+.5*back)+glow*(.26*face+.1*back))*calm,white=Math.max(0,line)*(light?.6:.26)*calm,dim=1-edge*(1-edge)*(light?.22:.5)*(.35+.65*(1-face));
   for(let c=0;c<3;c++){let q=grey+(rgb[c]-grey)*sat;q=(q*(1-a)+tint[c]*a)*dim;q+=(255-q)*white;d[k+c]=q+(S.c[c]-q)*lit}
   d[k+3]=255*cov}}
  cx.putImageData(out,0,0)}
 return{picture,draw,sun,table}})();
