#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Sefar Browser on the installed system, driven by keys and mouse in QEMU.

Usage: test-browser.py ISO [KEEP_DIR] [GROUP ...]

ISO: a desktop image with the browser (scripts/build-gpu-trial.sh with
INSTALL=1 LOADER=sefar BOOT_MENU=none BROWSER_ISO=... NEW_BROWSER=1). It is
installed once onto a blank disk, kept in KEEP_DIR as installed.img; later
runs with another ISO only replace the system's files on that disk.

The pages come from a small web server on this computer. They tell it what
happened to them (the text typed, the answer of a message box, the cookies
of a later visit), so the checks do not read pictures. Pictures are kept for
the eye.

Groups, in this order (all of them without names): typing, dialogs, tabs,
menu, history, speed, mic, full, files, pdf, webgl, clip, passwords, keep. "mic" needs an
image made with MIC_TONE=1 (440 Hz in place of the microphone). "clip" closes the browser and opens it again;
"passwords" and "keep" do too, then restart the computer.
"""
import hashlib, http.server, os, re, shutil, signal, socket, struct, subprocess, sys, tempfile, threading, time, urllib.parse

iso = os.path.abspath(sys.argv[1])
work = os.path.abspath(sys.argv[2]) if len(sys.argv) > 2 else tempfile.mkdtemp(prefix="sefar-browser-")
ALL = ["typing", "dialogs", "tabs", "menu", "history", "speed", "mic", "full", "files", "pdf", "webgl", "two", "alike", "clip", "passwords", "keep"]
groups = sys.argv[3:] or ALL
os.makedirs(work, exist_ok=True)
CODE = next(p for p in ["/opt/homebrew/share/qemu/edk2-x86_64-code.fd", "/usr/share/OVMF/OVMF_CODE.fd",
                        "/usr/share/ovmf/OVMF.fd"] if os.path.isfile(p))
VARS = next(p for p in [os.path.dirname(CODE) + "/edk2-i386-vars.fd", CODE.replace("CODE", "VARS")]
            if os.path.isfile(p) and p != CODE)
KEYS = {"\n": "ret", "\t": "tab", " ": "spc", "/": "slash", ".": "dot", "-": "minus", ":": "shift-semicolon",
        "?": "shift-slash", "=": "equal", ">": "shift-dot"}
PASSWORD = "test1234"  # hers; the passwords group changes it
ROOT = PASSWORD  # the first account's password is root's too, and stays
fails = 0
told = []  # (name, value) in the order the pages said it
asked = []  # (path, cookies) of every request

HERE = os.path.dirname(os.path.abspath(__file__))
PAGE = """<!doctype html><meta charset=utf-8><title>%s</title>
<style>body{font:20px sans-serif;margin:30px;min-height:1500px}textarea{width:600px;height:90px;font:24px sans-serif}</style>
<script>
const tell=(k,v)=>fetch('/tell?k='+k+'&v='+encodeURIComponent(v),{keepalive:true});
%s
addEventListener('load',()=>tell('ready',document.title));
</script>%s"""
PAGES = {
    "/type": PAGE % ("Typing", """
addEventListener('load',()=>{const t=document.querySelector('textarea');t.focus();
t.oninput=()=>tell('typed',t.value);t.onkeydown=e=>tell('key',e.key+' '+e.code)});""", "<textarea dir=auto></textarea>"),
    "/keys": PAGE % ("Keys", """
addEventListener('contextmenu',e=>tell('context',e.button));addEventListener('mousedown',e=>tell('press',e.button));
addEventListener('keydown',e=>{
 if(e.key=='1'){tell('alert','asks');alert('Hello \\u0645\\u0631\\u062d\\u0628\\u0627');tell('alert','done')}
 if(e.key=='2')tell('confirm',confirm('Delete it?'));
 if(e.key=='3')tell('prompt',prompt('Your name?','nobody'));
 if(e.key=='4')tell('open',window.open('/child')!==null);
 if(e.key=='5')setTimeout(()=>{const w=window.open('/advert');setTimeout(()=>tell('late',w!==null&&!w.closed),3000)},6500);
 if(e.key=='6'){addEventListener('beforeunload',e=>e.preventDefault());tell('guard','on')}
 if(e.key=='7')document.querySelector('a').click();
 if(e.key=='8')window.close();
});
addEventListener('resize',()=>tell('zoom',devicePixelRatio.toFixed(2)));
addEventListener('load',()=>{const b=document.querySelector('#box');
 b.onselect=()=>tell('selected',b.value.slice(b.selectionStart,b.selectionEnd))});""", "<p>apple pear apple plum apple <a target=_blank rel=noopener href=/linked>a link</a>"
        "<p><input id=box value='box text'>"),
    "/child": PAGE % ("Child", "addEventListener('keydown',e=>{if(e.key=='8')window.close()});", "<p>opened by a page"),
    "/linked": PAGE % ("Linked", "", "<p>opened by a link"),
    "/advert": PAGE % ("Advert", "", "<p>nobody asked for this"),
    "/full": PAGE % ("Full", """
document.onfullscreenchange=()=>setTimeout(()=>tell('full',!!document.fullscreenElement+' '+innerWidth+'x'+innerHeight),3000);
addEventListener('keydown',e=>{if(e.key=='f')document.documentElement.requestFullscreen()
 .catch(e=>tell('full',e.message))});""", "<p style='background:#fff'>the whole screen"),
    "/files": PAGE % ("Files", """
const get=()=>{const a=document.createElement('a');a.href='/report';a.click()};
addEventListener('keydown',e=>{
 if(e.key=='1')get();
 if(e.key=='2')for(let i=0;i<2;i++)setTimeout(get,i*1500);
 if(e.key=='3')document.querySelector('input').click()});
addEventListener('load',()=>{const i=document.querySelector('input');
 i.oncancel=()=>tell('chosen','cancelled');
 i.onchange=()=>{const f=i.files[0];tell('chosen',f.name+' '+f.size);fetch('/upload',{method:'POST',body:f})}});""",
        "<input type=file accept='.bin'>"),
    "/set": PAGE % ("Set", """
document.cookie='login=yes; max-age=864000';localStorage.setItem('note','kept');""", "<p>signed in"),
    "/webgl": PAGE % ("WebGL", """addEventListener('load',()=>{const q=document.querySelector('canvas');let why='';
q.addEventListener('webglcontextcreationerror',e=>why+=e.statusMessage);const g=q.getContext('webgl');
if(!g) tell('webgl','none: '+why); else {
 const s=(t,c)=>{const o=g.createShader(t);g.shaderSource(o,c);g.compileShader(o);return o}, p=g.createProgram();
 g.attachShader(p,s(g.VERTEX_SHADER,'attribute vec2 a;void main(){gl_Position=vec4(a,0,1);}'));
 g.attachShader(p,s(g.FRAGMENT_SHADER,'precision mediump float;void main(){gl_FragColor=vec4(1,.5,0,1);}'));
 g.linkProgram(p);g.useProgram(p);
 g.bindBuffer(g.ARRAY_BUFFER,g.createBuffer());
 g.bufferData(g.ARRAY_BUFFER,new Float32Array([-1,-1,3,-1,-1,3]),g.STATIC_DRAW);
 g.enableVertexAttribArray(0);g.vertexAttribPointer(0,2,g.FLOAT,false,0,0);
 g.drawArrays(g.TRIANGLES,0,3);
 const c=new Uint8Array(4);g.readPixels(20,20,1,1,g.RGBA,g.UNSIGNED_BYTE,c);
 tell('webgl',Array.from(c).join(' '));
}});""", "<canvas width=300 height=200></canvas>"),
    # WebGL 1 and 2 in one page, in turns over some pictures, and the picture
    # of the first used by a 2D canvas and by the second.
    "/two": PAGE % ("Two", """addEventListener('load',async()=>{
const q=[...document.querySelectorAll('canvas')], a=q[0].getContext('webgl'), b=q[1].getContext('webgl2'), e=q[3].getContext('webgl'), d=q[2].getContext('2d');
if(!a||!b){tell('two','none '+!!a+!!b);return}
const make=g=>{const s=(t,c)=>{const o=g.createShader(t);g.shaderSource(o,c);g.compileShader(o);return o}, p=g.createProgram();
 g.attachShader(p,s(g.VERTEX_SHADER,'attribute vec2 a;void main(){gl_Position=vec4(a,0,1);}'));
 g.attachShader(p,s(g.FRAGMENT_SHADER,'precision mediump float;uniform vec4 c;void main(){gl_FragColor=c;}'));
 g.linkProgram(p);g.useProgram(p);g.bindBuffer(g.ARRAY_BUFFER,g.createBuffer());
 g.bufferData(g.ARRAY_BUFFER,new Float32Array([-1,-1,3,-1,-1,3]),g.STATIC_DRAW);
 g.enableVertexAttribArray(0);g.vertexAttribPointer(0,2,g.FLOAT,false,0,0);return g.getUniformLocation(p,'c')};
const ua=make(a), ub=make(b), c=new Uint8Array(4), read=g=>{g.readPixels(20,20,1,1,g.RGBA,g.UNSIGNED_BYTE,c);return Array.from(c).join(' ')};
let wrong=0;
for(let i=0;i<20;i++){const v=i%2; await new Promise(requestAnimationFrame);
 a.uniform4f(ua,1,v,0,1);a.drawArrays(a.TRIANGLES,0,3); b.uniform4f(ub,0,v,1,1);b.drawArrays(b.TRIANGLES,0,3);
 if(read(a)!=`255 ${v*255} 0 255`||read(b)!=`0 ${v*255} 255 255`)wrong++;
 d.drawImage(q[0],0,0); if(Array.from(d.getImageData(20,20,1,1).data).join(' ')!=`255 ${v*255} 0 255`)wrong+=100;
 const t=b.createTexture();b.bindTexture(b.TEXTURE_2D,t);b.texImage2D(b.TEXTURE_2D,0,b.RGBA,b.RGBA,b.UNSIGNED_BYTE,q[0]);
 b.bindFramebuffer(b.FRAMEBUFFER,b.createFramebuffer());b.framebufferTexture2D(b.FRAMEBUFFER,b.COLOR_ATTACHMENT0,b.TEXTURE_2D,t,0);
 if(read(b)!=`255 ${v*255} 0 255`)wrong+=10000; b.bindFramebuffer(b.FRAMEBUFFER,null);
 const u=e.createTexture();e.bindTexture(e.TEXTURE_2D,u);e.texImage2D(e.TEXTURE_2D,0,e.RGBA,e.RGBA,e.UNSIGNED_BYTE,q[0]);
 e.bindFramebuffer(e.FRAMEBUFFER,e.createFramebuffer());e.framebufferTexture2D(e.FRAMEBUFFER,e.COLOR_ATTACHMENT0,e.TEXTURE_2D,u,0);
 if(read(e)!=`255 ${v*255} 0 255`)wrong+=1000000; e.bindFramebuffer(e.FRAMEBUFFER,null)}
tell('who',[a,b].map(g=>{const e=g.getExtension('WEBGL_debug_renderer_info');return g.getParameter(e.UNMASKED_RENDERER_WEBGL)}).join('|'));
tell('two','wrong '+wrong+' errors '+a.getError()+b.getError());
});""", "<canvas width=300 height=150></canvas><canvas width=300 height=150></canvas><canvas width=300 height=150></canvas><canvas width=300 height=150></canvas>"),
    # Small scenes by both WebGLs, compared.
    "/alike": PAGE % ("Alike", open(f"{HERE}/webgl-alike.js").read(), "<pre></pre>"),
    # The page that measures a real card, in a hurry and small (a processor
    # draws for the test driver): here only whether it gets to its end, and for the orders it makes (SEFAR_TEST_TOLD).
    "/measure": open(f"{HERE}/measure-webgl.html").read().replace("+ 2500", "+ 50").replace("+ 1200", "+ 50")
        .replace("[[640, 360], [1200, 560]]", "[[160, 90], [240, 112]]").replace("W = 200, H = 100", "W = 40, H = 20")
        .replace("times.length < 8", "times.length < 2").replace("drawing.length < 5", "drawing.length < 1"),
    # Six kinds of work, two seconds each: rounds a second, and whether every
    # round gave the same right answer (a compiler that is wrong shows here).
    "/speed": PAGE % ("Speed", """
const work={
 numbers(){let a=0;for(let i=0;i<20000;i++)a=(a*31+i)%1000003;return a},
 objects(){const l=[];for(let i=0;i<500;i++)l.push({id:i,next:null,sum(){return this.id*2}});
  let n=0;for(let i=1;i<500;i++){l[i-1].next=l[i];n+=l[i].sum()}return n},
 text(){let t='';for(let i=0;i<300;i++)t+=String.fromCharCode(97+i%26);
  return JSON.stringify(JSON.parse('{"a":["'+t.split('').join('","')+'"]}')).length+(t.match(/[aeiou][^aeiou]+/g)||[]).length},
 sorting(){const a=[];let x=7;for(let i=0;i<400;i++){x=x*1103515245+12345&0x7fffffff;a.push(x)}
  a.sort((p,q)=>p-q);return a[0]^a[399]},
 pixels(){const p=new Uint8ClampedArray(16384);for(let i=0;i<p.length;i++)p[i]=(i*7>>3)*1.1;
  let n=0;for(const v of p)n+=v;return n},
 calls(){const f=n=>n<2?n:f(n-1)+f(n-2);return f(16)}};
addEventListener('load',async()=>{
 for(const [name,f] of Object.entries(work)){
  const right=f(),end=performance.now()+2000;let n=0,ok=true;
  while(performance.now()<end){ok=f()===right&&ok;n++}
  tell('speed',name+' '+(n/2).toFixed(1)+' '+ok+' '+right);await new Promise(r=>setTimeout(r,50))}
 let w='none';
 if(typeof WebAssembly!='undefined'){
  const b=new Uint8Array([0,97,115,109,1,0,0,0,1,7,1,96,2,127,127,1,127,3,2,1,0,7,7,1,3,97,100,100,0,0,10,9,1,7,0,32,0,32,1,106,11]);
  w=String((await WebAssembly.instantiate(b)).instance.exports.add(40,2))}
 tell('wasm',w);
});""", "<p>working"),
    # The microphone after a key: how long the answer took to come, the loudest
    # tone heard, whether it goes on; "2" stops it.
    "/mic": PAGE % ("Mic", """
let s;
addEventListener('load',async()=>tell('may',(await navigator.permissions.query({name:'microphone'})).state));
addEventListener('keydown',async e=>{
 if(e.key=='2'){s.getTracks().forEach(t=>t.stop());tell('mic','stopped')}
 if(e.key=='3')navigator.mediaDevices.getUserMedia({video:true}).then(()=>tell('camera','given'),e=>tell('camera',e.name));
 if(e.key!='1')return;
 try{s=await navigator.mediaDevices.getUserMedia({audio:{echoCancellation:false,noiseSuppression:false,autoGainControl:false}})}
 catch(e){tell('mic',e.name);return}
 tell('mic','open');
 const c=new AudioContext(),a=c.createAnalyser(),b=new Uint8Array(1024);a.fftSize=2048;
 c.createMediaStreamSource(s).connect(a);await c.resume();
 setTimeout(()=>{a.getByteFrequencyData(b);let m=0;for(let i=0;i<b.length;i++)if(b[i]>b[m])m=i;
  tell('tone',Math.round(m*c.sampleRate/2048)+' '+b[m])},6000);
});""", "<p>it listens after a key"),
    # Signing in: "wrong..." is refused in the same page, anything else goes on.
    # Tells what a script puts in its fields, and how high the page is (the
    # question about saving takes a line of it). Passwords are told backwards:
    # the addresses a page asks for may be kept in the cache, on the disk.
    "/login": PAGE % ("Login", """
const back=t=>[...t].reverse().join('');
addEventListener('load',()=>{const [u,p]=document.querySelectorAll('input');u.focus();
document.forms[0].onsubmit=e=>{e.preventDefault();tell('sent',u.value+' '+back(p.value));
 if(p.value.startsWith('wrong'))p.value='';else location='in.html'};
addEventListener('change',e=>{if(!e.isTrusted)tell('filled',e.target.type+' '+back(e.target.value))});
});addEventListener('resize',()=>tell('height',innerHeight));""",
        "<form><input autocomplete=username><input type=password><button>Sign in</button></form>"),
    "/in": PAGE % ("In", "tell('height',innerHeight);addEventListener('resize',()=>tell('height',innerHeight));", "<p>signed in"),
    "/get": PAGE % ("Get", "tell('note',localStorage.getItem('note'));tell('cookie',document.cookie);", "<p>later"),
}


def paper():
    """A PDF of three pages with a line of text on each."""
    objs = ["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Count 3/Kids[4 0 R 6 0 R 8 0 R]>>",
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"]
    for n in range(3):
        text = f"BT /F1 40 Tf 80 700 Td (Paper page {n + 1}) Tj ET 1 0 0 rg 80 500 {100 * (n + 1)} 60 re f"
        objs += [f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Contents {5 + 2 * n} 0 R"
                 "/Resources<</Font<</F1 3 0 R>>>>>>", f"<</Length {len(text)}>>stream\n{text}\nendstream"]
    out, at = "%PDF-1.4\n", []
    for n, o in enumerate(objs, 1):
        at.append(len(out))
        out += f"{n} 0 obj{o}endobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objs) + 1}\n0000000000 65535 f \n" + "".join(f"{a:010} 00000 n \n" for a in at)
    return (out + f"trailer<</Size {len(objs) + 1}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF").encode()


REPORT = bytes((i * 7 + i // 251) & 255 for i in range(3 << 20))
uploads = []


class Web(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        path, _, query = self.path.partition("?")
        asked.append((path, self.headers.get("Cookie", "")))
        if path == "/tell":
            q = urllib.parse.parse_qs(query, keep_blank_values=True)
            told.append((q["k"][0], q["v"][0]))
        if path == "/report":
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Disposition", 'attachment; filename="report.bin"')
            self.send_header("Content-Length", str(len(REPORT)))
            self.end_headers()
            self.wfile.write(REPORT)
            return
        if path == "/paper.pdf":
            body = paper()
            self.send_response(200)
            self.send_header("Content-Type", "application/pdf")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        body = PAGES.get(path, "")
        if path in ("/mic", "/login", "/in"):  # shown from the guest's own server
            body = body.replace("fetch('/tell", f"fetch('{SITE}/tell").replace("keepalive:true", "mode:'no-cors'")
        body = body.encode()
        self.send_response(200 if path in PAGES or path == "/tell" else 404)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        uploads.append(self.rfile.read(int(self.headers["Content-Length"])))
        self.send_response(200)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def log_message(self, *_):
        pass


web = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Web)
threading.Thread(target=web.serve_forever, daemon=True).start()
SITE = f"http://10.0.2.2:{web.server_port}"
SOUND = ["-audiodev", "none,id=snd0", "-device", "ich9-intel-hda", "-device", "hda-duplex,audiodev=snd0"]


def check(ok, what):
    global fails
    print(("PASS: " if ok else "FAIL: ") + "browser: " + what, flush=True)
    fails += not ok
    return ok


def until(what, timeout=25):
    end = time.time() + timeout
    while time.time() < end:
        if what():
            return True
        time.sleep(.2)
    return bool(what())


class Guest:
    def __init__(self, name, *args):
        self.name, self.serial = name, f"{work}/{name}.log"
        sock = f"/tmp/sefar-{os.getpid()}.sock"
        if os.path.exists(sock):
            os.remove(sock)
        self.q = subprocess.Popen(
            ["qemu-system-x86_64", "-machine", "q35", "-cpu", "max", "-m", "4G", "-smp", "4",
             "-drive", f"if=pflash,format=raw,readonly=on,file={CODE}",
             "-drive", f"if=pflash,format=raw,file={work}/vars.fd",
             "-drive", f"file={disk},format=raw,if=none,id=d0", "-device", "ide-hd,drive=d0,bus=ide.0",
             "-device", "qemu-xhci,id=xhci", "-nic", "user,model=e1000", "-display", "none",
             "-serial", f"file:{self.serial}", "-monitor", f"unix:{sock},server=on,wait=off", *args])
        if not until(lambda: os.path.exists(sock), 10):
            raise SystemExit("QEMU did not start")
        self.m = socket.socket(socket.AF_UNIX)
        self.m.connect(sock)
        threading.Thread(target=lambda: all(iter(lambda: self.m.recv(65536), b"")), daemon=True).start()

    def log(self):
        return open(self.serial, "rb").read().decode("utf-8", "replace") if os.path.exists(self.serial) else ""

    def wait(self, text, timeout=60, since=0):
        return until(lambda: text in self.log()[since:] or self.q.poll() is not None, timeout) and text in self.log()[since:]

    def mon(self, cmd, pause=.12):
        self.m.sendall((cmd + "\n").encode())
        time.sleep(pause)

    def key(self, name, pause=.4):
        self.mon("sendkey " + name, pause)

    def keys(self, text):
        for c in text:
            self.mon("sendkey " + KEYS.get(c, c))

    def click(self, x, y, button=1, double=False):
        for _ in range(16):
            self.mon("mouse_move -100 -100", .03)
        time.sleep(.3)
        while x > 0 or y > 0:
            dx, dy = min(x, 20), min(y, 20)
            self.mon(f"mouse_move {dx} {dy}", .03)
            x, y = x - dx, y - dy
        time.sleep(.5)
        for b in (button, 0) * (2 if double else 1):
            self.mon(f"mouse_button {b}", .08)
        time.sleep(.7)

    def shot(self, name):
        self.mon(f"screendump {work}/{name}.png -f png", 1.2)

    def end(self):
        self.q.kill()
        self.q.wait()


def go(g, path, site=None, again=True):
    """An address typed in the toolbar; true once the page has run and shows
    (Chromium drops keys typed at a page that has not painted yet)."""
    title = re.search("<title>(.*?)<", PAGES[path])[1]
    before, since = told.count(("ready", title)), len(g.log())
    g.key("ctrl-l", .8)
    g.keys((site or SITE + path) + "\n")
    ok = until(lambda: told.count(("ready", title)) > before, 40)
    if not ok and again:
        print("browser: the address was not taken: typed again")
        return go(g, path, site, False)
    g.wait("Sefar page first nonempty paint", 15, since)
    time.sleep(1)
    return ok


def said(name, value, timeout=20):
    return until(lambda: (name, value) in told, timeout)


def last(name):
    return next((v for k, v in reversed(told) if k == name), None)


disk = f"{work}/disk.img"
# Stopped from outside, the machine still ends (the `finally` below runs).
for sig in (signal.SIGTERM, signal.SIGHUP):
    signal.signal(sig, lambda *_: sys.exit("browser: stopped from outside"))
ICON = (62, 202)  # Sefar Browser on the desktop
CLOSE = (121, 63)  # its window's close button


DOWNLOADS = (582, 226)  # in the file chooser (from its picture)
FIRST_FILE = (500, 313)
TERMINAL, BROWSER = (550, 752), (850, 752)  # in the Dock
ALLOW = (898, 532)  # in the system sheet
INSTALL_ALLOW = (899, 570)  # in the taller sheet of an install
SITE_ALLOW = (827, 468)  # in the browser's question
SAVE = (1027, 191)  # in the line about saving a password
KEY = (1022, 149)  # in the address
FIRST_NAME = (689, 408)  # in the list the key opens
SECRET = "kumquat-zebra-5521"  # what a person saves; nowhere on the disk


def start():
    """Start the installed disk, sign in, open the browser."""
    g = Guest("run", *(SOUND if "mic" in groups else []))
    if not check(g.wait("took over the screen", 150), "the installed disk starts"):
        raise SystemExit(1)
    time.sleep(6)
    g.keys(PASSWORD + "\n")
    if not g.wait("login mimi (desktop)", 12):
        g.keys(PASSWORD + "\n")  # typed before the field was there: a busy Mac
    if not check(g.wait("login mimi (desktop)", 20), "she signs in"):
        raise SystemExit(1)
    time.sleep(4)
    return g


def sign_in_again(g, password, name):
    """Log out, and in with `password`: her key is opened from the disk again."""
    g.click(*CLOSE)
    time.sleep(5)
    for at in ((459, 756), (420, 671), (724, 262)):  # Start, Power, Log out
        g.click(*at)
    since = len(g.log())
    time.sleep(5)
    g.keys(password + "\n")
    ok = check(g.wait("login mimi (desktop)", 25, since), "she signs in with the new password")
    time.sleep(5)
    serve(g, "login", "in")
    g.shot(name)
    return ok and check(open_browser(g), "the browser opens again")


def change_password(g, by, old, new):
    """Settings > Users, unlocked by `by`: another password for mimi."""
    global PASSWORD
    g.click(*CLOSE)
    time.sleep(5)
    since = len(g.log())
    g.click(62, 312, double=True)  # Settings, on the desktop
    time.sleep(4)
    g.click(326, 688)  # the end of the list of pages
    g.click(257, 564)  # Users
    if by != "mimi":
        g.click(577, 246)
        g.keys(by + "\t")
    g.keys(old + "\n")
    check(g.wait(f"users page unlocked by administrator {by}", 20, since), f"{by} unlocks Settings > Users")
    time.sleep(2)
    g.click(750, 303)  # her line
    g.click(607, 464)  # Change password
    g.shot("own-" + by)
    g.keys(new + "\n")
    if check(g.wait(f"password of mimi changed by {by}", 20, since), f"{by} changes her password"):
        PASSWORD = new  # what start() types from here on
    time.sleep(3)
    g.click(205, 83)  # the window's close button
    time.sleep(2)


def serve(g, *pages):
    """Pages of ours from the guest's own server: a site saved passwords and
    the microphone are allowed on. The Terminal is in front."""
    for name in pages:
        g.keys(f"http {SITE}/{name} > /tmp/{name}.html\n")
        time.sleep(3)
    g.keys("httpd 8080 /tmp\n")
    time.sleep(2)


def on_disk(text):
    """Is `text` anywhere on the disk, in either way of writing it?"""
    wanted = [text.encode(), text.encode("utf-16-le")]
    tail = b""
    with open(disk, "rb") as f:
        while part := f.read(1 << 24):
            if any(w in tail + part for w in wanted):
                return True
            tail = part[-200:]
    return False


def fill_login(g, name):
    """Open the page, take the saved name from the key in the address."""
    told.clear()
    ok = go(g, "/login", "http://localhost:8080/login.html")
    time.sleep(2)
    check(ok and last("filled") is None, "nothing is filled in by itself")
    g.click(*KEY)
    time.sleep(3)
    g.shot(name)
    g.click(*FIRST_NAME)
    check(said("filled", "text aras") and said("filled", "password " + SECRET[::-1]), "a click on the name fills both fields")


def open_browser(g):
    since = len(g.log())
    g.click(*ICON, double=True)
    ok = g.wait("Sefar UI first paint", 60, since)
    time.sleep(3)
    return ok


def system_files():
    """Put this ISO's system on the installed disk's start partition."""
    parts = subprocess.run(["xorriso", "-osirrox", "on", "-indev", iso, "-find", "/boot", "-type", "f"],
                           capture_output=True, text=True, check=True).stdout
    names = [n.strip("'\n") for n in parts.splitlines() if n.startswith("'")]
    out = tempfile.mkdtemp(dir=work)
    data = open(disk, "rb")
    data.seek(1024)
    first = struct.unpack("<Q", data.read(128)[32:40])[0]
    at = f"{disk}@@{first * 512}"
    listing = subprocess.run(["mdir", "-b", "-/", "-i", at, "::/"], capture_output=True, text=True).stdout
    for name in names:
        if name.endswith("boot.conf"):
            continue  # the installer marked this disk's own as installed
        # A disk just installed starts from boot/a (docs/system-update-plan.md).
        to = name if f"::{name}\n" in listing else name.replace("/boot/", "/boot/a/", 1)
        if f"::{to}\n" in listing:
            subprocess.run(["xorriso", "-osirrox", "on", "-indev", iso, "-extract", name, f"{out}/f"], check=True,
                           stderr=subprocess.DEVNULL)
            os.chmod(f"{out}/f", 0o644)
            subprocess.run(["mcopy", "-o", "-i", at, f"{out}/f", "::" + to], check=True)
            os.remove(f"{out}/f")
            print("replaced", to, flush=True)


try:
    if not os.path.exists(f"{work}/installed.img"):
        with open(disk, "wb") as f:
            f.truncate(4 << 30)
        shutil.copy(VARS, f"{work}/vars.fd")
        g = Guest("install", "-drive", f"file={iso},format=raw,if=none,id=u0,snapshot=on",
                  "-device", "usb-storage,bus=xhci.0,drive=u0,bootindex=1")
        try:
            check(g.wait("took over the screen", 150), "the ISO starts from a USB drive")
            time.sleep(6)
            g.shot("install")
            for x, y in [(850, 756), (856, 667), (480, 290), (856, 667), (856, 667), INSTALL_ALLOW]:
                g.click(x, y)
                time.sleep(1)
            check(g.wait("install on sata0: done", 200), "installed on a blank disk")
        finally:
            g.shot("installed")
            g.end()
        g = Guest("first")
        try:
            g.wait("took over the screen", 150)
            time.sleep(6)
            g.keys(f"mimi\t{PASSWORD}\t{PASSWORD}\n")
            check(g.wait("first run: account mimi created"), "the first account is made")
            time.sleep(16)  # written to the disk by itself
            g.shot("desktop")
        finally:
            g.end()
        shutil.copy(disk, f"{work}/installed.img")
        shutil.copy(f"{work}/vars.fd", f"{work}/installed-vars.fd")
        shutil.copy(iso + ".sha256", f"{work}/installed.sha256")
    shutil.copy(f"{work}/installed.img", disk)
    shutil.copy(f"{work}/installed-vars.fd", f"{work}/vars.fd")
    if open(iso + ".sha256").read() != open(f"{work}/installed.sha256").read():
        system_files()
        shutil.copy(disk, f"{work}/installed.img")
        shutil.copy(iso + ".sha256", f"{work}/installed.sha256")

    g = start()
    try:
        if "passwords" in groups:
            check("cannot write /disk/vault" not in g.log(), "her key is on the disk")
            for command in ["cat /disk/vault", "rm /disk/vault", "echo x > /disk/vault", "echo x >> /disk/vault", "ls -l /disk"]:
                g.keys(command + "\n")
                time.sleep(1.5)
            g.shot("vault-hers")
        if "mic" in groups:  # the Terminal is in front after signing in
            g.keys("record 3 /tmp/m.wav\n")
            check(g.wait("asked: Listen to the microphone", 15), "a program that records makes the system ask")
            time.sleep(2)
            g.shot("mic-sheet")
            check("microphone: recording" not in g.log(), "nothing is recorded before the answer")
            g.key("ret")
            time.sleep(2)
            check("microphone: recording" not in g.log(), "Enter does not allow it")
            g.shot("mic-refused")
            g.keys("record 3 /tmp/m.wav\n")
            time.sleep(3)
            g.click(*ALLOW)
            check(g.wait("microphone: recording", 10), "recording starts after a click on Allow")
            time.sleep(1.3)
            g.shot("mic-sign")
            time.sleep(4)
            g.shot("mic-recorded")
        if {"mic", "passwords"} & set(groups):
            serve(g, "mic", "login", "in")
        opened = open_browser(g)
        check(opened, "the browser opens")
        if not opened:
            sys.exit("browser: nothing else can be tried")
        check(g.wait("Sefar profile kept=1", 5), "with her own folder")
        g.shot("start")

        if "typing" in groups:
            check(go(g, "/type"), "a page opens from its address")
            g.keys("abc ")
            check(said("typed", "abc "), "English letters")
            g.key("alt-shift")
            g.keys("sghl")
            g.keys(" b")
            check(said("typed", "abc سلام لا"), "Arabic letters, and lam-alef from one key")
            check(("key", "س KeyS") in told, "the page sees the letter and its key")
            g.key("shift-h")
            check(said("typed", "abc سلام لاأ"), "a letter with Shift")
            g.shot("arabic")
            g.key("ctrl-l")
            g.keys("sghl")
            g.shot("arabic-address")
            g.key("alt-shift")
            g.key("esc")

        if "dialogs" in groups:
            check(go(g, "/keys"), "the page of keys opens")
            g.keys("1")
            asks = said("alert", "asks")
            time.sleep(3)
            g.shot("alert")
            check(asks and last("alert") == "asks", "a message box holds the page")
            g.key("ret")
            check(said("alert", "done"), "OK lets it go on")
            g.keys("2")
            time.sleep(3)
            g.key("esc")
            check(said("confirm", "false"), "confirm: Escape says no")
            g.keys("2")
            time.sleep(3)
            g.key("ret")
            check(said("confirm", "true"), "confirm: Enter says yes")
            g.keys("3")
            time.sleep(3)
            g.keys("mimi")
            g.shot("prompt")
            g.key("ret")
            check(said("prompt", "mimi"), f"prompt: the answer arrives ({last('prompt')})")
            time.sleep(4)
            g.shot("answered")
            g.keys("6")
            check(said("guard", "on"), "a page has unsaved work")
            g.key("ctrl-w")
            time.sleep(8)
            g.shot("leave")
            g.key("esc")
            time.sleep(4)
            done = told.count(("alert", "done"))
            g.keys("1")
            time.sleep(4)
            g.key("ret")
            check(until(lambda: told.count(("alert", "done")) > done), "a page with unsaved work stays when asked to")
            g.key("ctrl-w")
            time.sleep(4)
            g.key("ret")
            time.sleep(5)
            g.shot("left")

        if "tabs" in groups:
            check(go(g, "/keys"), "the page of keys opens")
            g.keys("7")
            check(said("ready", "Linked"), "a link opens a new tab")
            time.sleep(3)
            g.shot("linked")
            g.key("ctrl-w")
            time.sleep(3)
            g.keys("4")
            check(said("open", "true") and said("ready", "Child"), "a page opens a window after a key")
            time.sleep(3)
            g.keys("8")
            time.sleep(2)
            g.keys("5")
            check(said("late", "false", 25), "a window nobody asked for is blocked")
            check(("/advert", "") not in asked, "and never loaded")
            g.shot("popup")

        if "menu" in groups:
            check(go(g, "/keys"), "the page of keys opens")
            g.click(700, 600, 2)  # QEMU: 2 is the right button
            time.sleep(3)
            g.shot("menu-page")
            check(last("context") is not None, f"a right click reaches the page (button {last('press')})")
            g.key("esc")
            g.key("ctrl-f")
            time.sleep(2)
            g.keys("apple")
            time.sleep(1)
            g.key("ret")
            time.sleep(2)
            g.shot("find")
            g.key("esc")
            g.key("ctrl-d")
            time.sleep(3)  # Return saves only once the sheet has the keyboard
            g.shot("bookmark")
            g.key("ret")
            time.sleep(2)
            g.shot("bookmark-kept")
            told.clear()
            g.key("ctrl-equal")
            check(said("zoom", "1.10"), f"Ctrl and = makes the page larger ({last('zoom')})")
            g.key("ctrl-minus")
            check(said("zoom", "1.00"), f"Ctrl and - makes it smaller ({last('zoom')})")
            g.key("ctrl-minus")
            check(said("zoom", "0.90"), "and smaller still")
            told.clear()
            g.key("ctrl-0")
            check(said("zoom", "1.00"), f"Ctrl and 0 gives its own size back ({last('zoom')})")
            g.click(290, 263)
            g.key("end")
            g.key("shift-left")
            g.key("shift-left")
            check(said("selected", "xt"), f"Shift and an arrow select ({last('selected')})")
            g.key("ctrl-shift-left")
            check(said("selected", "text"), f"with Ctrl, a word ({last('selected')})")
            g.key("ctrl-h")
            time.sleep(6)
            g.shot("history")
            told.clear()
            since = len(g.log())
            g.click(599, 311)
            check(said("ready", "Keys", 40), "History opens in a tab, and a click opens a page of it")
            g.wait("Sefar page first nonempty paint", 15, since)
            time.sleep(3)
            g.shot("history-opened")
            g.key("ctrl-w")
            time.sleep(2)
            g.shot("history-again")
            g.key("ctrl-w")
            time.sleep(2)

        if "speed" in groups:
            check(go(g, "/speed"), "the page of speed opens")
            until(lambda: last("wasm") is not None, 90)
            told_speed = [v for k, v in told if k == "speed"]
            print("browser: speed:", "; ".join(told_speed), "| wasm:", last("wasm"), flush=True)
            # The answers of the same page in Node on another computer.
            right = {"numbers": 667472, "objects": 249500, "text": 1265, "sorting": 2141699584,
                     "pixels": 4143892, "calls": 987}
            answers = {v.split()[0]: int(v.split()[3]) for v in told_speed if v.split()[2] == "true"}
            check(answers == right, "six kinds of work, always the right answer")

        if "mic" in groups:
            check(go(g, "/mic", "http://localhost:8080/mic.html"), "the page of the microphone opens")
            check(said("may", "prompt"), f"the site has no leave yet ({last('may')})")
            g.key("3")
            check(said("camera", "NotFoundError") or last("camera") == "NotAllowedError", f"no camera ({last('camera')})")
            g.key("1", 6)
            g.shot("mic-site")
            check("[crash]" not in g.log(), "and no process falls when a camera is asked for")
            check(last("mic") is None, "the page waits for the answer")
            since = len(g.log())
            g.click(*SITE_ALLOW)
            check(g.wait("asked: Listen to the microphone", 15, since), "then the system asks for the browser")
            time.sleep(2)
            g.shot("mic-system")
            g.click(*ALLOW)
            check(said("mic", "open", 30), f"the page hears after both ({last('mic')})")
            until(lambda: last("tone") is not None, 30)
            hz, loud = map(int, (last("tone") or "0 0").split())
            check(abs(hz - 440) < 25 and loud > 100, f"the page hears the 440 Hz of the test ({hz} Hz, {loud} of 255)")
            g.shot("mic-page")
            g.key("2")
            check(said("mic", "stopped"), "the page stops")
            time.sleep(3)
            g.shot("mic-off")

        if "history" in groups:
            for path in ("/set", "/get", "/keys"):
                go(g, path)

            def first(title, what, timeout=40):
                """The first line of the list opens the page with this title."""
                told.clear()
                g.click(599, 311)
                ok = until(lambda: ("ready", title) in told, timeout)
                if what:
                    check(ok, what)
                if ok:
                    time.sleep(3)
                    g.key("ctrl-w")
                time.sleep(3)
                return ok

            g.key("ctrl-h")
            time.sleep(5)
            g.keys("get")
            time.sleep(3)
            g.shot("history-search")
            first("Get", "History finds a page by its name")
            g.key("ctrl-w")
            time.sleep(2)
            g.key("ctrl-h")
            time.sleep(5)
            g.click(154, 327)  # Yesterday: nothing
            time.sleep(3)
            g.shot("history-yesterday")
            check(not first("Get", "", 6), "no page is from yesterday")
            g.click(141, 290)  # Today
            time.sleep(3)
            first("Get", "but from today")
            g.click(1160, 311)  # its cross
            time.sleep(3)
            g.key("ctrl-w")
            time.sleep(2)
            g.key("ctrl-h")
            time.sleep(5)
            g.shot("history-forgot")
            first("Keys", "a page taken out does not come back")
            g.click(433, 311)
            time.sleep(2)
            g.click(433, 403)  # the line above the list moved it
            time.sleep(2)
            g.shot("history-chosen")
            g.click(1141, 267)
            time.sleep(3)
            g.key("ctrl-w")
            time.sleep(2)
            g.key("ctrl-h")
            time.sleep(5)
            g.shot("history-empty")
            check(not first("Keys", "", 6) and ("ready", "Set") not in told, "nor do two taken out together")
            g.key("ctrl-w")
            time.sleep(2)

        if "full" in groups:
            check(go(g, "/full"), "the page of full screen opens")
            told.clear()
            g.keys("f")
            check(said("full", "true 1280x800"), f"a page fills the screen ({last('full')})")
            g.shot("full")
            g.key("esc")
            check(until(lambda: (last("full") or "").startswith("false")), f"Escape gives it back ({last('full')})")
            time.sleep(1)
            g.shot("full-left")

        if "files" in groups:
            check(go(g, "/files"), "the page of files opens")
            ended = lambda n: until(lambda: g.log().count("Sefar download ended state=1 ") >= n, 40)
            g.keys("1")
            check(ended(1), "a file is downloaded")
            g.keys("2")
            time.sleep(6)
            g.shot("files-ask")
            check(ended(2), "one more after a key, the next one asks")
            g.key("ret")  # the box's first button: Block
            time.sleep(3)
            check(g.log().count("Sefar download ended state=1 ") == 2, "and Enter does not allow it")
            g.keys("3")
            time.sleep(4)
            g.shot("files-home")
            g.click(*DOWNLOADS)
            time.sleep(4)
            g.shot("files-list")
            g.click(*FIRST_FILE, double=True)
            check(until(lambda: uploads, 20), f"a file is sent to the page ({last('chosen')})")
            check(bool(uploads) and hashlib.sha256(uploads[0]).digest() == hashlib.sha256(REPORT).digest(),
                  "it is the file that was downloaded, byte for byte")
            g.shot("files-sent")
            g.key("ctrl-p")
            check(g.wait("Sefar page as PDF result=0", 30), "the page is saved as a PDF")
            time.sleep(3)
            g.shot("pdf-saved")

        if "pdf" in groups:
            g.key("ctrl-l", .8)
            g.keys(SITE + "/paper.pdf\n")
            check(g.wait("Sefar PDF pages=3", 60), "a PDF opens, drawn by its own process")
            time.sleep(4)
            g.shot("pdf")
            g.key("ctrl-f")
            time.sleep(2)
            g.keys("page 3")
            time.sleep(10)
            g.shot("pdf-find")
            time.sleep(15)
            g.shot("pdf-later")
            g.key("esc")
            time.sleep(1)

        if "webgl" in groups:
            check(go(g, "/webgl"), "the page of WebGL opens")
            until(lambda: last("webgl") is not None, 60)
            check(last("webgl") in ("255 128 0 255", "255 127 0 255"), f"WebGL draws ({last('webgl')})")
            g.shot("webgl")

        if "two" in groups:
            check(go(g, "/two"), "the page of both WebGLs opens")
            until(lambda: last("two") is not None, 90)
            check(last("two") == "wrong 0 errors 00", f"both draw, in turns ({last('two')})")
            print("browser: they are:", last("who"))
            g.shot("two")

        if "gone" in groups:
            check(go(g, "/webgl"), "the page of WebGL opens")
            apart = re.findall(r"Sefar: drawing is in process (\d+)", g.log())
            check(len(apart) == 1, f"a process of its own draws ({apart})")
            # Her Terminal may not end it. A service of test images does
            # (p3test end-told), for the number she writes down.
            g.click(*TERMINAL)
            time.sleep(1)
            g.keys(f"kill {apart[0]}\n")
            time.sleep(1)
            g.shot("gone-refused")
            check("The GPU process has crashed" not in g.log(), "her Terminal may not end it")
            g.keys(f"echo {apart[0]} > /tmp/end\n")
            check(g.wait("The GPU process has crashed 1 time", 20), "it ends in the middle")
            check(until(lambda: g.log().count("Sefar: drawing is in process") == 2, 20), "another one starts")
            g.click(*BROWSER)
            time.sleep(4)
            g.shot("gone")
            told.clear()
            check(go(g, "/webgl"), "the browser goes on: the page opens again")
            check(until(lambda: last("webgl"), 20) and last("webgl").startswith("255 128 0"), f"and WebGL draws ({last('webgl')})")
            check(go(g, "/type"), "another page opens")
            g.keys("abc ")
            check(said("typed", "abc "), "and takes keys")

        if "alike" in groups:
            check(go(g, "/alike"), "the page that compares both WebGLs opens")
            until(lambda: ("alike", "done") in told, 150)
            time.sleep(1)
            scenes = [v for k, v in told if k == "alike" and v != "done"]
            # A few texels at edges may fall on either side. What sefar-vk
            # still leaves out (docs/webgl-card-plan.md, D-2) is known; with
            # SwiftShader under both there is nothing to leave out.
            missing = {"floats"}
            if "Sefar: WebGL 1 pages ask for Vulkan device" not in g.log():
                missing = set()
            # A scene that draws nothing compares nothing.
            other = [v for v in scenes if v.split()[3] == "0"
                     or (int(v.split()[1]) > 40 or "error" in v) != (v.split()[0] in missing)]
            for v in scenes:
                print("browser: alike:", v)
            check(("alike", "done") in told and not other, f"{len(scenes) - len(missing)} scenes look alike, {len(missing)} left out for now, {len(other)} surprises")
            g.shot("alike")

        if "measure" in groups:
            g.key("ctrl-l", .8)
            g.keys(SITE + "/measure\n")
            check(until(lambda: any(u.startswith(b"webgl measure") for u in uploads), 150), "the page that measures WebGL comes to its end")
            text = next((u for u in uploads if u.startswith(b"webgl measure")), b"").decode()
            print(text)
            check(text.count("cubes") == 3 and "failed" not in text, "with all its scenes")
            g.shot("measure")

        if "clip" in groups:
            check(go(g, "/keys"), "the page of keys opens")
            g.click(200, 262)
            time.sleep(2)
            g.key("ctrl-a")
            time.sleep(1)
            g.key("ctrl-c")
            time.sleep(2)
            g.click(*CLOSE)
            time.sleep(6)
            check(open_browser(g), "it opens again")
            check(go(g, "/type"), "a page to paste in opens")
            told.clear()
            g.key("ctrl-v")
            check(said("typed", "box text"), f"text copied before closing is pasted ({last('typed')})")
            g.shot("pasted")

        if "passwords" in groups:
            here = "http://localhost:8080/login.html"
            check(go(g, "/login", here), "the page to sign in opens")
            # The message of the group before (a file saved) goes away about
            # now, and the page grows: not what is looked for here.
            time.sleep(3)
            told[:] = [t for t in told if t[0] != "height"]
            g.keys("sara\twrong-one\n")
            check(said("sent", "sara " + "wrong-one"[::-1]), "a wrong password is sent")
            time.sleep(8)
            seen = [v for k, v in told if k == "height"]
            check(not seen, f"a password the site refused is not offered for saving ({seen})")
            g.shot("pw-refused")
            g.keys(SECRET + "\n")
            check(said("sent", "sara " + SECRET[::-1]), "the right one is sent")
            check(said("ready", "In"), "the site goes on")
            check(until(lambda: len([v for k, v in told if k == "height"]) > 1, 20), "saving it is offered")
            time.sleep(4)
            g.shot("pw-offer")
            g.click(*SAVE)
            time.sleep(3)
            g.shot("pw-saved")
            fill_login(g, "pw-names")
            g.shot("pw-filled")
            told.clear()
            g.key("ret")
            check(said("sent", "sara " + SECRET[::-1]) and said("ready", "In"), "she signs in with it")
            time.sleep(6)
            check(len([v for k, v in told if k == "height"]) == 1, "what is saved is not offered again")
            g.click(*CLOSE)
            time.sleep(20)  # written to the disk by itself
            g.end()
            check(on_disk("SefarPasswords1"), "the sealed file is on the disk")
            check(not on_disk(SECRET), "her password is nowhere on the disk")
            check(SECRET not in g.log(), "nor in the log")
            g = start()
            serve(g, "login", "in")
            check(open_browser(g), "it opens after a restart")
            fill_login(g, "pw-kept")
            change_password(g, "mimi", PASSWORD, "second-22")
            if sign_in_again(g, "second-22", "own-again"):
                fill_login(g, "pw-own")
            # Without her old password nobody can open her key: the saved
            # passwords stay shut, and are put aside, not lost.
            since = len(g.log())
            change_password(g, "root", ROOT, "third-333")
            if sign_in_again(g, "third-333", "other-again"):
                check("vault of mimi: the password was changed without the old one" in g.log()[since:],
                      "after another administrator's change she has a new key")
                go(g, "/login", "http://localhost:8080/login.html")
                told.clear()
                g.click(*KEY)
                time.sleep(3)
                g.shot("pw-shut")
                g.click(*FIRST_NAME)
                time.sleep(3)
                check(last("filled") is None, "and what the old key sealed is not filled in")
                g.key("esc")
                check("Sefar passwords do not open, kept aside" in g.log()[since:], "the sealed file is kept aside")
            check(not any(w in g.log() for w in ("second-22", "third-333")), "no password in the log")

        if "keep" in groups:
            check(go(g, "/set"), "a page signs her in")
            g.key("ctrl-d")
            time.sleep(1)
            g.key("ret")
            time.sleep(4)
            g.click(*CLOSE)
            time.sleep(6)
            g.shot("closed")
            check(open_browser(g), "it opens again")
            told.clear()
            check(go(g, "/get"), "the page of later opens")
            check(said("cookie", "login=yes") and said("note", "kept"), "the sign-in is kept after closing")
            g.shot("again")
            time.sleep(16)
            g.end()
            g = start()
            check(open_browser(g), "it opens after a restart")
            told.clear()
            check(go(g, "/get"), "the page of later opens")
            check(said("cookie", "login=yes") and said("note", "kept"), "the sign-in is kept after a restart")
            g.key("ctrl-h")
            time.sleep(6)
            g.shot("history-kept")
            told.clear()
            g.click(599, 347)  # the second line: the page before this one
            check(said("ready", "Set", 40), "History is kept after a restart, and opens the page before")
            time.sleep(3)
            g.shot("star-kept")
    finally:
        g.shot("end")
        g.end()
finally:
    if os.path.exists(disk):
        os.remove(disk)
print(f"browser: {fails} failed, pictures in {work}")
sys.exit(fails > 0)
