"""Put the page and all it uses into one file: python3 -I make.py
The glass, its colours, the line signs and the wallpapers are those of ../liquid-glass, read and never changed here."""
import base64, glob, json, os, re
os.chdir(os.path.dirname(os.path.abspath(__file__)))
OLD = "../liquid-glass/src/"
KIND = {"svg": "image/svg+xml", "jpg": "image/jpeg", "png": "image/png", "ttf": "font/ttf"}
def data(p):
    b = open(p, "rb").read()
    if p.endswith("svg"):  # the drawing only, without the long record of who made it
        b = re.sub(rb"<metadata>.*?</metadata>", b"", b, flags=re.S)
    return "data:%s;base64,%s" % (KIND[p.rsplit(".", 1)[1]], base64.b64encode(b).decode())
def text(p):
    return open(p, encoding="utf-8").read()
pics = {p: data(p) for p in glob.glob("../color-icons/*.svg") + ["../monitor/icon-1.svg", "../basic-apps/photo.jpg"]}
pics |= {"../basic-apps/%s.svg" % n: data("../basic-apps/%s.svg" % n) for n in ("calculator", "editor", "images", "screenshot")}
pics |= {"../color-icons/" + os.path.basename(p): data(p) for p in glob.glob("icons/*.svg")}
pics["src/avatar.png"] = data(OLD + "avatar.png")
old = text(OLD + "page.js")
kinds = old[old.index("const D=["):old.index("const SAY=")]  # the material: one place, not a copy
screens = text(OLD + "screens.js")
chrome = "".join(l + "\n" for l in screens.split("\n") if re.match(r"const (T|ico|pic|g|figure|DOCK|dock|deskIcons)=", l))
css = text(OLD + "style.css").replace("../basic-apps/ReadexPro.ttf", data("../basic-apps/ReadexPro.ttf"))
scripts = [text(OLD + "art.js"), text(OLD + "glass.js"), text(OLD + "icons.js"), "const DATAURI=" + json.dumps(pics),
           text("src/state.js"), chrome, kinds, text("src/pages.js"), text("src/page.js")]
page = text("src/page.html").replace("/*css*/", css + "\n" + text("src/settings.css"))
page = page.replace("<!--scripts-->", "".join("<script>\n%s</script>\n" % s for s in scripts))
open("index.html", "w", encoding="utf-8").write(page)
print(len(page) // 1024, "KiB")
