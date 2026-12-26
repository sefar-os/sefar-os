// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

'use strict';
const $ = id => document.getElementById(id);
let sizes = [], zoom = 0, serial = 0, current = 0; // zoom 0: as wide as the window
const near = new Set(), drawn = new Map(); // page -> width of its picture
function tell(what,args={}) {
  location.replace('#'+encodeURIComponent(JSON.stringify({what,...args,nonce:++serial})));
}
const fitting = () => Math.min(1.6,(innerWidth-46)/Math.max(...sizes.map(s=>s[0])));
const scale = () => zoom||fitting();
function place() {
  const boxes=$('pages').children, by=scale();
  sizes.forEach(([w,h],i)=>{boxes[i].style.width=w*by+'px';boxes[i].style.height=h*by+'px'});
  draw();
}
function draw() {
  // The page in sight first.
  for(const i of [...near].sort((a,b)=>Math.abs(a-current)-Math.abs(b-current))) {
    const width=Math.min(4096,Math.round(sizes[i][0]*scale()*devicePixelRatio));
    if(drawn.get(i)===width) continue;
    drawn.set(i,width);
    tell('draw',{page:i,width});
  }
}
// Pictures only for the pages near the ones in sight.
const watch = new IntersectionObserver(seen=>{
  for(const e of seen) {
    const i=Number(e.target.dataset.page);
    if(e.isIntersecting) near.add(i);
    else {near.delete(i);drawn.delete(i);e.target.replaceChildren()}
  }
  draw();
},{rootMargin:'900px 0px'});
function go(i) {
  i=Math.max(0,Math.min(sizes.length-1,i));
  const box=$('pages').children[i];
  if(!box) return;
  scrollTo(0,box.offsetTop-document.querySelector('header').offsetHeight-8);
  look();
}
// Which page is in the middle of the window.
function look() {
  const boxes=$('pages').children, middle=scrollY+innerHeight/2;
  let i=0;
  while(i+1<boxes.length && boxes[i+1].offsetTop<middle) i++;
  current=i;
  if(document.activeElement!==$('number')) $('number').value=i+1;
}
addEventListener('scroll',look,{passive:true});
function resize(by) {
  const at=current;
  zoom=by;
  place();
  go(at);
}
addEventListener('resize',()=>{if(sizes.length&&!zoom)place()});
addEventListener('message',e=>{
  if(e.source!==null || !e.isTrusted || typeof e.data!=='string') return;
  const cut=e.data.indexOf(':')+1, kind=e.data.slice(0,cut), data=JSON.parse(e.data.slice(cut));
  if(kind==='pdf-open:') {
    sizes=data.pages;
    near.clear();drawn.clear();watch.disconnect();
    $('lock').hidden=$('failed').hidden=true;
    document.title=$('name').textContent=data.name;
    $('count').textContent='of '+sizes.length;
    $('number').value=1;
    $('pages').replaceChildren(...sizes.map((_,i)=>{
      const box=document.createElement('div');
      box.dataset.page=i;
      return box;
    }));
    place();
    for(const box of $('pages').children) watch.observe(box);
  }
  if(kind==='pdf-page:' && near.has(data.page) && data.png) {
    const picture=new Image();
    picture.alt='Page '+(data.page+1);
    picture.src='data:image/png;base64,'+data.png;
    $('pages').children[data.page].replaceChildren(picture);
  }
  if(kind==='pdf-go:') go(data.page);
  if(kind==='pdf-locked:') {
    $('lock').hidden=false;
    $('lockText').textContent=data.again?'That is not its password. Try again:':'This PDF is locked. Its password:';
    $('password').value='';
    $('password').focus();
  }
  if(kind==='pdf-failed:') {$('pages').replaceChildren();$('failed').hidden=false;$('lock').hidden=true}
});
$('lock').onsubmit=e=>{e.preventDefault();tell('password',{text:$('password').value});$('password').value=''};
$('number').onchange=()=>{go(Number($('number').value)-1||0);$('number').blur()};
$('less').onclick=()=>resize(Math.max(.25,scale()/1.2));
$('more').onclick=()=>resize(Math.min(5,scale()*1.2));
$('fit').onclick=()=>resize(0);
$('copy').onclick=()=>tell('copy',{page:current});
$('save').onclick=()=>tell('save');
tell('ready');
