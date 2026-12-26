# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Exercise the packaged UI locally, without a network or a user profile."""
from pathlib import Path
import os
import shutil
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[1]
chrome = (os.environ.get("CHROME") or shutil.which("chromium") or
          shutil.which("google-chrome") or
          "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
ui = root / "ports/chromium/ui"
out = root / "build/ports/chromium"
out.mkdir(parents=True, exist_ok=True)
checks = """
window.onerror=(msg,src,line)=>{document.title='FAILED '+line+' '+msg};
function check(ok, what) {
  if (!ok) throw Error(what);
}
function click(action) { document.querySelector('[data-action="'+action+'"]').click(); }
check(document.querySelectorAll('.tab').length===1, 'initial tab');
for (const label of document.querySelectorAll('#shortcuts span'))
  check(label.scrollWidth <= label.clientWidth+1, 'shortcut label '+label.textContent);
click('newTab');
check(state.tabs.length===2 && current().id===2, 'new tab');
document.querySelector('.tab button').click();
check(current().id===1, 'switch tab');
document.querySelector('.tab button:last-child').click();
check(state.tabs.length===1 && current().id===2, 'close active tab');
function shortcut(key) {
  document.dispatchEvent(new KeyboardEvent('keydown',{key,ctrlKey:true,cancelable:true}));
}
shortcut('t');
check(current().id===3 && state.tabs.length===2, 'keyboard new tab');
shortcut('w');
check(current().id===2 && state.tabs.length===1, 'keyboard close tab');
current().loading=true;
current().title='';
render();
check(document.querySelector('.tab[aria-busy=true] span').textContent==='Loading…', 'loading');
const busyShadow = getComputedStyle(document.querySelector('.tab.selected')).boxShadow;
current().loading=false;
current().url='https://example.org/';
render();
check(getComputedStyle(document.querySelector('.tab.selected')).boxShadow !== busyShadow, 'selected tab loading indicator');
current().stopped=true;
render();
check(!document.querySelector('#stopped').hidden && document.querySelector('main').hidden, 'renderer exit');
current().stopped=false;
render();
check(document.querySelector('#stopped').hidden && !document.querySelector('main').hidden, 'renderer restart');
shortcut('l');
const address=document.querySelector('#url');
check(address.selectionStart===0 && address.selectionEnd===address.value.length, 'edit address');
address.blur();
current().url='';
render();
check(!webURL('javascript:alert(1)') && !webURL('file:///etc/passwd'), 'protocol');
check(webURL('example.org')==='https://example.org/', 'URL normalization');
click('add');
const inputs=document.querySelectorAll('#contents input');
inputs[0].value='Sefar';
inputs[1].value='example.org';
document.querySelector('#contents form').requestSubmit();
check(custom[0].url==='https://example.org/' && !panel.open, 'save shortcut');
click('settings');
document.querySelector('#contents button').click();
check(custom.length===0, 'remove shortcut');
panel.close();
click('star');
const bookmark=document.querySelectorAll('#contents input');
bookmark[0].value='Example';
bookmark[1].value='https://example.org/';
document.querySelector('#contents form').requestSubmit();
click('bookmarks');
check(document.querySelector('#contents button').textContent==='Example', 'bookmark');
panel.close();
check(document.querySelector('#address').clientWidth>100, 'address width');
check(document.querySelector('#titlebar').scrollWidth <= document.querySelector('#titlebar').clientWidth+1, 'tab bar fit');
document.title='Sefar UI passed';
"""
# The page as the browser runs it: what it draws for the browser's messages
# and the commands it sends back (each one a change of the fragment).
native_checks = """
window.onerror=(msg,src,line)=>{document.title='FAILED '+line+' '+msg};
const sent = [];
dispatch = (action,args={}) => {sent.push({action,...args})};
function check(ok, what) { if (!ok) throw Error(what); }
const last = () => sent[sent.length-1];
const tab = {id:1,url:'https://example.org/',title:'Example'};
function show_state(more) { state={activeId:1,tabs:[tab],zoom:100,...more}; render(); }
received('sefar-data:'+JSON.stringify({bookmarks:[{name:'One',url:'https://one.example/'}],links:[{name:'Two',url:'https://two.example/'}],engine:'Bing',saved:true}));
check(engine==='Bing' && document.querySelector('#shortcuts').textContent.includes('Two'), 'saved data');
show_state({page:true});
check(document.querySelector('main').hidden && document.documentElement.classList.contains('page'), 'page below');
act('star');
document.querySelector('#contents form').requestSubmit();
check(last().action==='save' && last().list==='bookmarks' && last().url==='https://example.org/', 'native bookmark');
check(bookmarks.length===1, 'the browser owns the list');
panel.close();
act('bookmarks');
document.querySelector('.entry button:last-child').click();
check(last().action==='unsave' && last().url==='https://one.example/', 'native unsave');
panel.close();
show_state({page:true, menu:{x:9000,y:20,text:'two  words',items:[{name:'copy',on:true},{name:'paste',on:false},{name:'search',on:true}]}});
const pictures=[];
requestAnimationFrame=f=>pictures.push(f);  // "settled" waits for two pictures
const menu=document.querySelector('#pagemenu');
check(menu.children.length===3 && menu.children[1].disabled, 'page menu');
check(menu.getBoundingClientRect().right<=innerWidth, 'menu inside the window');
menu.children[0].click();
check(last().action==='menu' && last().name==='copy', 'menu choice');
pictures.splice(0).forEach(f=>f());pictures.splice(0).forEach(f=>f());
check(last().action==='settled', 'the browser is told when the menu is gone');
menu.children[2].click();
check(last().action==='newTab' && last().url.endsWith('two%20words'), 'search the selection');
show_state({page:true});
check(document.querySelector('#cover').hidden, 'menu gone');
show_state({page:true, ask:{id:7,kind:'prompt',site:'example.org',text:'<b>name</b>',answer:'me',repeated:true}});
const ask=document.querySelector('#ask');
check(ask.open && document.querySelector('#askText').textContent==='<b>name</b>', 'question as text');
check(document.querySelector('#askTitle').textContent==='example.org says', 'the site is named');
document.querySelector('#askInput').value='you';
document.querySelector('#askMute').checked=true;
document.querySelector('#askYes').click();
check(last().action==='answer' && last().id===7 && last().yes && last().text==='you' && last().mute, 'answer');
show_state({page:true});
check(!ask.open, 'question closed');
show_state({page:true, ask:{id:8,kind:'leave',site:'example.org',text:'',answer:'',repeated:false}});
document.querySelector('#askNo').click();
check(last().id===8 && !last().yes, 'stay');
show_state({page:true, popup:'ads.example'});
check(document.querySelector('#popup').textContent.includes('ads.example'), 'blocked pop-up');
act('find');
document.querySelector('#findText').value='word';
document.querySelector('#findText').oninput();
check(last().action==='find' && last().text==='word' && !last().again, 'find');
received('sefar-found:'+JSON.stringify({count:4,current:2}));
check(document.querySelector('#found').textContent==='2 / 4', 'matches');
act('findNext');
check(last().again && !last().back, 'next match');
received('sefar-loads:'+JSON.stringify({items:[{id:3,name:'<b>a</b>.zip',site:'example.org',state:'running',got:512,total:1024}]}));
check(document.querySelector('nav [data-action=downloads]').dataset.part==='50%', 'download progress');
act('downloads');
const load=document.querySelector('.load');
check(load.querySelector('b').textContent==='<b>a</b>.zip', 'download name as text');
load.querySelectorAll('button')[1].click();
check(last().action==='load' && last().id===3 && last().what==='cancel', 'cancel a download');
received('sefar-loads:'+JSON.stringify({items:[{id:3,name:'a.zip',site:'example.org',state:'failed',why:'space',got:512,total:1024}]}));
check(document.querySelector('.load')===load && load.textContent.includes('not enough room'), 'the line stays and tells why');
check(!document.querySelector('#failed').hidden, 'a failure is told outside the panel');
{
  const was=current().url;
  render();
  check(!document.querySelector('#failed').hidden, 'it stays on its page');
  current().url='https://elsewhere.example/';
  told.time-=5000;
  render();
  check(document.querySelector('#failed').hidden, 'and leaves with it');
  current().url=was;
  render();
}
panel.close();
act('failedClose');
show_state({page:true, ask:{id:9,kind:'may-downloads',site:'https://example.org',text:'',answer:'',repeated:false}});
check(document.querySelector('#askText').textContent.startsWith('https://example.org wants to') && document.activeElement.id==='askNo', 'a site asks, Enter does not allow');
document.querySelector('#askMute').checked=true;
document.querySelector('#askNo').click();
check(last().id===9 && !last().yes && last().mute, 'blocked and kept');
show_state({page:true, pick:true});
received('sefar-files:'+JSON.stringify({name:'Home',up:false,open:true,many:true,filter:true,all:false,lines:[{name:'docs',folder:true},{name:'<i>1</i>.png',size:2048,time:1},{name:'2.png',size:1,time:1}]}));
const files=document.querySelectorAll('#filesList button');
check(document.querySelector('#files').open && files[1].textContent.includes('<i>1</i>.png'), 'files as text');
check(document.querySelector('#filesYes').disabled, 'nothing chosen yet');
files[0].click();
check(last().action==='pickEnter' && last().name==='docs', 'a folder opens');
files[1].click();files[2].click();
document.querySelector('#filesYes').click();
check(last().action==='pickDone' && last().names.length===2 && !document.querySelector('#files').open, 'files chosen');
show_state({page:true});
act('findClose');
check(document.querySelector('#find').hidden, 'find closed');
act('history');
check(last().action==='newTab', 'history asks for a tab');
{
  const tabs=state.tabs;
  historyOpening=false;historyTab=99;
  state={activeId:99,tabs:[...tabs,{id:99,url:'',title:'New Tab'}]};
  render();
  check(last().action==='history' && last().skip===0, 'its pages are asked for');
  check(!document.querySelector('#history').hidden && document.querySelector('main').hidden, 'a page of its own');
  check(document.querySelector('.tab.selected span').textContent==='History' && document.querySelector('#url').value==='sefar://history', 'its name and address');
  const now=Date.now()/1000;
  received('sefar-history:'+JSON.stringify({asked:historyAsked,more:true,pages:[{url:'https://a.example/x',title:'A',time:now},{url:'https://b.example/',title:'B',time:now-3*86400},{url:'https://c.example/',title:'C',time:now-3*86400}]}));
  check(document.querySelectorAll('#pages h3').length===2 && document.querySelector('#pages h3').textContent.startsWith('Today'), 'by day');
  check(document.querySelector('#pages small').textContent==='a.example', 'the site');
  received('sefar-history:'+JSON.stringify({asked:historyAsked-1,pages:[]}));
  check(document.querySelectorAll('#pages .entry').length===3, 'a late answer is left out');
  received('sefar-history:'+JSON.stringify({asked:historyAsked,skip:3,pages:[{url:'https://d.example/',title:'D',time:now-3*86400}]}));
  check(document.querySelectorAll('#pages h3').length===2 && document.querySelectorAll('#pages .entry').length===4, 'more pages join their day');
  document.querySelectorAll('#pages input')[1].click();document.querySelectorAll('#pages input')[2].click();
  check(document.querySelector('#historyChosen').textContent.includes('2 selected'), 'choose');
  document.querySelector('#historyDelete').click();
  check(last().action==='forget' && last().urls.join()==='https://b.example/,https://c.example/' && document.querySelector('#historyChosen').hidden, 'delete the chosen');
  document.querySelector('[data-days=yesterday]').click();
  check(last().action==='history' && Math.round((last().to-last().from)/3600)>=23, 'one day');
  check(document.querySelector('#historyMain').scrollWidth<=document.querySelector('#historyMain').clientWidth, 'nothing is wider than the page');
  document.querySelector('#pages .entry button').click();
  check(last().action==='newTab' && last().url==='https://a.example/x', 'open a page');
  received('sefar-history:'+JSON.stringify({asked:historyAsked,pages:[]}));
}
received('sefar-history:'+JSON.stringify({pages:[{url:'https://example.org/',title:'<i>Old</i>',time:1}]}));
check(document.querySelector('#pages b').textContent==='<i>Old</i>', 'history as text');
document.querySelector('#pages .entry button:last-child').click();
check(last().action==='history' && !document.querySelector('#pages .entry'), 'forget the last one, then ask again');
show_state({page:true});
act('menu');
document.querySelector('[data-action=zoomIn]').click();
check(last().action==='zoom' && last().step===1, 'zoom');
document.title='Sefar native UI passed';
"""
with tempfile.TemporaryDirectory(dir=out) as tmp:
    tmp = Path(tmp)
    test = tmp / "ui"
    shutil.copytree(ui, test)
    (test / "checks.js").write_text(checks)
    page = test / "index.html"
    page.write_text(page.read_text().replace('</html>', '<script defer src="checks.js"></script></html>'))
    command = [chrome, "--headless", "--disable-gpu", "--no-first-run",
               "--disable-background-networking", "--host-resolver-rules=MAP * ~NOTFOUND",
               "--user-data-dir=" + str(tmp / "profile")]
    for size in ("1586,992", "1024,768", "640,480"):
        result = subprocess.run(command + ["--window-size=" + size, "--dump-dom", page.as_uri()],
                                capture_output=True, timeout=90, check=True)
        if b"<title>Sefar UI passed</title>" not in result.stdout:
            raise SystemExit("UI test failed at " + size + "\n" + result.stdout.decode()[:650])
        print("Sefar UI passed", size, flush=True)
    (test / "checks.js").write_text(native_checks)
    for size in ("1180,760", "640,480"):
        result = subprocess.run(command + ["--allow-file-access-from-files",
                                "--window-size=" + size, "--dump-dom", page.as_uri()+"?native=1"],
                                capture_output=True, timeout=90, check=True)
        if b"<title>Sefar native UI passed</title>" not in result.stdout:
            raise SystemExit("Native UI test failed at " + size + "\n" + result.stdout.decode()[:650])
        print("Sefar native UI passed", size, flush=True)
    subprocess.run([sys.executable, str(root / "scripts/package-sefar-ui.py"), str(page)], check=True)
    (test / "app.js").unlink()
    (test / "theme.css").unlink()
    native = subprocess.run(command + ["--dump-dom", page.as_uri()+"?native=1"],
                            capture_output=True, timeout=90, check=True).stdout
    for action in (b'minimize', b'maximize', b'close'):
        if b'data-action="' + action + b'"' in native:
            raise SystemExit("Duplicate desktop window control")
    if b'aria-label="Close tab"' not in native or b'data-action="newTab"' not in native:
        raise SystemExit("Missing tab controls")
    print("Sefar desktop window controls passed", flush=True)
    subprocess.run(command + ["--window-size=1586,992", "--screenshot=" + str(out / "sefar-ui.png"),
                              (ui / "index.html").as_uri()], check=True, timeout=90)
    # Exercise both outcomes locally. SwiftShader proves the probe can
    # validate pixels. It does not exercise the target Intel driver.
    gpu = (test / "gpu.html").as_uri()
    for flags, expected in [
        (["--disable-webgl"], "unavailable"),
        (["--use-gl=angle", "--use-angle=swiftshader"], "pass"),
    ]:
        args = [arg for arg in command if arg != "--disable-gpu"]
        result = subprocess.run(args + flags + ["--dump-dom", gpu],
                                capture_output=True, timeout=90, check=True)
        if b'<output id="raster" data-state="pass">' not in result.stdout:
            raise SystemExit("Canvas 2D border or page fill readback failed")
        for api in ("webgl", "webgl2"):
            marker = f'<output id="{api}" data-state="{expected}">'.encode()
            if marker not in result.stdout:
                raise SystemExit(f"{api} diagnostic did not report {expected}")
        print("Sefar WebGL probe passed on host", expected, flush=True)
