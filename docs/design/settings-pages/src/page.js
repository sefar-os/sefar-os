// Drawing the screen, painting its glass, and answering clicks.
const $=s=>document.querySelector(s),pics={},H=document.documentElement;let scale=1,shown=0,flash='';
PIECES.unshift(['.cb.go2','on'],['.nav .on','on']);
{const p=PIECES.find(x=>x[1]=='panel');p[0]=p[0].replace('.pad .card','#page .card')}
{const p=PIECES.find(x=>x[0].startsWith('.cb,'));p[0]='.cb:not(.go2),.seg,.wb span'}
const wallKey=()=>({waves:'silk-dark',night:'tassili-dark'}[st.wall]||(['plain','mine'].includes(st.wall)?st.wall+(st.wall=='mine'?V.fit:''):st.wall+'-'+st.theme));
async function wallUrl(k){if(ART[k])return ART[k];const c=document.createElement('canvas');c.width=1280;c.height=800;const x=c.getContext('2d');
 if(k=='plain'){const g=x.createLinearGradient(0,0,0,800);g.addColorStop(0,'#0b1220');g.addColorStop(1,'#18283f');x.fillStyle=g;x.fillRect(0,0,1280,800)}
 else{const i=new Image;i.src=DATAURI['../basic-apps/photo.jpg'];await i.decode();const f=k=='minefill'?Math.max(1280/i.width,800/i.height):Math.min(1280/i.width,800/i.height),w=i.width*f,h=i.height*f;x.fillStyle='#0b1220';x.fillRect(0,0,1280,800);x.drawImage(i,(1280-w)/2,(800-h)/2,w,h)}
 return ART[k]=c.toDataURL('image/jpeg',.9)}
async function wall(){const k=wallKey();return pics[k]||(pics[k]=await Glass.picture(await wallUrl(k)))}
const through=a=>{let x=st.glass=='off'?1:1-Math.min(1,(1-a)*Math.min(st.theme=='light'?1.2:1.35,(2+ +st.glass)/4));return V.contrast?1-(1-x)*.25:x};
// A pane costs time once: the same pane at the same place is copied from then on.
const memo=new Map;
function paint(p,root=$('#screen'),quick){const box=$('#screen').getBoundingClientRect(),light=st.theme=='light'?1:0,s=quick?.75:Math.min(2,Math.max(1,Math.ceil(devicePixelRatio*scale-.05))),off=st.glass=='off',pg=$('#page')?.getBoundingClientRect(),hour=V.daylight?hourNow():12;
 const at=Object.entries({w:wallKey(),t:st.theme,g:st.glass,c:V.contrast,h:hour,a:V.accent}).flat().join();
 for(const e of root.querySelectorAll('.g,.lg')){const k=KIND[e.dataset.kind],b=e.getBoundingClientRect();if(!b.width)continue;if($('#page')?.contains(e)&&(b.bottom<pg.top-4||b.top>pg.bottom+4)){e.dataset.late=1;continue}
  const w=b.width/scale,h=b.height/scale,x=(b.left-box.left)/scale,y=(b.top-box.top)/scale,r=parseFloat(getComputedStyle(e).borderTopLeftRadius)||0,c=e.querySelector(':scope>canvas'),id=[e.dataset.kind,x.toFixed(1),y.toFixed(1),w.toFixed(1),h.toFixed(1),r,s,at].join('|');delete e.dataset.late;
  let m=quick?null:memo.get(id);
  if(!m){m=quick?c:document.createElement('canvas');Glass.draw(m,p,{x,y,w,h,r,s,band:off?2:k.band,thick:off?.01:k.thick,rim:off?1:k.rim?k.rim[light]:light&&k.f?.62:.22,alpha:through(k.a[light]),tint:e.dataset.kind=='on'?ACC[V.accent][light]:(k.t||[D,W])[light],body:k.body||'frost',light:!!light,sun:Glass.sun(hour)});
   if(quick)continue;if(memo.size>500)memo.clear();memo.set(id,m)}
  c.width=m.width;c.height=m.height;c.getContext('2d').drawImage(m,0,0)}}
// The accent as coloured glass, dark enough for white words on it.
const ACC=[[[33,100,202],[36,90,178]],[[18,112,110],[16,104,102]],[[124,62,172],[120,58,168]],[[178,70,28],[172,64,24]],[[24,116,64],[20,110,58]]],ACH=['3084EF','209F9D','9956CB','F17346','35B56D'];
function pieces(root){for(const[q,k]of PIECES)root.querySelectorAll(q).forEach(e=>{if(e.classList.contains('lg')||e.classList.contains('g'))return;e.classList.add('lg');e.dataset.kind=k;e.prepend(document.createElement('canvas'))})}
const bar=()=>g('bar','cap long','',`${figure}<b class="logo">Sefar OS</b><span>${T('Applications','التطبيقات')}</span><span>${T('Places','الأماكن')}</span><span>${T('System','النظام')}</span><span>${T('Dev Tools','أدوات المطور')}</span><i class="sp"></i>${V.meters?'<small>CPU</small><i class="meter"><i style="width:34%;background:#3CCF9F"></i></i><small>RAM</small><i class="meter"><i style="width:53%;background:#5B8DEF"></i></i>':''}<b>${{ar:'ع',en:'EN',fr:'FR'}[V.kLang]}</b>${sign(V.wifi&&V.net?'wifi':'net',18)}${V.dnd?sign('bell',18):''}<b><bdi>${T('Fri, Dec 25','الجمعة 25 ديسمبر')}</bdi></b><b class="n" dir="${T('ltr','rtl')}">${hhmm(V.secs)} ${half()}</b>`);
const list=()=>ORDER.map(gr=>gr.map(k=>`<p class="${st.page==k&&!st.find?'on':''}" ${act('page',k)}>${pic(k,22)}${T(PAGES[k][0],PAGES[k][1])}</p>`).join('')).join('<hr>');
const plain=s=>s.toLowerCase().replace(/[أإآ]/g,'ا').replace(/ة/g,'ه').replace(/ى/g,'ي').replace(/[\u064b-\u0652]/g,'').replace(/[-‐]/g,'');
function found(){const w=plain(st.find).split(/\s+/).filter(Boolean),r=WORDS.filter(x=>{const t=plain([x[2],x[3],x[4],...PAGES[x[0]].slice(0,2)].join(' '));return w.every(q=>t.includes(q))});
 return r.length?card('found','',r.map(x=>`<div class="found" ${act('hit',x[0]+':'+x[1])}>${pic(x[0],28)}<span>${T(x[2],x[3])}<small>${T(PAGES[x[0]][0],PAGES[x[0]][1])}</small></span>${sign(T('fwd','back'),14)}</div>`).join('')):card('found','',`<div style="text-align:center;padding:26px 0"><b>${T('Nothing found','لا نتائج')}</b><p class="soft2">${T('Try a shorter word, such as “lock” or “sound”.','جرّب كلمة أقصر، مثل «قفل» أو «صوت».')}</p></div>`)}
const body=()=>st.find?found():PAGES[st.page][3]();
const head=()=>`<h2>${st.find?T('Search','بحث'):T(PAGES[st.page][0],PAGES[st.page][1])}</h2>${!st.find&&ADMIN.includes(st.page)?`<span class="cb lockchip" ${act('flip','unlocked')}>${sign(V.unlocked?'open':'lock',15)}${V.unlocked?T('Unlocked by mimi','مفتوح بواسطة <bdi>mimi</bdi>'):T('Unlock to change','افتح القفل للتغيير')}</span>`:''}`;
async function draw(){const me=++shown;H.dataset.theme=st.theme;H.dataset.contrast=V.contrast;H.dataset.calm=V.calm;H.style.setProperty('--accent','#'+ACH[V.accent]);const col=ACC[V.accent][st.theme=='light'?1:0];H.style.setProperty('--on',`rgb(${col})`);
 const p=await wall();if(me!=shown)return;const sc=$('#screen'),y=$('#page')?.scrollTop||0,ly=$('.nav .list')?.scrollTop||0,ae=document.activeElement?.id;sc.style.backgroundImage=`url(${await wallUrl(wallKey())})`;
 sc.innerHTML=bar()+(V.icons?deskIcons():'')+g('window','win set-win','',`<div class="title"><div class="wb">${['close','min','max'].map(k=>`<span class="w-${k}"><u></u>${sign(k,12)}</span>`).join('')}</div>${pic('settings',20)}<b>${T('Settings','الإعدادات')}</b></div><div class="body" dir="${T('ltr','rtl')}"><div class="cols"><div class="nav"><label class="cb seekbar">${sign('find',18)}<input id="seek" type="search" placeholder="${T('Search settings','ابحث في الإعدادات')}" value="${st.find}"></label><div class="list">${list()}</div></div><div class="pg"><header>${head()}</header><div id="page"></div></div></div></div>`)+dock(['settings']);
 $('.nav .list').scrollTop=ly;fill(p,y);pieces(sc);keepSeen();paint(p);if(ae=='seek')$('#seek').focus();
 $('#page').onscroll=scrolled;$('.nav .list').onscroll=()=>{const o=$('.nav .on');o&&paint(p,$('.nav .list'),1);clearTimeout(ws);ws=setTimeout(()=>paint(p,$('.nav .list')),120)};
 opts();note()}
let ws,ps,raf;
function scrolled(){cancelAnimationFrame(raf);raf=requestAnimationFrame(async()=>{const p=await wall();paint(p,$('#page'),1)});clearTimeout(ps);ps=setTimeout(async()=>paint(await wall(),$('#page')),140);shut()}
function keepSeen(){const l=$('.nav .list'),o=l.querySelector('.on');if(!o)return;const a=o.offsetTop-l.offsetTop;if(a<l.scrollTop+6||a+40>l.scrollTop+l.clientHeight-26)l.scrollTop=a-l.clientHeight/2}
function fill(p,y=0){const b=$('#page');b.className=ADMIN.includes(st.page)&&isLocked()&&!st.find?'locked':'';b.innerHTML=body();$('.pg header').innerHTML=head();pieces($('.pg'));b.scrollTop=y;if(flash){const c=b.querySelector(`[data-card=${flash}]`);flash='';if(c){c.scrollIntoView({block:'nearest'});c.classList.add('flash')}}}
// A change inside the page: only the page is drawn again.
async function update(y){const p=await wall(),keep=y??$('#page').scrollTop,f=document.activeElement?.dataset;const back=f&&f.act?[f.act,f.v]:null;fill(p,keep);
 const old=$('.g.cap');const t=document.createElement('div');t.innerHTML=bar();old.replaceWith(t.firstChild);paint(p,$('.pg'));paintOne(p,$('.g.cap'));if(back)document.querySelector(`#page [data-act="${back[0]}"][data-v="${CSS.escape(back[1]||'')}"]`)?.focus({preventScroll:true});note()}
function paintOne(p,e){const w={querySelectorAll:()=>[e]};paint(p,w)}
async function turn(k,f=''){shut();st.page=k;st.find='';flash=f;const s=$('#seek');if(s)s.value='';const l=$('.nav .list'),y=l.scrollTop;l.innerHTML=list();l.scrollTop=y;pieces(l);keepSeen();const p=await wall();fill(p,0);paint(p,$('.set-win'));note()}
async function relist(){const l=$('.nav .list'),y=l.scrollTop;l.innerHTML=list();l.scrollTop=y;pieces(l);paint(await wall(),l)}
function shut(){$('#pop')?.remove()}
async function popup(e,k){const had=$('#pop')?.dataset.k;shut();if(had==k)return;const o=MENUS[k],box=$('#screen').getBoundingClientRect(),b=e.getBoundingClientRect(),d=document.createElement('div');d.id='pop';d.className='lg';d.dataset.kind='menu';d.dataset.k=k;
 d.innerHTML=`<canvas></canvas><div dir="${T('ltr','rtl')}" role="listbox">${o.map(x=>`<p class="${x[5]?'no':''}" ${act('set',k+':'+x[0])}><i>${String(V[k])==x[0]?sign('tick',15):''}</i>${x[4]?pic(x[4],20):''}<span>${T(x[1],x[2])}</span>${x[3]?`<small>${x[3]}</small>`:''}</p>`).join('')}</div>`;$('#screen').append(d);
 const w=Math.max(b.width/scale,d.offsetWidth),x=(b.left-box.left)/scale,y=(b.bottom-box.top)/scale+6;d.style.width=w+'px';d.style.left=(st.lang=='ar'?x:x+b.width/scale-w)+'px';d.style.top=(y+d.offsetHeight>712?Math.max(48,(b.top-box.top)/scale-6-d.offsetHeight):y)+'px';d.querySelector('div').scrollTop=(d.querySelector('.i')?.closest('p').offsetTop||0)-120;paintOne(await wall(),d)}
const DO={
 set(v){const i=v.indexOf(':'),k=v.slice(0,i);V[k]=v.slice(i+1);shut();if(k=='accent'||k=='fit')draw();else if(k=='kLang'){const s=LAYS.find(l=>l[0]==V.kLang)[4];V[s]=1;update()}else update()},
 flip(k){V[k]=V[k]?0:1;if(['kAr','kEn','kFr'].includes(k)){if(!V.kAr&&!V.kEn&&!V.kFr)V[k]=1;const cur=LAYS.find(l=>l[0]==V.kLang);if(!V[cur[4]])V.kLang=LAYS.find(l=>V[l[4]])[0]}if(k=='wifi'&&!V.wifi)V.net='';if(k=='wifi'&&V.wifi)V.net='home';['contrast','calm','daylight','icons'].includes(k)?draw():update()},
 st(v){const i=v.indexOf(':');st[v.slice(0,i)]=v.slice(i+1);if(v=='glass:2')V.clear=50;v.startsWith('app:')||v.startsWith('tab:')?update(v.startsWith('tab')?0:undefined):draw()},
 page:k=>turn(k),hit(v){const[p,c]=v.split(':');st.tab=c=='defaults'?'default':'';turn(p,c)},
 net(k){V.net=k;update()},port(p){V.ports=V.ports.filter(x=>x!=p);update()},remove(k){V['gone_'+k]=1;st.app='';V.ask='';update()},empty(){V.emptied=1;V.asked='';update()},copy(){V.copied=1;update()},none(){}};
addEventListener('click',e=>{const b=e.target.closest('[data-act]');if(!b){if(!e.target.closest('#pop'))shut();return}if(b.closest('.locked .needs'))return;if(b.dataset.act=='drop')return popup(b,b.dataset.v);DO[b.dataset.act](b.dataset.v)});
// Sliders follow the pointer; the page is not drawn again under it.
let grab=null;const pull=e=>{const r=grab.getBoundingClientRect();let f=(e.clientX-r.left)/r.width;if(st.lang=='ar')f=1-f;put(grab,Math.round(Math.max(0,Math.min(1,f))*100))};
function put(s,v){const k=s.dataset.slide;V[k]=v;s.children[0].style.width=v+'%';s.children[1].style.insetInlineStart=v+'%';s.setAttribute('aria-valuenow',v);const o=document.querySelector(`[data-of=${k}]`);if(o)o.textContent=v+'%';if(k=='clear')st.glass=String(Math.round(v/25))}
addEventListener('pointerdown',e=>{const s=e.target.closest('[data-slide]');if(s){grab=s;s.setPointerCapture(e.pointerId);pull(e)}});addEventListener('pointermove',e=>grab&&pull(e));addEventListener('pointerup',()=>{const k=grab?.dataset.slide;grab=null;if(k=='clear')draw()});addEventListener('pointercancel',()=>grab=null);
// The try field repeats a held key by the two sliders, not by this computer's own setting.
let hold;const stop=()=>clearTimeout(hold);
addEventListener('keydown',e=>{const t=e.target;if(e.key=='Escape'){if($('#pop'))shut();else if(t.id=='seek'){t.value='';st.find='';update(0);relist()}return}
 if(t.id=='try'&&e.key.length==1&&!e.metaKey&&!e.ctrlKey){e.preventDefault();if(e.repeat)return;stop();const put=()=>t.setRangeText(e.key,t.selectionStart,t.selectionEnd,'end'),every=()=>{put();hold=setTimeout(every,220-V.rate*1.9)};put();hold=setTimeout(every,150+V.delay*8.5);return}
 const s=t.closest?.('[data-slide]');if(s&&/^Arrow/.test(e.key)){e.preventDefault();const up=e.key=='ArrowUp'||e.key==(st.lang=='ar'?'ArrowLeft':'ArrowRight');put(s,Math.max(0,Math.min(100,V[s.dataset.slide]+(up?5:-5))));if(s.dataset.slide=='clear')draw();return}
 if((e.key=='Enter'||e.key==' ')&&t.dataset?.act){e.preventDefault();t.click()}});
addEventListener('keyup',stop);addEventListener('blur',stop);
addEventListener('input',e=>{if(e.target.id=='seek'){const was=!!st.find;st.find=e.target.value.trim();shut();update(0);if(was!=!!st.find)relist()}if(e.target.dataset.in=='host'){V.host=e.target.value}});
const B=(k,v,t)=>`<button data-act="st" data-v="${k}:${v}" aria-pressed="${st[k]==v}">${t}</button>`;
function opts(){$('#opts').innerHTML=B('lang','ar','عربي')+B('lang','en','English')+'<i class="gap"></i>'+B('theme','light','فاتح')+B('theme','dark','داكن')+'<i class="gap"></i>'+B('wall','silk','حرير سفار')+B('wall','tassili','طاسيلي')+'<i class="gap"></i>'+`<button data-act="st" data-v="glass:2" aria-pressed="${st.glass!='off'}">زجاج</button>`+B('glass','off','بلا زجاج')}
const mark=k=>`<span class="v ${NOTES[k][0]}">${VERD[NOTES[k][0]]}</span>`;
function note(){$('#note').innerHTML=st.find?'':mark(st.page)+`<span>${NOTES[st.page][1]}</span>`}
function fit(){scale=st.bare?1:Math.min(1,(document.body.clientWidth-(innerWidth<=600?24:40))/1280);$('#screen').style.transform=`scale(${scale})`;$('#fit').style.width=1280*scale+'px';$('#fit').style.height=800*scale+'px'}
$('#needs').innerHTML=ORDER.flat().map(k=>`<tr><td><a role="button" tabindex="0" data-act="top" data-v="${k}">${PAGES[k][1]}</a></td><td>${WHAT[k]}</td><td>${mark(k)}</td></tr>`).join('');
DO.top=k=>{turn(k);scrollTo({top:0,behavior:'smooth'})};
let rs;addEventListener('resize',()=>{fit();clearTimeout(rs);rs=setTimeout(draw,120)});
(async()=>{if(st.bare)document.body.classList.add('bare');for(const[k,v]of Q)if(k.startsWith('v.'))V[k.slice(2)]=/^\d$/.test(v)?+v:v;await document.fonts.load('15px Readex');await document.fonts.load('600 15px Readex');fit();await draw();if(st.y!='0'){$('#page').scrollTop=+st.y;paint(await wall(),$('#page'))}if(st.open){popup(document.querySelector(`[data-act=drop][data-v=${st.open}]`),st.open)}if(st.bare)document.title='ready'})();
