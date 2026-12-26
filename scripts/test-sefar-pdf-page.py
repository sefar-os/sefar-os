# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Exercise the page that shows a PDF, with a stand-in for the browser."""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile
import threading
import time
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer

ui = Path(__file__).resolve().parents[1] / "ports/chromium/ui"
chrome = (os.environ.get("CHROME") or shutil.which("chromium") or
          shutil.which("google-chrome") or
          "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
checks = """
window.onerror=(msg,src,line)=>{document.title='FAILED '+line+' '+msg};
const told=[], check=(ok,what)=>{if(!ok) throw Error(what)};
tell=(what,args={})=>told.push({what,...args});
const send=(kind,data)=>dispatchEvent(new MessageEvent('message',{data:kind+JSON.stringify(data)}));
let frames=0;
const later=f=>{frames=8;const step=()=>--frames?requestAnimationFrame(step):f();step()};
send('pdf-locked:',{again:false});
check(!$('lock').hidden,'asks for a password');
$('password').value='x';
$('lock').requestSubmit();
check(told.at(-1).text==='x' && !$('password').value,'password told once');
send('pdf-open:',{name:'<b>a.pdf',pages:Array(40).fill([595,842])});
check($('lock').hidden && $('name').textContent==='<b>a.pdf' && $('count').textContent==='of 40','name and count');
later(()=>{
  const asked=told.filter(t=>t.what==='draw').map(t=>t.page);
  check(asked.includes(0) && !asked.includes(20),'draws only what is near');
  send('pdf-page:',{page:0,png:'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII='});
  check($('pages').children[0].querySelector('img'),'shows the picture');
  send('pdf-go:',{page:20});
  later(()=>{
    check($('number').value==='21','goes to a page '+$('number').value+' '+scrollY);
    check(told.filter(t=>t.what==='draw'&&t.page>5)[0].page===20,'draws it before the pages around it');
    check(!$('pages').children[0].firstChild,'drops far pictures');
    const width=$('pages').children[20].offsetWidth;
    $('more').click();
    check($('pages').children[20].offsetWidth>width,'larger');
    $('copy').click();
    later(()=>{
      check(told.some(t=>t.what==='copy'&&t.page===20),'copies the page in sight');
      $('save').click();
      check(told.at(-1).what==='save','saves');
      send('pdf-failed:',{});
      check(!$('failed').hidden,'says when it fails');
      document.title='PDF passed';
    });
  });
});
"""


class Pages(SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/wait":
            time.sleep(4)  # Chrome reads the result once everything has loaded.
        try:
            super().do_GET()
        except BrokenPipeError:
            pass  # Chrome closed first

    def log_message(self, *_):
        pass


with tempfile.TemporaryDirectory() as tmp:
    test = Path(tmp) / "ui"
    shutil.copytree(ui, test)
    trust = "e.source!==null || !e.isTrusted || "
    code = (ui / "pdf.js").read_text()
    assert trust in code
    (test / "pdf.js").write_text(code.replace(trust, "") + checks)
    page = (ui / "pdf.html").read_text()
    policy = "img-src data:"
    assert policy in page
    (test / "pdf.html").write_text(page.replace(policy, policy + " 'self'") +
                                   '<img src="/wait" hidden>')
    server = ThreadingHTTPServer(("127.0.0.1", 0), partial(Pages, directory=str(test)))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    for size in ("1180,760", "640,480"):
        result = subprocess.run(
            [chrome, "--headless", "--disable-gpu", "--no-first-run",
             "--disable-background-networking", "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
             "--user-data-dir=" + tmp + "/profile", "--window-size=" + size, "--dump-dom", f"http://127.0.0.1:{server.server_port}/pdf.html"],
            capture_output=True, timeout=60, check=True)
        if b"<title>PDF passed</title>" not in result.stdout:
            raise SystemExit("PDF page failed at " + size + "\n" + result.stdout.decode()[:900])
        print("Sefar PDF page passed", size, flush=True)
