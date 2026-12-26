"""Put the page and all it uses into one file: python3 -I make.py"""
import base64, glob, json, os, re
os.chdir(os.path.dirname(os.path.abspath(__file__)))
KIND = {"svg": "image/svg+xml", "jpg": "image/jpeg", "png": "image/png", "ttf": "font/ttf"}
def data(p):
    b = open(p, "rb").read()
    if p.endswith("svg"):  # the drawing only, without the long record of who made it
        b = re.sub(rb"<metadata>.*?</metadata>", b"", b, flags=re.S)
    return "data:%s;base64,%s" % (KIND[p.rsplit(".", 1)[1]], base64.b64encode(b).decode())
def text(p):
    return open("src/" + p, encoding="utf-8").read()
files = glob.glob("../color-icons/*.svg") + ["../monitor/icon-1.svg", "src/avatar.png"]
files += ["../basic-apps/%s.svg" % n for n in ("calculator", "editor", "images", "screenshot")]
files += glob.glob("pictures/today-*.jpg") + glob.glob("pictures/glass-*.jpg")
css = text("style.css").replace("../basic-apps/ReadexPro.ttf", data("../basic-apps/ReadexPro.ttf"))
page = text("page.html").replace('<link rel="stylesheet" href="style.css">', "<style>\n" + css + "</style>")
table = "<script>const DATAURI=" + json.dumps({p: data(p) for p in sorted(files)}) + "</script>"
page = re.sub(r'<script src="([a-z]+\.js)"></script>', lambda m: "<script>\n" + text(m[1]) + "</script>", page)
page = page.replace("<main>", table + "\n<main>", 1)
assert "src=\"art.js" not in page
open("index.html", "w", encoding="utf-8").write(page)
print(len(page) // 1024, "KiB")
