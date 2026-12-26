// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

'use strict';
const $ = selector => document.querySelector(selector);
const native = new URLSearchParams(location.search).get('native') === '1';
document.body.classList.toggle('preview', !native);
{
  const appearance = matchMedia('(prefers-color-scheme: light)');
  const follow = () => document.documentElement.classList.toggle('light', appearance.matches);
  follow();
  if (!native) appearance.addEventListener('change', follow);
}
// Sefar Display owns the frame. Keep the mock window controls in previews only.
if (native) {
  for (const action of ['minimize','maximize','close']) {
    document.querySelector('#titlebar [data-action="'+action+'"]').remove();
  }
}
const paths = {
  plus:'M4 12h16M12 4v16', minus:'M4 12h16', square:'M4 4h16v16H4z', close:'M5 5l14 14M5 19L19 5',
  globe:'M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M3 12h18M12 3c-6 4-6 14 0 18 6-4 6-14 0-18M5 6q7 5 14 0M5 18q7-5 14 0',
  back:'M21 12H3m8-8-8 8 8 8', forward:'M3 12h18m-8-8 8 8-8 8',
  reload:'M21 4v6h-6m5.8-.5a9 9 0 1 0-.4 6', shield:'M12 2Q7 5 4 5v7q0 5 8 10 8-5 8-10V5q-3 0-8-3z',
  star:'M12 2l3.1 6.6 7.2.9-5.2 5 .9 7.2-6-3.5-6.3 3.5 1.2-7.2-5.2-5 7.2-.9z',
  download:'M12 2v14m-7-6 7 7 7-7M4 21h16', menu:'M3 5h18M3 12h18M3 19h18',
  search:'M17 10a7.5 7.5 0 1 1-15 0 7.5 7.5 0 0 1 15 0m-2 5 7 7',
  mic:'M8.5 5a3.5 3.5 0 0 1 7 0v7a3.5 3.5 0 0 1-7 0zM4.5 11a7.5 7.5 0 0 0 15 0M12 19v3',
  mail:'M4 5h16q2 0 2 2v10q0 2-2 2H4q-2 0-2-2V7q0-2 2-2zM3 6l9 7 9-7',
  files:'M2 6q0-2 2-2h5l2 2h9q2 0 2 2v10q0 2-2 2H4q-2 0-2-2zM2 9h20',
  news:'M5 7H2v12q0 2 2 2h16q2 0 2-2V5q0-2-2-2H6q-1 0-1 1v15q0 2-1 2M8 6h11M8 9h11M15 12h4m-4 3h4m-4 3h4',
  bookmarks:'M5.5 21V4q0-2 2-2h9q2 0 2 2v17L12 16z',
  history:'M12 7v5l3.5 2M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0',
  key:'M13.5 8.5a5 5 0 1 1-10 0 5 5 0 0 1 10 0M12.2 12l8.3 8.3M16.6 16.4l2.6-2.6',
  settings:'M3 5h10m4 0h4M3 12h4m4 0h10M3 19h10m4 0h4M17 5a2 2 0 1 1-4 0 2 2 0 1 1 4 0M11 12a2 2 0 1 1-4 0 2 2 0 1 1 4 0M17 19a2 2 0 1 1-4 0 2 2 0 1 1 4 0'
};
function icon(name) {
  let body = '<path d="'+paths[name]+'"/>';
  if (name === 'profile') body = '<defs><linearGradient id="p" x2="0" y2="1"><stop stop-color="#8c98ac"/><stop offset="1" stop-color="#192638"/></linearGradient></defs><circle cx="12" cy="12" r="11.5" fill="url(#p)" stroke="#ffffff44"/><path stroke="none" fill="#d1d5dd" d="M12 5a3.7 3.7 0 1 0 .01 0M4.5 20a8 6 0 0 1 15 0q-7 6-15 0"/>';
  if (name === 'pin') body = '<path fill="white" fill-rule="evenodd" stroke="none" d="M12 22Q4 13 4 9a8 8 0 0 1 16 0q0 4-8 13M12 6a3 3 0 1 0 .01 0"/>';
  if (name === 'news') body += '<path d="M8 12h4v6H8z" stroke="#ffad56"/>';
  const weight = ['files','mail','bookmarks','news','plus'].includes(name) ? 1.2 : 1.65;
  return '<svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linejoin="round" stroke-linecap="round" stroke-width="'+weight+'">'+body+'</svg>';
}
for(const el of document.querySelectorAll('[data-icon]')) el.innerHTML = icon(el.dataset.icon);
for(const el of document.querySelectorAll('button[aria-label]')) el.title = el.ariaLabel;
let state = {activeId:1,tabs:[{id:1,url:'',title:'New Tab'}]};
const current = () => state.tabs.find(tab => tab.id === state.activeId);
let serial = 0;
let shownAddress = '';
let pendingTimer;
function dispatch(action, args = {}) {
  if(native) {
    // Give feedback before creating a renderer. Only Chromium can confirm
    // the page title, address and loading state.
    if(action === 'navigate' || action === 'reload') {
      const tab = $('#tabs .selected');
      if(tab) {
        clearTimeout(pendingTimer);
        tab.classList.add('pending');
        pendingTimer = setTimeout(() => tab.classList.remove('pending'), 15000);
      }
    }
    location.hash = encodeURIComponent(JSON.stringify({action,...args, nonce:++serial}));
    return;
  }
  // In a standalone preview the host browser handles web navigation.
  if(action === 'navigate') location.assign(args.url);
  if(action === 'newTab') {
    state.activeId = Math.max(0,...state.tabs.map(t=>t.id))+1;
    state.tabs.push({id:state.activeId, title:'New Tab',url:''});
  }
  if(action === 'selectTab') state.activeId = args.id;
  if(action === 'closeTab') {
    const index = state.tabs.findIndex(t=>t.id===args.id);
    state.tabs.splice(index,1);
    if(!state.tabs.length) return dispatch('newTab');
    if(!current()) state.activeId = state.tabs[Math.min(index,state.tabs.length-1)].id;
  }
  if(action === 'maximize') document.body.classList.toggle('preview');
  if(action === 'close') window.close();
  if(action === 'minimize') document.body.classList.add('preview');
  if(action === 'reload') location.reload();
  if(action === 'home') $('#url').value = '';
  render();
}
const panel = $('#panel');
let lastToolbarHeight = 0;
const store = (key,data) => {try{localStorage.setItem(key,JSON.stringify(data))}catch{}};
function read(key,def) {
  try {return JSON.parse(localStorage.getItem(key)) ?? def} catch {return def}
}
let bookmarks = read('bookmarks',[]), custom = read('links',[]);
// Natively the browser keeps these in the person's folder, and answers each
// change with the new lists. This page has no storage that lasts.
let saved = false;
// The line about a file goes away with the page it was shown over.
let told = {page:'',time:0};
// What sites may do, as the person answered.
let sites = {};
function keep(list,item) {
  if(native) return dispatch('save',{list,...item});
  (list==='bookmarks'?bookmarks:custom).push(item);
  store(list,list==='bookmarks'?bookmarks:custom);
}
function drop(list,url) {
  if(native) return dispatch('unsave',{list,url});
  const items = list==='bookmarks'?bookmarks:custom;
  const index = items.findIndex(item=>item.url===url);
  if(index>=0) items.splice(index,1);
  store(list,items);
}
const engines = {DuckDuckGo:'https://duckduckgo.com/?q=', Google:'https://www.google.com/search?q=', Bing:'https://www.bing.com/search?q='};
let engine = read('engine','DuckDuckGo');
function webURL(raw) {
  const str = raw.trim();
  if(!str || /\s/.test(str)) return null;
  if (/^[a-z][\w+.-]*:/i.test(str) && !/^https?:\/\//i.test(str) &&
      !/^[\w.-]+:\d+(?:\/|$)/.test(str)) return null;
  try {
    const u = new URL(/^https?:\/\//i.test(str) ? str : 'https://'+str);
    if(!['https:','http:'].includes(u.protocol) || u.username || u.password) return null;
    if(!u.hostname.includes('.') && !str.includes('://') && u.hostname!=='localhost' && !u.hostname.startsWith('[')) return null;
    return u.href;
  } catch {return null}
}
function navigate(raw,search=false) {
  if(!raw.trim()) return;
  if(!search && /^sefar:\/\/history\/?$/i.test(raw.trim())) {document.activeElement.blur();return showHistory()}
  const diagnostic = native && !search && /^sefar:\/\/gpu\/?$/i.test(raw.trim());
  const url = diagnostic ? 'sefar://gpu' :
      ((!search && webURL(raw)) || engines[engine]+encodeURIComponent(raw.trim()));
  if(panel.open) panel.close();
  document.activeElement.blur();
  dispatch('navigate',{url});
}
function render() {
  const active = current();
  if(!active) return;
  // Over a page only the toolbar, its menus and its questions are drawn.
  document.documentElement.classList.toggle('page',!!state.page);
  document.documentElement.classList.toggle('full',!!state.full);
  if(!state.pick && $('#files').open) {$('#files').close();settle()}
  $('#stopped').hidden = !active.stopped;
  const history = isHistory(active) && !state.page;
  $('main').hidden = !!active.stopped || !!state.page || history;
  $('#history').hidden = !history;
  if(history && !historyShown) freshHistory();
  historyShown = history;
  if(!$('#find').hidden && !state.page) closeFind();
  $('#popup').hidden = !state.popup;
  $('#popup span').textContent = state.popup ? 'A pop-up from '+state.popup+' was blocked.' : '';
  $('#key').hidden = !state.logins;
  $('#login').hidden = !state.login;
  if(state.login) {
    const {site,name,update} = state.login;
    $('#login span').textContent = (update?'Change the saved password':'Save the password')+(name?' of '+name:'')+' for '+site.replace(/^https:\/\//,'')+'?';
    $('#login [data-action=loginSave]').textContent = update?'Change':'Save';
  }
  if($('#zoom')) $('#zoom').textContent = (state.zoom||100)+'%';
  showMenu();
  showQuestion();
  layout();
  const tabs = $('#tabs');
  // Keep existing buttons (and any active pointer press) across title
  // and loading changes. Only scroll when the active tab changes.
  const selected = tabs.querySelector('.selected');
  const previous = new Map(Array.from(tabs.children, item=>[item.dataset.id,item]));
  for(const [index,tab] of state.tabs.entries()) {
    const id = String(tab.id);
    let item = previous.get(id);
    if(!item) {
      item = document.createElement('div');
      item.dataset.id = id;
      item.innerHTML = '<button role="tab">'+icon('globe')+'<span></span></button><button aria-label="Close tab">'+icon('close')+'</button>';
      item.firstChild.onclick = () => dispatch('selectTab',{id:tab.id});
      item.lastChild.onclick = () => dispatch('closeTab',{id:tab.id});
      item.onauxclick = e => {if(e.button===1)dispatch('closeTab',{id:tab.id})};
    }
    previous.delete(id);
    if (tabs.children[index] !== item) tabs.insertBefore(item,tabs.children[index] || null);
    item.className = tab===active ? 'tab selected' : 'tab';
    item.firstChild.setAttribute('aria-selected',String(tab===active));
    const picture = isHistory(tab) ? 'history' : 'globe';
    if(item.dataset.icon !== picture) {
      item.dataset.icon = picture;
      item.querySelector('svg').outerHTML = icon(picture);
    }
    const title = isHistory(tab) ? 'History' : tab.loading && !tab.title ? 'Loading…' : tab.title || tab.url || 'New Tab';
    const label = item.querySelector('span');
    if(label.textContent !== title) label.textContent = title;
    item.setAttribute('aria-busy', String(!!tab.loading));
    item.classList.toggle('listens',!!tab.listens);
    item.firstChild.title = tab.listens ? 'This page is using the microphone' : '';
  }
  for(const item of previous.values()) item.remove();
  const next = tabs.querySelector('.selected');
  if(next !== selected) next.scrollIntoView({block:'nearest',inline:'nearest'});
  // A new tab has the keyboard in its empty address; a page opened there
  // still shows its own, unless the person has begun to type.
  const address = $('#url');
  if(document.activeElement!==address || (!address.value && !shownAddress)) address.value = shownAddress = addressOf(active);
  $('[data-action=back]').disabled = !active.canGoBack;
  $('[data-action=forward]').disabled = !active.canGoForward;
  $('#reload').dataset.action = active.loading?'stop':'reload';
  $('#reload').innerHTML = icon(active.loading?'close':'reload');
  $('#reload').ariaLabel = $('#reload').title = active.loading?'Stop':'Reload';
  $('[data-action=star]').classList.toggle('saved',bookmarks.some(b=>b.url===active.url));
  if(!$('#failed').hidden && told.page!==active.id+' '+active.url && Date.now()-told.time>3000) {
    $('#failed').hidden=true;
    layout();
  }
}
function received(text) {
  const cut = text.indexOf(':')+1;
  const kind = text.slice(0,cut), data = () => JSON.parse(text.slice(cut));
  if(kind==='sefar-data:') {
    ({bookmarks,links:custom,saved,sites={}} = data());
    const name = data().engine;
    if(engines[name]) engine = name;
    shortcuts();
    render();
    if(panel.open && refresh) refresh();
  }
  if(kind==='sefar-history:') listHistory(data());
  if(kind==='sefar-act:') act(data().act);
  if(kind==='sefar-loads:') listLoads(data().items);
  if(kind==='sefar-saved:') {
    const {name}=data();
    tellFile(name?'“'+name+'” is saved in your Downloads folder.':'The page could not be saved as a PDF.');
  }
  if(kind==='sefar-logins:') listLogins(data());
  if(kind==='sefar-filled:' && !data().done) tellFile('This page has no sign-in fields to fill.');
  if(kind==='sefar-files:') listFiles(data());
  if(kind==='sefar-found:') {
    const {count,current:at} = data();
    $('#found').textContent = count ? at+' / '+count : 'No results';
  }
}
window.addEventListener('message',e=>{
  if(native && e.source===null && e.isTrusted && typeof e.data==='string' && !e.data.startsWith('sefar-state:')) received(e.data);
  if(native && e.source===null && e.isTrusted && typeof e.data==='string' && e.data.startsWith('sefar-state:')) {
    clearTimeout(pendingTimer);
    const previous = state.activeId;
    state = JSON.parse(e.data.slice(12));
    document.documentElement.classList.toggle('light', state.light === true);
    if (Number.isInteger(state.accent) && state.accent >= 0 && state.accent <= 0xffffff) {
      const color = '#' + state.accent.toString(16).padStart(6, '0');
      document.documentElement.style.setProperty('--accent', color);
      document.documentElement.style.setProperty('--action', color);
    }
    if (historyOpening && previous !== state.activeId) {
      historyOpening = false;
      historyTab = state.activeId;
    }
    if (previous !== state.activeId) $('#url').blur();
    render();
    if (historyShown && !state.selectAddress) {
      if (previous !== state.activeId) $('#historyQuery').focus();
    } else if (state.selectAddress || (previous !== state.activeId && !current().url)) {
      $('#url').focus();
      $('#url').select();
    }
  }
});
function layout() {
  // The native view shrinks to the toolbar when a page is displayed.
  // Keep the width-based scale stable across that resize.
  const scale = Math.max(.68,Math.min(1.25,innerWidth/1586,native ? 1.25 : innerHeight/992));
  $('#window').style.zoom = scale;
  // A box waits for the view to grow over the page: never squeezed in the bar.
  document.documentElement.classList.toggle('low',native && innerHeight<260);
  placeMenu();
  const height = Math.ceil($('header').getBoundingClientRect().height);
  if(native && height !== lastToolbarHeight) {
    lastToolbarHeight = height;
    dispatch('toolbar',{height});
  }
}
window.addEventListener('resize',layout);
function shortcuts() {
  const row = $('#shortcuts');
  row.replaceChildren();
  for(const [name,action,url] of [['Mail','mail'],['Files','files'],['News','news'],['Bookmarks','bookmarks'],...custom.map(link=>[link.name,'link',link.url]),['Add','add']]) {
    const b=document.createElement('button');
    b.dataset.action=action;
    b.innerHTML='<i>'+icon(action==='add'?'plus':action==='link'?'globe':action)+'</i><span></span>';
    b.lastChild.textContent=name;
    if(url) b.onclick=()=>navigate(url);
    row.append(b);
  }
}
// Redraws the open panel when what it lists has changed.
let refresh = null;
function show(title,info='') {
  refresh = null;
  $('#heading').textContent=title;
  $('#contents').textContent=info;
  if(!panel.open) {
    if(native) dispatch('overlay',{open:true});
    panel.showModal();
  }
}
function option(label,fn) {
  const b=document.createElement('button');
  b.textContent=label;
  b.onclick=fn;
  $('#contents').append(b);
}
function editor(bookmark) {
  show(bookmark?'Add bookmark':'Add shortcut');
  const form=document.createElement('form');
  form.innerHTML='<input required maxlength="40" placeholder="Name" aria-label="Name"><input required placeholder="https://" aria-label="URL"><button>Save</button>';
  $('#contents').append(form);
  const [name,url]=form.elements;
  if(bookmark) {
    name.value=current().title||'';
    url.value=current().url;
  }
  form.onsubmit=e=>{
    e.preventDefault();
    const href=webURL(url.value);
    if(!href || !name.value.trim()) {
      url.setCustomValidity('Enter a name and a valid web address.');
      url.reportValidity();
      return;
    }
    keep(bookmark?'bookmarks':'links',{name:name.value.trim(),url:href});
    panel.close();
    shortcuts();
    render();
  };
  form.oninput=()=>url.setCustomValidity('');
  name.focus();
}
function settings() {
  show('Customize Sefar');
  const select=document.createElement('select');
  select.ariaLabel='Search engine';
  for(const key of Object.keys(engines)) select.add(new Option(key,key,false,key===engine));
  select.onchange=()=>{
    engine=select.value;
    if(native) dispatch('engine',{name:engine});
    else store('engine',engine);
  };
  $('#contents').append(select);
  for(const link of custom) option('Remove '+link.name,()=>{
    drop('links',link.url);shortcuts();settings();
  });
  if(native) option('Site permissions',allSites);
  option('Add shortcut',()=>editor(false));
  refresh = settings;
}
function marks() {
  show('Bookmarks',bookmarks.length?'':'No bookmarks yet.');
  for(const b of bookmarks) entry(b.name,'',()=>navigate(b.url),()=>{drop('bookmarks',b.url);if(!native)marks()}).firstChild.title=b.url;
  option('Add bookmark',()=>editor(true));
  refresh = marks;
}
// A line with a name, a smaller second line (or none) and a button that
// removes it.
function entry(name,detail,open,remove,parent=$('#contents')) {
  const line=document.createElement('div');
  line.className='entry';
  line.innerHTML='<button><b dir="auto"></b><small></small></button><button aria-label="Remove" title="Remove">'+icon('close')+'</button>';
  line.querySelector('b').textContent=name;
  if(detail) line.querySelector('small').textContent=detail;
  else line.querySelector('small').remove();
  line.firstChild.onclick=open;
  line.lastChild.onclick=remove;
  parent.append(line);
  return line;
}
// History is a tab of its own, drawn here like the new tab page: a tab
// without a web page whose number is remembered.
const historyAddress = 'sefar://history';
let historyTab = 0, historyOpening = false, historyShown = false;
let historyDays = 'all', historyAsked = 0, historyMore = false;
const isHistory = tab => tab.id===historyTab && !tab.url && !tab.stopped;
const addressOf = tab => isHistory(tab) ? historyAddress : tab.url;
function showHistory() {
  if(panel.open) panel.close();
  if(state.tabs.some(isHistory)) {
    if(isHistory(current())) $('#historyQuery').focus();
    else dispatch('selectTab',{id:historyTab});
    return;
  }
  // Opened anew it shows everything, not the last search.
  $('#historyQuery').value='';
  historyDays='all';
  if(!current().url && !current().stopped && !state.page) historyTab=state.activeId;
  else if(state.tabs.length>=64) return show('History','Too many tabs are open. Close one first.');
  else {
    historyOpening=true;
    dispatch('newTab');
    if(native) return;  // the browser answers with the new tab
    historyOpening=false;
    historyTab=state.activeId;
  }
  render();
  $('#historyQuery').focus();
}
// Midnight, some days from today.
function midnight(days=0) {
  const day=new Date();
  day.setHours(0,0,0,0);
  day.setDate(day.getDate()+days);
  return day.getTime()/1000;
}
function askHistory(skip=0) {
  const from={today:0,yesterday:-1,week:-6}[historyDays];
  const range=from===undefined?{}:{from:midnight(from)};
  if(historyDays==='yesterday') range.to=midnight();
  historyMore=false;
  dispatch('history',{query:$('#historyQuery').value.trim(),skip,asked:++historyAsked,...range});
}
function freshHistory() {
  for(const b of document.querySelectorAll('#history [data-days]')) b.setAttribute('aria-pressed',String(b.dataset.days===historyDays));
  $('#historyMain').scrollTop=0;
  askHistory();
}
// One for all lines: making one takes long without a JavaScript compiler.
const clock = new Intl.DateTimeFormat([],{timeStyle:'short'});
const dayName = new Intl.DateTimeFormat([],{dateStyle:'full'});
function listHistory({pages,skip=0,asked=historyAsked,more=false}) {
  if(asked!==historyAsked) return;  // an answer to an earlier question
  const list=$('#pages');
  if(!skip) list.replaceChildren();
  historyMore=more;
  if(!skip && !pages.length) {
    const none=document.createElement('p');
    none.textContent=$('#historyQuery').value.trim()?'No results found':'No pages here yet';
    list.append(none);
  }
  const today=midnight(), yesterday=midnight(-1);
  for(const page of pages) {
    const name=dayName.format(page.time*1000);
    let day=list.lastElementChild;
    if(!day || day.dataset.day!==name) {
      day=document.createElement('section');
      day.dataset.day=name;
      const head=document.createElement('h3');
      head.textContent=(page.time>=today?'Today – ':page.time>=yesterday?'Yesterday – ':'')+name;
      day.append(head);
      list.append(day);
    }
    const line=document.createElement('div');
    line.className='entry';
    line.innerHTML='<input type="checkbox" aria-label="Select"><button><time></time>'+icon('globe')+'<b dir="auto"></b><small></small></button><button aria-label="Remove from history" title="Remove from history">'+icon('close')+'</button>';
    const [box,open,remove]=line.children;
    open.querySelector('time').textContent=clock.format(page.time*1000);
    open.querySelector('b').textContent=page.title||page.url;
    let host=page.url;
    try {host=new URL(page.url).host} catch {}
    open.querySelector('small').textContent=host;
    open.title=page.url;
    line.dataset.url=page.url;
    box.onchange=chosenHistory;
    open.onclick=()=>dispatch('newTab',{url:page.url});
    remove.onclick=()=>forgetPages([line]);
    day.append(line);
  }
  chosenHistory();
}
const chosenLines = () => Array.from(document.querySelectorAll('#pages .entry')).filter(line=>line.firstChild.checked);
function chosenHistory() {
  const count=chosenLines().length;
  $('#historyChosen').hidden=!count;
  $('#historyChosen span').textContent=count+' selected';
}
function forgetPages(lines) {
  if(!lines.length) return;
  dispatch('forget',{urls:lines.map(line=>line.dataset.url)});
  for(const line of lines) {
    const day=line.parentNode;
    line.remove();
    if(!day.querySelector('.entry')) day.remove();
  }
  chosenHistory();
  if(!$('#pages .entry')) askHistory();
}
$('#historyQuery').oninput=()=>freshHistory();
$('#historyQuery').onkeydown=e=>{
  if(e.key!=='Escape' || !e.target.value) return;
  e.stopPropagation();
  e.target.value='';
  freshHistory();
};
for(const b of document.querySelectorAll('#history [data-days]')) b.onclick=()=>{historyDays=b.dataset.days;freshHistory()};
$('#historyClear').onclick=()=>clearing();
$('#historyKeep').onclick=()=>{for(const line of chosenLines()) line.firstChild.checked=false;chosenHistory()};
$('#historyDelete').onclick=()=>forgetPages(chosenLines());
$('#historyMain').onscroll=e=>{
  const at=e.target;
  if(historyMore && at.scrollTop+at.clientHeight>at.scrollHeight-600) askHistory(document.querySelectorAll('#pages .entry').length);
};
function clearing() {
  show('Clear browsing data');
  const boxes=['History','Cookies and site data (signs you out)','Cached files'].map((label,i)=>{
    const line=document.createElement('label');
    line.innerHTML='<input type="checkbox"><span></span>';
    line.lastChild.textContent=label;
    line.firstChild.checked=i!==1;
    $('#contents').append(line);
    return line.firstChild;
  });
  option('Clear',()=>{
    dispatch('clear',{history:boxes[0].checked,sites:boxes[1].checked,cache:boxes[2].checked});
    panel.close();
    if(historyShown) freshHistory();
  });
}
function openFind() {
  if(historyShown) return $('#historyQuery').focus();
  if(!state.page) return;
  $('#find').hidden=false;
  if(native) dispatch('keys');  // the keyboard may be with the page
  layout();
  $('#findText').focus();
  $('#findText').select();
  look();
}
function closeFind() {
  $('#find').hidden=true;
  $('#found').textContent='';
  layout();
  if(!state.page) return;
  dispatch('find',{text:''});
  // Gives the keyboard back to the page.
  dispatch('overlay',{open:false});
}
function look(again=false,back=false) {
  const text=$('#findText').value;
  if(!text) $('#found').textContent='';
  dispatch('find',{text,again,back});
}
// The menu of a page, drawn over it.
const menuNames = {
  openLink:'Open link in new tab', saveLink:'Save link', copyLink:'Copy link address',
  openImage:'Open image in new tab', saveImage:'Save image', copyImage:'Copy image', copyImageLink:'Copy image address',
  undo:'Undo', redo:'Redo', cut:'Cut', copy:'Copy', paste:'Paste', selectAll:'Select all',
  back:'Back', forward:'Forward', reload:'Reload', print:'Save page as PDF'
};
let menuShown = '';
// A box over the page is gone. The keyboard goes back to the page at once;
// the browser makes the toolbar small again on "settled", when the box is no
// longer in the picture.
function settle() {
  if(native) requestAnimationFrame(()=>requestAnimationFrame(()=>dispatch('settled')));
}
function chooseMenu(name) {
  $('#cover').hidden=true;
  dispatch('menu',{name});
  settle();
}
function showMenu() {
  const menu=state.menu, wanted=menu?JSON.stringify(menu):'';
  if(wanted===menuShown) return;
  menuShown=wanted;
  $('#cover').hidden=!menu;
  const list=$('#pagemenu');
  list.replaceChildren();
  if(!menu) return settle();
  for(const {name,on} of menu.items) {
    const b=document.createElement('button');
    b.role='menuitem';
    b.disabled=!on;
    b.textContent=menuNames[name]||name;
    b.onclick=()=>chooseMenu(name);
    if(name==='search') {
      const words=menu.text.trim().replace(/\s+/g,' ');
      b.textContent='Search '+engine+' for “'+(words.length>30?words.slice(0,30)+'…':words)+'”';
      b.onclick=()=>{chooseMenu('');dispatch('newTab',{url:engines[engine]+encodeURIComponent(words)})};
    }
    list.append(b);
  }
  placeMenu();
  list.focus();
}
function placeMenu() {
  if(!state.menu) return;
  const list=$('#pagemenu');
  list.style.left=Math.max(4,Math.min(state.menu.x,innerWidth-list.offsetWidth-6))+'px';
  list.style.top=Math.max(4,Math.min(state.menu.y+(state.full?0:lastToolbarHeight),innerHeight-list.offsetHeight-6))+'px';
}
// What a site may do, in the words of the question and of the list.
const mayNames = {
  clipboard:['read the text you copied, also from other programs','Read copied text'],
  network:['reach devices on your own network','Reach your network'],
  downloads:['download more files','Download several files'],
  microphone:['listen to your microphone','Use the microphone'],
  print:['save this page as a PDF in your Downloads folder','Print']
};
function siteRules(only) {
  for(const [site,rules] of Object.entries(sites)) {
    if(only && site!==only) continue;
    for(const [name,yes] of Object.entries(rules))
      entry((mayNames[name]||[0,name])[1]+': '+(yes?'allowed':'blocked'),site,()=>{},()=>dispatch('resetSite',{url:site,name}));
  }
}
function siteInfo() {
  let site='';
  try {site=new URL(current().url).origin} catch {}
  show('Site information',current().url||'Sefar Browser · New Tab');
  siteRules(site);
  refresh=siteInfo;
}
function allSites() {
  show('Site permissions',Object.keys(sites).length?'':'No site has a saved answer.');
  siteRules('');
  refresh=allSites;
}
// Saved passwords: names only, the browser never sends a password here.
let loginsOf = '';
function showLogins(which) {
  loginsOf=which;
  show(which==='site'?'Sign in':'Passwords');
  if(native) dispatch('logins');
}
function listLogins({available,lost,logins,never,here}) {
  if(!loginsOf || !panel.open) return;
  const only=loginsOf==='site', which=only?logins.filter(l=>l.site===here):logins;
  show(only?'Sign in':'Passwords',!available?'Passwords can be saved after you log in to Sefar OS installed on this computer.'
      :only?'Fill in the sign-in fields of '+here+' as:':which.length?'':'No passwords saved yet.');
  if(lost && !only) {
    const note=document.createElement('p');
    note.textContent='Passwords saved earlier do not open any more: your login password was replaced by somebody else, or their file was damaged. They are still in your profile folder, locked.';
    $('#contents').append(note);
  }
  for(const {site,name} of which) {
    if(only) option(name||'(no name)',()=>{panel.close();dispatch('fill',{site,name})});
    else entry(name||'(no name)',site,()=>{panel.close();dispatch('newTab',{url:site})},()=>dispatch('forgetLogin',{site,name}));
  }
  if(only) option('All passwords',()=>showLogins('all'));
  else for(const site of never) entry('Never saved',site,()=>{},()=>dispatch('allowLogins',{site}));
}
// What a page asks. The site's name is ours to write, the text is its own.
let questionShown = 0;
function showQuestion() {
  const ask=state.ask, box=$('#ask');
  if((ask?ask.id:0)===questionShown) return;
  questionShown=ask?ask.id:0;
  if(!ask) {box.close();settle();return}
  const leaving=ask.kind==='leave'||ask.kind==='reload';
  const may=ask.kind.startsWith('may-')?mayNames[ask.kind.slice(4)]:null;
  $('#askTitle').textContent=leaving?(ask.kind==='leave'?'Leave this page?':'Reload this page?')
      :may?'Allow this site?':(ask.site||'This page')+' says';
  $('#askText').textContent=leaving?'Changes you made may not be saved.':may?ask.site+' wants to '+may[0]+'.':ask.text;
  $('#askInput').hidden=ask.kind!=='prompt';
  $('#askInput').value=ask.answer;
  $('#askMute').checked=false;
  $('#askAgain').hidden=ask.kind==='may-print'||!may&&(leaving||!ask.repeated);
  $('#askAgain span').textContent=may?'Keep my answer for this site':'Do not let this page ask again';
  $('#askNo').hidden=ask.kind==='alert';
  $('#askNo').textContent=leaving?'Stay':may?'Block':'Cancel';
  $('#askYes').textContent=ask.kind==='leave'?'Leave':ask.kind==='reload'?'Reload':may?'Allow':'OK';
  if(!box.open) box.showModal();
  // Enter never allows a site by accident.
  (ask.kind==='prompt'?$('#askInput'):may?$('#askNo'):$('#askYes')).focus();
  if(ask.kind==='prompt') $('#askInput').select();
}
function reply(yes) {
  if(!questionShown || !$('#ask').open) return;
  $('#ask').close();
  dispatch('answer',{id:questionShown,yes,text:yes?$('#askInput').value:'',mute:$('#askMute').checked});
  settle();
}
// Downloads. Lines stay in place while their numbers change.
let loads = [], failedSeen = new Set();
const size = n => n<1024?n+' B':n<1048576?(n/1024).toFixed(0)+' KB':n<1073741824?(n/1048576).toFixed(1)+' MB':(n/1073741824).toFixed(2)+' GB';
const reasons = {space:'There is not enough room on the disk',file:'The file could not be written',network:'The connection was lost',server:'The site did not give the file'};
function listLoads(items) {
  loads=items;
  const running=items.filter(i=>i.state==='running'), button=$('nav [data-action=downloads]');
  button.classList.toggle('busy',running.length>0);
  const total=running.reduce((n,i)=>n+i.total,0), got=running.reduce((n,i)=>n+i.got,0);
  if(running.length && total>0 && running.every(i=>i.total>0)) button.dataset.part=Math.floor(got/total*100)+'%';
  else delete button.dataset.part;
  const failed=items.find(i=>i.state==='failed'&&!failedSeen.has(i.id));
  if(failed) {
    failedSeen.add(failed.id);
    tellFile('“'+failed.name+'” was not downloaded. '+(reasons[failed.why]||'')+'.');
  }
  for(const i of items) if(i.state==='running') failedSeen.delete(i.id);
  if(panel.open && $('#loads')) drawLoads();
}
function tellFile(text) {
  $('#failed span').textContent=text;
  $('#failed').hidden=false;
  told={page:state.activeId+' '+current().url,time:Date.now()};
  layout();
}
function drawLoads() {
  const list=$('#loads'), old=new Map(Array.from(list.children,l=>[l.dataset.id,l]));
  for(const i of loads) {
    let line=old.get(String(i.id));
    old.delete(String(i.id));
    if(!line) {
      line=document.createElement('div');
      line.className='load';
      line.dataset.id=i.id;
      line.innerHTML='<b dir="auto"></b><small></small><progress max="1"></progress><div></div>';
      list.append(line);
    }
    line.querySelector('b').textContent=i.name;
    const amount=i.total>0?size(i.got)+' of '+size(i.total):size(i.got);
    line.querySelector('small').textContent=i.site+' · '+({done:'Saved in Downloads · '+size(i.got),cancelled:'Cancelled',failed:reasons[i.why]||'Not downloaded',paused:'Paused · '+amount}[i.state]||amount);
    const bar=line.querySelector('progress');
    bar.hidden=i.state!=='running'&&i.state!=='paused';
    if(i.total>0) bar.value=i.got/i.total; else bar.removeAttribute('value');
    const wanted=i.state==='running'?'pause cancel':i.state==='paused'?'resume cancel':i.state==='failed'&&i.again?'resume forget':'forget';
    const box=line.querySelector('div');
    if(box.dataset.has===wanted) continue;
    box.dataset.has=wanted;
    box.replaceChildren(...wanted.split(' ').map(what=>{
      const b=document.createElement('button');
      b.textContent={pause:'Pause',resume:'Continue',cancel:'Cancel',forget:'Remove from list'}[what];
      b.onclick=()=>dispatch('load',{id:i.id,what});
      return b;
    }));
  }
  for(const line of old.values()) line.remove();
}
function showLoads() {
  $('#failed').hidden=true;
  show('Downloads',loads.length?'':'Nothing was downloaded since the browser opened. Files are saved in your Downloads folder.');
  const list=document.createElement('div');
  list.id='loads';
  $('#contents').append(list);
  drawLoads();
}
// Choosing files for a page. The browser lists them; only names come here.
let chosen = new Set(), filesShown = null;
function listFiles(data) {
  if(!state.pick) return;
  filesShown=data;
  chosen=new Set();
  const box=$('#files'), list=$('#filesList');
  $('#filesTitle').textContent=data.whole?'Choose a folder':data.many?'Choose files':'Choose a file';
  $('#filesPlaces').replaceChildren(...['Home','Documents','Downloads','Pictures',...(data.usb?['USB']:[])].map(name=>{
    const b=document.createElement('button');
    b.textContent=name==='USB'?'USB drives':name;
    b.classList.toggle('here',name===data.name);
    b.onclick=()=>dispatch('pickPlace',{name});
    return b;
  }));
  $('#filesPath b').textContent=data.name;
  $('#filesUp').disabled=!data.up;
  $('#filesAll').checked=data.all;
  $('#filesAll').parentElement.hidden=!data.filter||data.whole;
  $('#filesNote').textContent=data.more?'Only the first 2000 are shown.':'';
  list.setAttribute('aria-multiselectable',String(data.many));
  list.replaceChildren(...data.lines.map(line=>{
    const b=document.createElement('button');
    b.role='option';
    b.innerHTML=(line.folder?icon('files'):'')+'<span dir="auto"></span><small></small>';
    b.querySelector('span').textContent=line.name;
    b.lastChild.textContent=line.folder?'':size(line.size)+(line.time>1e8?' · '+times.format(line.time*1000):'');
    b.setAttribute('aria-selected','false');
    b.disabled=data.whole&&!line.folder;
    b.onclick=()=>{
      if(line.folder) return dispatch('pickEnter',{name:line.name});
      if(!data.many) {
        for(const other of list.children) other.setAttribute('aria-selected','false');
        chosen.clear();
        chosen.add(line.name);
      } else if(!chosen.delete(line.name)) chosen.add(line.name);
      b.setAttribute('aria-selected',String(chosen.has(line.name)));
      readyFiles();
    };
    b.ondblclick=()=>{if(!line.folder){chosen.add(line.name);endFiles(true)}};
    return b;
  }));
  if(!data.lines.length) {
    const p=document.createElement('p');
    p.textContent=!data.open?'This folder cannot be opened.':data.filter&&!data.all?'No files of the kind this page wants.':'This folder is empty.';
    list.append(p);
  }
  readyFiles();
  if(!box.open) {box.showModal();$('#filesNo').focus()}
}
function readyFiles() {
  const {whole,open}=filesShown;
  $('#filesYes').disabled=whole?!open:!chosen.size;
  $('#filesYes').textContent=whole?'Send this folder':chosen.size>1?'Open '+chosen.size+' files':'Open';
}
function endFiles(yes) {
  if(!$('#files').open) return;
  $('#files').close();
  dispatch(yes?'pickDone':'pickCancel',yes?{names:[...chosen]}:{});
  settle();
}
$('#filesUp').onclick=()=>dispatch('pickUp');
$('#filesAll').onchange=e=>dispatch('pickAll',{all:e.target.checked});
$('#filesYes').onclick=()=>endFiles(true);
$('#filesNo').onclick=()=>endFiles(false);
$('#files').oncancel=e=>{e.preventDefault();endFiles(false)};
function act(action) {
  switch(action) {
    case 'add': return editor(false);
    case 'settings': return settings();
    case 'star': {
      if(!bookmarks.some(b=>b.url===current().url)) return editor(true);
      drop('bookmarks',current().url);render();return;
    }
    case 'bookmarks':
      return marks();
    case 'history': return showHistory();
    case 'find': return openFind();
    case 'findNext': return look(true);
    case 'findBack': return look(true,true);
    case 'findClose': return closeFind();
    case 'key': return showLogins('site');
    case 'passwords': return showLogins('all');
    case 'loginSave': return dispatch('login',{what:'save'});
    case 'loginLater': return dispatch('login',{what:'later'});
    case 'loginNever': return dispatch('login',{what:'never'});
    case 'popupOpen': return dispatch('popup',{open:true});
    case 'popupClose': return dispatch('popup',{open:false});
    case 'zoomIn': return dispatch('zoom',{step:1});
    case 'zoomOut': return dispatch('zoom',{step:-1});
    case 'zoomReset': return dispatch('zoom',{step:0});
    case 'menu':
      show('Sefar Browser');
      for(const [label,cmd] of [['New tab','newTab'],['Find in page','find'],['Bookmarks','bookmarks'],['History','history'],['Downloads','downloads'],['Passwords','passwords'],['Customize','settings']]) {
        if(cmd==='find' && !state.page) continue;
        option(label,()=>{if(cmd==='newTab'||cmd==='find')panel.close();act(cmd)});
      }
      if(state.page) option('Save page as PDF',()=>{panel.close();dispatch('print')});
      if(state.page) {
        const line=document.createElement('div');
        line.className='zoom';
        line.innerHTML='<span>Zoom</span><button data-action="zoomOut" aria-label="Zoom out">'+icon('minus')+'</button><button id="zoom" data-action="zoomReset" title="Reset zoom"></button><button data-action="zoomIn" aria-label="Zoom in">'+icon('plus')+'</button>';
        $('#contents').append(line);
        $('#zoom').textContent=(state.zoom||100)+'%';
      }
      return;
    case 'home': historyTab=0;dispatch('home');return render();
    case 'mail': return navigate('https://mail.google.com/');
    case 'news': return navigate('https://news.google.com/');
    case 'files':
      show('Files','Local file access is unavailable in this build.');return;
    case 'profile': return show('Profile',saved?'Bookmarks, history and sign-ins are kept in your own folder on this device. They are not encrypted. Saved passwords are: only your login opens them.':'Nothing is kept after this window closes.');
    case 'downloads': return native?showLoads():show('Downloads');
    case 'failedClose': $('#failed').hidden=true;return layout();
    case 'unfinished':
      show('Downloads are not finished','If the window closes now, the unfinished files are lost.');
      option('Keep downloading',()=>panel.close());
      option('Close anyway',()=>dispatch('close',{anyway:true}));
      return;
    case 'voice': return show('Voice search','Microphone input is unavailable in this build.');
    case 'security': return siteInfo();
    case 'link': return;
    default: dispatch(action);
  }
}
$('#dismiss').onclick=()=>panel.close();
panel.onclose=()=>{if(!panel.open)loginsOf='';if(native&&!panel.open){dispatch('overlay',{open:false});settle()}};
document.addEventListener('click',e=>{
  const button=e.target.closest('button[data-action]');
  if(button)act(button.dataset.action);
});
$('#address').onsubmit=e=>{e.preventDefault();navigate($('#url').value)};
$('#search').onsubmit=e=>{e.preventDefault();navigate($('#query').value,true)};
$('#url').onfocus=e=>e.target.select();
$('#url').onmousedown=e=>{
  if(e.button===0 && document.activeElement!==e.target) {
    e.preventDefault();
    e.target.focus();
    e.target.select();
  }
};
$('#findText').oninput=()=>look();
$('#findText').onkeydown=e=>{
  if(e.key==='Enter') {e.preventDefault();look(true,e.shiftKey)}
  if(e.key==='Escape') {e.stopPropagation();closeFind()}
};
$('#askForm').onsubmit=e=>{e.preventDefault();reply(true)};
$('#askNo').onclick=()=>reply(false);
$('#ask').oncancel=e=>{e.preventDefault();reply(false)};
$('#cover').onpointerdown=e=>{if(e.target===$('#cover'))chooseMenu('')};
$('#cover').oncontextmenu=e=>e.preventDefault();
$('#pagemenu').onkeydown=e=>{
  const items=Array.from($('#pagemenu').children).filter(b=>!b.disabled);
  const at=items.indexOf(document.activeElement);
  if(e.key==='Escape') chooseMenu('');
  if(e.key==='ArrowDown') items[(at+1)%items.length]?.focus();
  if(e.key==='ArrowUp') items[(at<=0?items.length:at)-1]?.focus();
  e.stopPropagation();
};
document.addEventListener('keydown',e=>{
  if(panel.open || $('#ask').open || $('#files').open) return;
  if(e.key==='Escape') {$('#url').value=addressOf(current());document.activeElement.blur()}
  if(!e.ctrlKey && !e.metaKey)return;
  const key=e.key.toLowerCase();
  if(!['l','t','w','r','d','f','h','=','+','-','0'].includes(key))return;
  e.preventDefault();
  if(key==='l')$('#url').select();
  if(key==='t')dispatch('newTab');
  if(key==='w')dispatch('closeTab',{id:state.activeId});
  if(key==='r')dispatch('reload');
  if(key==='d')act('star');
  if(key==='f')act('find');
  if(key==='h')act('history');
  if(key==='='||key==='+')act('zoomIn');
  if(key==='-')act('zoomOut');
  if(key==='0')act('zoomReset');
});
layout();
shortcuts();
render();
