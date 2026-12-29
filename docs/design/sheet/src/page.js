// The drawing of the spreadsheet: one screen of 1280 x 800, a few scenes of it.
// Address: ?bare=1&scene=sheet&size=normal&theme=light&lang=ar draws one picture only.
const Q=new URLSearchParams(location.search),S={scene:Q.get('scene')||'sheet',size:Q.get('size')||'normal',theme:Q.get('theme')||'light',lang:Q.get('lang')||'ar'};
const T=(en,ar)=>S.lang=='ar'?ar:en,NB='\u00a0';
Object.assign(SIGNS,{undo:'M9 7L4.500 11.500 9 16M5 11.500h9a5 5 0 0 1 0 10h-2',redo:'M15 7l4.500 4.500L15 16M19 11.500h-9a5 5 0 0 0 0 10h2',save:'M5 4h11l3 3v13H5zM8.500 4v5h6V4M8.500 20v-6h7v6',more:'M5 12h.01M12 12h.01M19 12h.01',
 start:'M4 6h16M4 10.500h10M4 15h16M4 19.500h10',mid:'M4 6h16M7 10.500h10M4 15h16M7 19.500h10',end:'M4 6h16M10 10.500h10M4 15h16M10 19.500h10',merge:'M4 5h16v14H4zM8 12h3M16 12h-3M9.500 10.300L11.200 12 9.500 13.700M14.500 10.300L12.800 12l1.700 1.700',wrap:'M4 6h16M4 12h13a3 3 0 0 1 0 6h-4M15 15.500L12.500 18l2.500 2.500M4 18h4',
 edge:'M4 4h16v16H4zM12 4v16M4 12h16',fill:'M6 11.500L12.500 5l6 6-6.500 6.500a1.500 1.500 0 0 1-2 0L6 13.500a1.400 1.400 0 0 1 0-2zM6 12h12',sum:'M17.500 6V4.500H6.500l6 7.500-6 7.500h11V18',chart:'M4.500 4v15.500H20M9 16v-5M13 16V7.500M17 16v-3.500',filter:'M4 5h16l-6.200 7.500V19l-3.600-2v-4.500z',dn:'M12 5v14M6.500 13.500L12 19l5.500-5.500',up:'M12 19V5M6.500 10.500L12 5l5.500 5.500'});
const ic=(n,z=20)=>`<svg class="i" width="${z}" height="${z}" viewBox="0 0 24 24" aria-hidden="true"${n=='more'?' style="stroke-width:3"':''}><path d="${SIGNS[n]}"/></svg>`;
const figure='<svg width="15" height="22" viewBox="51 40 98 142" aria-hidden="true"><g fill="#D9824F" stroke="#D9824F" stroke-width="9" stroke-linecap="round"><circle cx="100" cy="56" r="22" stroke="none"/><path d="M86 84Q100 79 114 84L109 130H91Z" stroke="none"/><path d="M89 90Q70 82 60 58M111 90Q130 82 140 58M95 128L89 166M105 128L111 166" fill="none"/></g></svg>';
const BOX={small:[430,200,420,340],normal:[150,62,980,620],half:[646,46,628,656],full:[0,40,1280,760]};

// ---- the sheet: invented figures, everything else is worked out here
const ROWS=[['Salaries','أجور الموظفين',48500000,41230500],['Bonuses and benefits','منح وتعويضات',12800000,11944200],['Office supplies','لوازم المكاتب',3200000,2187450],['Maintenance','صيانة العتاد',2450000,2612300],['Training','التكوين',1900000,845000],['Transport and missions','النقل والمهمات',2750000,2101600],['Electricity and gas','الكهرباء والغاز',4100000,3688920],['Internet and telephone','الإنترنت والهاتف',1350000,1296000]];
const num=(n,d=2)=>{const [a,b]=Math.abs(n).toFixed(d).split('.');return (n<0?'-':'')+a.replace(/\B(?=(\d{3})+$)/g,NB)+(b?','+b:'')};
const ltr=t=>`<bdi dir="ltr">${t}</bdi>`,money=n=>ltr(num(n))+NB+T('DA','د.ج'),pct=x=>ltr(num(x*100,1)+NB+'%');
const LET='ABCDEFGHIJKLMNOP',W=[52,190,165,165,165,96];
const TOT=[2,3].map(k=>ROWS.reduce((s,r)=>s+r[k],0));
function cell(c,r){ // what a cell shows: [html, style]
 const C=LET[c],st=['','start','end','end','end','end'][c]||'';
 if(r==1&&c==0)return [T('Operating budget 2026','ميزانية التسيير 2026'),'font-size:19px;font-weight:600'];
 if(r==2&&c==0)return [T('Example figures only','أرقام للعرض فقط'),'font-size:12px;color:var(--muted)'];
 if(r==4&&c<6)return [`<b>${T(['No.','Item','Approved','Spent','Left','Used'][c],['الباب','البيان','المعتمد','المستهلك','الباقي','النسبة'][c])}</b>`,'background:var(--sel);justify-content:center'];
 if(r>4&&r<13&&c<6){const d=ROWS[r-5],left=d[2]-d[3],u=d[3]/d[2],late=S.scene=='chart';
  return [[r-4,T(d[0],d[1]),money(d[2]),money(d[3]),money(left),pct(u)][c],(c==0?'justify-content:center':c>1?'justify-content:flex-end':'')+(c==4&&left<0?';color:var(--danger)':'')+(late&&c==5?u>1?';background:var(--bad-bg)':u<.7?';background:var(--ok-bg)':'':'')];}
 if(r==13&&c<6){const [a,b]=TOT;return [`<b>${['',T('Total','المجموع'),money(a),money(b),money(a-b),pct(b/a)][c]}</b>`,'box-shadow:inset 0 2px var(--text);background:var(--card)'+(c>1?';justify-content:flex-end':'')];}
 return ['',''];
}
const raw=(c,r)=>{const d=ROWS[r-5];return c==4?`=C${r}-D${r}`:c==5?`=D${r}/C${r}`:String(d[c])};
const col=t=>t.replace(/(C5:C12)/,'<span style="color:var(--r1)">$1</span>').replace(/(D5:D12)/,'<span style="color:var(--r2)">$1</span>');

function grid(w,h){
 const z=S.size,ed=S.scene=='formula',c0=z=='small'?1:0,r0=z=='small'?(ed?8:4):1,hh=22,hw=44,out=[];
 const cw=c=>W[c]||96,rh=r=>r==1?34:26,X=c=>{let x=hw;for(let i=c0;i<c;i++)x+=cw(i);return x},Y=r=>{let y=hh;for(let i=r0;i<r;i++)y+=rh(i);return y};
 const pc=z=='small'?2:z=='half'?3:4,at=(x,y,ww,hhh,cls,html='',st='')=>out.push(`<div class="${cls}" style="inset-inline-start:${x}px;top:${y}px;width:${ww}px;height:${hhh}px;${st}">${html}</div>`);
 const sel=ed?[pc,13,pc,13]:[pc,5,pc,12];
 for(let c=c0;X(c)<w;c++)for(let r=r0;Y(r)<h;r++){
  if(r<3&&c<6){if(c==0)at(X(0),Y(r),X(6)-X(0),rh(r),'c',...cell(0,r));continue}
  const [t,st]=cell(c,r);at(X(c),Y(r),cw(c),rh(r),'c'+(!ed&&c==pc&&r>5&&r<13?' range':''),t,st)}
 for(let c=c0;X(c)<w;c++)at(X(c),0,cw(c),hh,'c h'+(c==pc?' on':''),LET[c]);
 for(let r=r0;Y(r)<h;r++)at(0,Y(r),hw,rh(r),'c h'+(r>=sel[1]&&r<=sel[3]?' on':''),r);
 at(0,0,hw,hh,'c h');
 if(ed){
  const top=Math.max(hh,Y(Math.max(r0,5))),bot=Y(13);
  if(pc!=2||z!='small')at(X(2),top,cw(2),bot-top,'ref','','border-color:var(--r1)');
  else at(X(2),top,cw(2),bot-top,'ref','','border-color:var(--r1)');
  const f=col('=SUM(C5:C12)-SU')+'<i class="car"></i>';
  at(X(pc),Y(13)-1,Math.max(cw(pc),190),rh(13)+2,'edc',`<span dir="ltr" style="flex:1">${f}</span>`);
  const L=[['SUM','adds up numbers','مجموع الأرقام'],['SUMIF','adds what meets a condition','مجموع ما يحقق شرطًا'],['SUMIFS','the same with several conditions','بعدة شروط'],['SUMPRODUCT','multiplies, then adds','يضرب ثم يجمع']],n=z=='small'?3:4,ph=n*36+12,below=Y(14)+6+ph<h;
  at(X(pc)-(z=='small'?150:z=='half'?80:0),below?Y(14)+4:Y(13)-ph-5,z=='small'?300:330,ph,'pop',L.slice(0,n).map((q,i)=>`<div class="it${i?'':' on'}"><b dir="ltr">${q[0]}</b><small>${T(q[1],q[2])}</small></div>`).join(''));
 }else at(X(pc)-1,Y(5)-1,cw(pc)+1,Y(13)-Y(5)+1,'pick');
 if(S.scene=='chart'){
  for(let c=c0;c<6&&X(c)+cw(c)<w;c++)if(c)at(X(c)+cw(c)-23,Y(4)+3,20,20,'b',ic('chev',13),`min-width:0;padding:0;z-index:2;border-radius:5px;background:var(--win);${c==1?'color:var(--accent)':''}`);
  if(z=='full')at(X(6)+14,Y(4),372,330,'chart',chart(344,254));
  const fw=z=='small'?230:250;
  at(X(1)+4,Y(5)+2,fw,z=='small'?h-Y(5)-10:302,'pop',`<div class="it">${ic('dn',17)}${T('Sort A to Z','رتّب من الألف إلى الياء')}</div><div class="it">${ic('up',17)}${T('Sort Z to A','رتّب من الياء إلى الألف')}</div>`+(z=='small'?'':`<div class="ff" style="margin:6px 6px 4px;flex:none;color:var(--muted);gap:8px">${ic('find',16)}${T('Search the values','ابحث في القيم')}</div>`+[1,0,1,2].map((v,i)=>`<div class="it" style="min-height:32px"><i class="box${i==1?'':' on'}">${i==1?'':ic(i?'tick':'min',13)}</i>${i?T(ROWS[i-1][0],ROWS[i-1][1]):T('All','الكل')}</div>`).join('')+`<div style="display:flex;gap:8px;padding:8px 6px 4px"><span class="b p" style="height:32px">${T('Apply','طبّق')}</span><span class="b r t" style="height:32px">${T('Clear','امسح')}</span></div>`),'overflow:hidden');
 }
 out.push(`<i class="sb" style="inset-inline-end:3px;top:${hh+6}px;width:7px;height:${z=='small'?50:120}px"></i><i class="sb" style="inset-inline-start:${hw+6}px;bottom:3px;height:7px;width:${z=='small'?80:200}px"></i>`);
 return out.join('');
}

function chart(w,h){ // approved and spent, six items: the two on wages would flatten the others
 const D=[2,3,4,5,6,7].map(i=>ROWS[i]),max=5e6,l=26,b=22,ph=h-b-8,sw=(w-l)/D.length,bw=16,y=v=>8+ph*(1-v/max);
 const bar=(x,v,c)=>{const t=y(v),e=8+ph;return `<path fill="var(${c})" d="M${x} ${e}V${t+4}a4 4 0 0 1 4-4h${bw-8}a4 4 0 0 1 4 4V${e}z"/>`};
 const names=T(['Supplies','Upkeep','Training','Travel','Energy','Phone'],['لوازم','صيانة','تكوين','نقل','طاقة','هاتف']),rtl=S.lang=='ar';
 let g='';for(let v=0;v<=5;v++)g+=`<line x1="${rtl?0:l}" x2="${rtl?w-l:w}" y1="${y(v*1e6)}" y2="${y(v*1e6)}" stroke="var(--grid)"/><text x="${rtl?w-l+8:l-8}" y="${y(v*1e6)+4}" text-anchor="${rtl?'start':'end'}" direction="ltr">${v}</text>`;
 D.forEach((d,i)=>{const k=rtl?D.length-1-i:i,x=(rtl?0:l)+k*sw+(sw-2*bw-2)/2,[p,q]=rtl?[3,2]:[2,3];g+=bar(x,d[p],p==2?'--s1':'--s2')+bar(x+bw+2,d[q],q==2?'--s1':'--s2')+`<text x="${x+bw+1}" y="${h-4}" text-anchor="middle">${names[i]}</text>`});
 return `<b>${T('Approved and spent, six items','المعتمد والمستهلك، ستة أبواب')}</b><div class="lg" style="margin:2px 0 6px"><span><i style="background:var(--s1)"></i>${T('Approved','المعتمد')}</span><span><i style="background:var(--s2)"></i>${T('Spent','المستهلك')}</span><i class="sp" style="background:none"></i><span>${T('million DA','مليون د.ج')}</span></div><svg width="${w}" height="${h}" direction="ltr" style="display:block">${g}</svg>`;
}

function formats(){
 const L=[[T('General','عام'),ltr('1234,5')],[T('Number','رقم'),ltr(num(1234.5))],[T('Dinar','دينار'),money(1234.5)],[T('Percent','نسبة'),pct(.125)],[T('Date','تاريخ'),ltr('27/12/2026')],[T('Time','وقت'),ltr('14:05')],[T('Text','نص'),ltr('0042')]];
 if(S.size=='small')return `<div class="pop" style="top:42px;inset-inline-start:0;width:236px;height:198px;overflow:hidden;color:var(--text)"><div style="display:flex;justify-content:space-between"><span class="b"><b>B</b></span>${['fill','edge','mid','merge'].map(n=>`<span class="b">${ic(n)}</span>`).join('')}</div><div style="height:1px;background:var(--line);margin:5px 8px"></div>${L.map((q,i)=>`<div class="it${i==2?' on':''}">${q[0]}<i class="sp"></i><small>${q[1]}</small></div>`).join('')}<i class="sb" style="position:absolute;inset-inline-end:3px;top:54px;width:6px;height:80px"></i></div>`;
 return `<div class="pop" style="top:42px;inset-inline-start:0;width:264px;color:var(--text)">${L.map((q,i)=>`<div class="it${i==2?' on':''}"><span style="width:16px;display:flex">${i==2?ic('tick',16):''}</span>${q[0]}<i class="sp"></i><small>${q[1]}</small></div>`).join('')}</div>`;
}

function tools(w){
 const b=(n,c='')=>`<span class="b ${c}">${ic(n)}</span>`,x=(t,c='',s='')=>`<span class="b ${c}" style="${s}">${t}</span>`,sep='<i class="sep"></i>',al=(n,c='')=>b(n,c).replace('class="i"',S.lang=='ar'?'class="i flip"':'class="i"');
 const F=`<span class="b r w">${T('Dinar','دينار')}${ic('chev',15)}${S.scene=='format'?formats():''}</span>`,B=x('<b>B</b>'),fillb=`<span class="b">${ic('fill')}<u style="background:#FFD166"></u></span>`,ink=`<span class="b"><b style="margin-top:-5px">A</b><u style="background:var(--danger)"></u></span>`;
 const file=b('folder')+b('save'),un=b('undo')+b('redo','off'),late=S.scene=='chart'?sep+b('chart')+b('filter','on'):'';
 const size=`<span class="b r w" style="min-width:${w<1100?92:104}px">${T('Normal','عادي')}${ic('chev',15)}</span>`;
 if(w<560)return file+b('undo')+sep+b('sum')+`<span class="b r t">${T('Format','التنسيق')}${ic('chev',14)}${S.scene=='format'?formats():''}</span>`+'<i class="sp"></i>'+b('more');
 if(w<800)return file+un+sep+F+sep+B+fillb+b('edge')+al('end','on')+sep+b('sum')+(S.scene=='chart'?b('filter','on'):'')+'<i class="sp"></i>'+b('find')+b('more');
 if(w<1100)return file+un+sep+F+x('%')+x(ltr(',0+'))+x(ltr(',0−'))+sep+size+B+ink+fillb+b('edge')+sep+al('end','on')+b('merge')+sep+b('sum')+late+'<i class="sp"></i>'+b('find')+b('more');
 return x(ic('folder')+T('Open','فتح'),'t')+x(ic('save')+T('Save','حفظ'),'t')+un+sep+F+x(T('DA','د.ج'),'on')+x('%')+x(ltr(',0+'))+x(ltr(',0−'))+sep+size+B+ink+fillb+b('edge')+sep+al('start')+al('mid')+al('end','on')+b('merge')+b('wrap')+sep+b('sum')+late+'<i class="sp"></i>'+b('find')+b('more');
}

function ask(){ // as Ui::question draws it: 430 wide, the main button read last; Escape takes the first one read
 const B=(t,c='r t')=>`<span class="b ${c}">${t}</span>`,box=(h,p,bs)=>`<div class="shade"></div><div class="ask"><b>${h}</b><p>${p}</p><div>${bs}</div></div>`;
 if(S.scene=='save')return box(T('Two charts may break','قد يفسد رسمان في هذا الملف'),T('You added a row. Two charts we do not show point at rows below it, and we cannot correct them. A copy keeps your original as it was.','أضفت صفا، وفي الملف رسمان لا نعرضهما يشيران إلى صفوف تحته، ولا نستطيع تصحيحهما. النسخة الأخرى تبقي ملفك الأصلي كما كان.'),B(T('Cancel','إلغاء'))+B(T('Save over it','احفظ فوقه'))+B(T('Save a copy','احفظ نسخة أخرى'),'p'));
 if(S.scene=='recover')return box(T('Unsaved work was found','وجدنا عملا لم يحفظ'),T('The app stopped before you saved. The last safety copy is from 14:32, and the file was saved at 14:20. If you open the saved file, the safety copy is kept.','توقف التطبيق قبل الحفظ. آخر نسخة احتياطية من الساعة 14:32، والملف حفظ في 14:20. إن فتحت الملف المحفوظ فالنسخة الاحتياطية تبقى.'),B(T('Open the saved file','افتح الملف المحفوظ'))+B(T('Recover','استرجع'),'p'));
 return '';
}

function draw(){
 const scr=document.getElementById('screen'),[x,y,w,h]=BOX[S.size],full=S.size=='full',dir=T('ltr','rtl'),ed=S.scene=='formula',pc=S.size=='small'?2:S.size=='half'?3:4;
 scr.dataset.theme=S.theme;scr.style.backgroundImage=`url(${ART['silk-'+S.theme]})`;
 const wb=`<span class="wb"><span>${ic('close',14)}</span><span>${ic('min',14)}</span><span>${ic(full?'unmax':'max',14)}</span></span>`;
 const name=`<bdi>${T('Budget 2026','ميزانية 2026')}</bdi>`,id=`<img src="${PIC.sheet1}" alt=""><b dir="${dir}">${name}</b>${['foreign','recover'].includes(S.scene)?'':'<i class="dot"></i>'}`; // the dot: changes not saved yet

 const top=`<div class="top">${figure}${full?`<span class="fr">${wb}<span style="width:8px"></span>${id}</span>`:`<b>Sefar OS</b><span>${T('Applications','التطبيقات')}</span><span>${T('Places','الأماكن')}</span><span>${T('System','النظام')}</span>`}<i class="sp"></i><small>CPU</small><i class="meter"><i style="width:12%;background:#3CCF9F"></i></i><small>RAM</small><i class="meter"><i style="width:31%;background:#5B8DEF"></i></i><b>${T('EN','ع')}</b>${ic('net',18)}${ic('vol',18)}<b><bdi>${T('Sun, Dec 27','الأحد 27 ديسمبر')}</bdi></b><b>14:36</b></div>`;
 const dock=full?'':`<div class="dock">${['launcher','files','terminal','assistant','mon','activity','settings','sheet1'].map(n=>`<span class="${n=='sheet1'?'on':''}"><img src="${PIC[n]}" alt=""></span>`).join('')}</div>`;
 const f=ed?col('=SUM(C5:C12)-SU')+'<i class="car"></i>':raw(pc,5),note=S.scene=='foreign';
 const gh=h-(full?0:46)-50-42-38-(note?44:0),range=[2,3].includes(pc)?TOT[pc-2]:TOT[0]-TOT[1],vals=pc==4?range:range;
 const stat=ed?`<span class="st">${T('Enter to finish, Esc to cancel','Enter للإدخال، وEsc للإلغاء')}</span>`:`<span class="st"><span>${T('Sum','المجموع')}: ${money(vals)}</span>${w>800?`<span>${T('Average','المتوسط')}: ${money(vals/8)}</span>`:''}${w>560?`<span>${T('Count','العدد')}: 8</span>`:''}</span>`;
 const tabs=w<560?`<span class="tab on">2026${ic('chev',14)}</span>`:`<span class="tab on">2026</span><span class="tab">2025</span><span class="tab">${T('Summary','ملخص')}</span><span class="b" style="height:28px;min-width:28px">${ic('add',17)}</span>`;
 // gui leaves the vowel marks out, so the drawing does too
 scr.innerHTML=(top+dock+`<div class="win${full?' max':''}" style="left:${x}px;top:${y}px;width:${w}px;height:${h}px">${full?'':`<div class="title">${wb}${id}</div>`}<div class="in" dir="${dir}"><div class="tools" style="position:relative;z-index:6">${tools(w)}</div><div class="fx"><span class="nm" dir="ltr">${LET[pc]}${ed?13:5}</span><b style="color:var(--muted)">fx</b><span class="ff${ed?' ed':''}" dir="ltr">${f}</span></div>${note?`<div class="note">${ic('warn',19)}<span>${w<560?T('3 things here are not shown','3 أشياء لا نعرضها'):w<800?T('3 things here are not shown. They stay in the file.','في هذا الملف 3 أشياء لا نعرضها، وستبقى فيه.'):T('3 things in this file are not shown: 2 charts and a comment. They stay in it when you save.','في هذا الملف 3 أشياء لا نعرضها: رسمان وتعليق. وستبقى فيه عند الحفظ.')}</span><i class="sp"></i><span class="b r t">${T('Details','التفاصيل')}</span><span class="b">${ic('close',16)}</span></div>`:''}<div class="grid" style="flex:none;height:${gh}px">${grid(w,gh)}</div><div class="foot">${tabs}<i class="sp"></i>${stat}</div>${ask()}</div></div>`).replace(/[\u064b-\u065f\u0670]/g,'');
 fit();
}
function fit(){const f=document.getElementById('fit'),k=Q.get('bare')?1:Math.min(1,f.clientWidth/1280);document.getElementById('screen').style.transform=k<1?`scale(${k})`:'';f.style.height=800*k+'px'}
const PICK={n0:[['scene',[['sheet','الورقة'],['formula','كتابة معادلة'],['format','شكل الرقم'],['foreign','ملف غريب'],['save','قبل الحفظ'],['recover','بعد انقطاع'],['chart','رسم وتصفية (المرحلة 3)']]]],
 n1:[['size',[['small','صغيرة'],['normal','عادية'],['half','نصف الشاشة'],['full','مكبّرة']]],['theme',[['light','فاتح'],['dark','داكن']]],['lang',[['ar','العربية'],['en','English']]]]};
function navs(){for(const n in PICK){const e=document.getElementById(n);e.innerHTML='';PICK[n].forEach(([k,L],i)=>{if(i){const s=document.createElement('span');s.style.width='14px';e.append(s)}L.forEach(([v,t])=>{const b=document.createElement('button');b.textContent=t;b.setAttribute('aria-pressed',S[k]==v);b.onclick=()=>{S[k]=v;navs();draw()};e.append(b)})})}}
if(Q.get('bare'))document.body.className='bare';
navs();draw();addEventListener('resize',fit);
