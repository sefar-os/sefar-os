#!/usr/bin/env python3
"""Writes index.html: the Mac set, the Windows set and the present icons,
large, in a dock and at the desktop's own sizes. Usage: page.py"""
import os
HERE = os.path.dirname(os.path.abspath(__file__))
NAMES = {
    "files": "الملفات", "browser": "المتصفح", "terminal": "الطرفية", "assistant": "المساعد", "monitor": "مراقب النظام",
    "activity": "النشاط", "settings": "الإعدادات", "calculator": "الحاسبة", "editor": "محرر النصوص", "images": "الصور",
    "screenshot": "لقطة الشاشة", "clipboard": "الحافظة", "launcher": "كل التطبيقات", "install": "التثبيت",
    "display": "الشاشة", "sound": "الصوت", "appearance": "المظهر", "language": "اللغة", "users": "المستخدمون",
    "security": "الأمان", "app": "تطبيق مثبّت",
}
FIVE = ("calculator", "clipboard", "editor", "images", "screenshot")
DOCK = ["launcher", "files", "browser", "terminal", "assistant", "monitor", "settings", "editor", "images"]
SMALL = ["files", "browser", "terminal", "monitor", "activity", "settings", "calculator", "editor", "images", "screenshot"]
SETS = [
    ("mac", "بطريقة الماك", "مربع واحد بهامش حوله، وضوء من الأعلى. المربع نفسه هو الشيء: مجلد، وشاشة طرفية، وصندوق سماعة. مواد واقعية وظلال ناعمة.", lambda a: f"mac/{a}.svg"),
    ("windows", "بطريقة ويندوز", "بلا مربع. لكل تطبيق شكله الخاص، من طبقات سميكة متراكبة، بتدرّج مائل من أعلى اليسار، وتفاصيل قليلة.", lambda a: f"windows/{a}.svg"),
    ("now", "الحالية، للمقارنة", "مربع بلون لكل تطبيق، وفوقه رسم أبيض بسيط. الحافظة والتطبيق المثبّت ليس لهما رسم هنا.",
     lambda a: f"../{'basic-apps' if a in FIVE else 'color-icons'}/{a}.svg"),
]


def img(src, size, alt=""):
    return f'<img src="{src}" width="{size}" height="{size}" alt="{alt}">'


def section(key, title, text, src):
    missing = ("clipboard", "app") if key == "now" else ()
    big = "".join('<figure>' + ('<span class="none"></span>' if a in missing else img(src(a), 104, n)) + f"<figcaption>{n}</figcaption></figure>"
                  for a, n in NAMES.items())
    dock = "".join(img(src(a), 44) for a in DOCK)
    sizes = "".join('<div class="size"><b dir="ltr">%d</b>%s</div>' % (s, "".join(img(src(a), s) for a in SMALL)) for s in (32, 20))
    return (f'<section id="{key}"><h2>{title}</h2><p>{text}</p><div class="big">{big}</div>'
            f'<div class="docks"><div class="wall dark"><div class="dock">{dock}</div></div><div class="wall light"><div class="dock">{dock}</div></div></div>'
            f'<div class="sizes">{sizes}</div></section>')


CSS = """
@font-face{font-family:Readex;src:url(../basic-apps/ReadexPro.ttf);font-weight:200 700}
*{box-sizing:border-box}
body{margin:0;background:#e9eef5;color:#172033;font:400 17px/1.7 Readex,system-ui,sans-serif}
main{max-width:1080px;margin:auto;padding:40px 24px 64px}
h1{font-size:30px;font-weight:600;margin:0;line-height:1.4}
h2{font-size:22px;font-weight:600;margin:0}
p{margin:4px 0 0;max-width:68ch;color:#46526a}
section{margin-top:44px}
.big{display:grid;grid-template-columns:repeat(7,1fr);gap:22px 14px;margin-top:20px}
figure{margin:0;text-align:center}figure img{max-width:100%;height:auto}
figcaption{font-size:15px;color:#46526a;margin-top:4px}
.none{display:inline-block;width:104px;max-width:100%;aspect-ratio:1;border:2px dashed #aab6c9;border-radius:26px}
.docks{display:grid;grid-template-columns:1fr 1fr;gap:16px;margin-top:24px}
.wall{border-radius:16px;background-size:cover;background-position:center;padding:44px 12px 16px;display:flex;justify-content:center}
.dark{background-image:url(../basic-apps/wall-dark.jpg)}.light{background-image:url(../basic-apps/wall-light.jpg)}
.dock{display:flex;flex-wrap:wrap;justify-content:center;gap:7px;padding:8px 10px;border-radius:18px}
.dark .dock{background:#141c26cc}.light .dock{background:#ffffffb8}
.sizes{display:flex;flex-wrap:wrap;gap:14px 40px;align-items:center;margin-top:20px}
.size{display:flex;align-items:center;gap:8px}.size b{font-weight:500;font-size:14px;color:#6a768d;min-width:22px}
@media(max-width:760px){.docks{grid-template-columns:1fr}.big{grid-template-columns:repeat(3,1fr)}}
"""
with open(os.path.join(HERE, "index.html"), "w", encoding="utf-8") as f:
    f.write('<!DOCTYPE html>\n<html lang="ar" dir="rtl"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width">'
            f"<title>أيقونات تطبيقات سفار</title><style>{CSS}</style></head><body><main><h1>أيقونات تطبيقات سفار</h1>"
            "<p>أيقونة سفار الأصلية تبقى كما هي. هذه رسوم مقترحة، ولم يدخل شيء منها النظام بعد.</p>"
            + "".join(section(*s) for s in SETS) + "</main></body></html>\n")
