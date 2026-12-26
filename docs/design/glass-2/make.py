"""Put the page and all it uses into one file: python3 -I make.py [--first: before the pictures exist]
The engine, the signs and the old look are read from ../liquid-glass and ../settings-pages and never changed here."""
import base64, glob, json, os, re, sys
os.chdir(os.path.dirname(os.path.abspath(__file__)))
OLD, SET = "../liquid-glass/src/", "../settings-pages/"
KIND = {"svg": "image/svg+xml", "jpg": "image/jpeg", "png": "image/png", "ttf": "font/ttf"}
def data(p):
    b = open(p, "rb").read()
    if p.endswith("svg"):
        b = re.sub(rb"<metadata>.*?</metadata>", b"", b, flags=re.S)
    return "data:%s;base64,%s" % (KIND[p.rsplit(".", 1)[1]], base64.b64encode(b).decode())
def text(p):
    return open(p, encoding="utf-8").read()
pics = {p: data(p) for p in glob.glob("../color-icons/*.svg") + ["../monitor/icon-1.svg", "../basic-apps/photo.jpg"]}
pics |= {"../basic-apps/%s.svg" % n: data("../basic-apps/%s.svg" % n) for n in ("calculator", "editor", "images", "screenshot")}
pics |= {"../color-icons/" + os.path.basename(p): data(p) for p in glob.glob(SET + "icons/*.svg")}
pics["src/avatar.png"] = data(OLD + "avatar.png")
if "--first" not in sys.argv:
    pics |= {os.path.basename(p)[:-4]: data(p) for p in glob.glob("pictures/old-*.jpg") + glob.glob("pictures/new-*.jpg")}
old = text(OLD + "page.js")
kinds = old[old.index("const D=["):old.index("const SAY=")]
screens = text(OLD + "screens.js")
names = "T|ico|pic|g|figure|DOCK|dock|deskIcons|win|btn|PAPER|lines|FILES|thumb"
chrome = "".join(l + "\n" for l in screens.split("\n") if re.match(r"const (%s)=" % names, l))
i = screens.index("const win=")  # these two take more than one line
chrome = re.sub(r"(?m)^const win=.*\n", "", chrome) + screens[i:screens.index("\n", screens.index("\n", i) + 1) + 1]
i = screens.index("const files=")
chrome += screens[i:screens.index("\nconst sw=", i) + 1]
css = text(OLD + "style.css").replace("../basic-apps/ReadexPro.ttf", data("../basic-apps/ReadexPro.ttf"))
scripts = [text(OLD + "art.js"), text(OLD + "glass.js"), text(OLD + "icons.js"), "const DATAURI=" + json.dumps(pics),
           text(SET + "src/state.js"), chrome, kinds, text(SET + "src/pages.js").replace("Glass bars, menus and window frames", "Glass bars, menus and window sides").replace("وإطارات النوافذ", "وجانب النوافذ"), text("src/scenes.js"), text("src/page.js")]
page = text("src/page.html").replace("/*css*/", css + "\n" + text(SET + "src/settings.css") + "\n" + text("src/new.css"))
page = page.replace("<!--scripts-->", "".join("<script>\n%s</script>\n" % s for s in scripts))
open("index.html", "w", encoding="utf-8").write(page)
print(len(page) // 1024, "KiB")
