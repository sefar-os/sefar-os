"""The new side icons, by the recipe of ../color-icons (the old ones are used as they are): python3 -I icons.py"""
import os
os.chdir(os.path.dirname(os.path.abspath(__file__)))
S = 'stroke="#fff" fill="none" stroke-linecap="round" stroke-linejoin="round"'
def p(d, w=4.8): return f'<path {S} d="{d}" stroke-width="{w}"/>'
I = {
 "network": ("#4FD6F7", "#0A8FC4", p("M14 27.500a26 26 0 0 1 36 0M20.500 35a16.500 16.500 0 0 1 23 0") + '<circle cx="32" cy="44.500" r="4.200" fill="#fff"/>'),
 "notifications": ("#FF9C8A", "#E0402F", '<path fill="#fff" d="M32 13.500c-7.800 0-12.500 5.600-12.500 13v7.300l-3.700 6.200c-.8 1.400.1 3 1.700 3h29c1.600 0 2.500-1.600 1.700-3l-3.700-6.200v-7.300c0-7.400-4.700-13-12.500-13z"/>' + p("M27.500 48.500a5 5 0 0 0 9 0", 4)),
 "accessibility": ("#CFA585", "#8A5A3A", p("M12.500 45L22.500 18.500 32.500 45M16 36.500h13") + p("M36.500 45L43.500 27.500 50.500 45M39 39.500h9", 4.2)),
 "keyboard": ("#A9B8CE", "#5A6A84", f'<rect {S} x="11.500" y="19" width="41" height="26" rx="5" stroke-width="4.600"/>' + p("M20 28h.01M28 28h.01M36 28h.01M44 28h.01M24 36.500h16", 4.8)),
 "mouse": ("#F7A8DA", "#C83C93", f'<rect {S} x="20.500" y="12.500" width="23" height="39" rx="11.500" stroke-width="4.800"/>' + p("M32 21.500v6.500")),
 "power": ("#BFE562", "#649C16", '<path fill="#fff" stroke="#fff" stroke-width="2.500" stroke-linejoin="round" d="M35.500 13L18.500 35.500h11.500L27.500 51 45.500 27.500H33.500z"/>'),
 "time": ("#66758F", "#1D2736", f'<circle {S} cx="32" cy="32" r="17" stroke-width="4.600"/>' + p("M32 21.500V32l7 5")),
 "apps": ("#8AA4FF", "#3C50DB", "".join(f'<rect x="{x}" y="{y}" width="14.500" height="14.500" rx="4.200" fill="#fff"/>' for x, y in ((15.5, 15.5), (34, 15.5), (15.5, 34))) + p("M41.250 35v12.500M35 41.250h12.500", 4.4)),
 "storage": ("#6FB9C6", "#1F6474", f'<rect {S} x="12.500" y="17" width="39" height="30" rx="6" stroke-width="4.600"/>' + p("M13 34.500h38", 4) + '<circle cx="43" cy="41" r="2.300" fill="#fff"/>'),
 "update": ("#7CC4FF", "#5656E4", p("M47 28.500A15.800 15.800 0 1 0 47.500 36") + p("M48.500 18v11h-11")),
}
D = '<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"><defs><linearGradient id="g-{n}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient><linearGradient id="sheen" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".26"/><stop offset=".5" stop-color="#fff" stop-opacity="0"/></linearGradient><filter id="gs" x="-20%" y="-20%" width="140%" height="140%"><feDropShadow dx="0" dy="1.2" stdDeviation="1" flood-color="#000" flood-opacity=".18"/></filter></defs><rect width="64" height="64" rx="14.5" fill="url(#g-{n})"/><rect width="64" height="64" rx="14.5" fill="url(#sheen)"/><rect x=".9" y=".9" width="62.2" height="62.2" rx="13.7" fill="none" stroke="#fff" stroke-opacity=".20" stroke-width="1.6"/><g filter="url(#gs)">{g}</g></svg>'
for n, (a, b, g) in I.items():
    open(f"icons/{n}.svg", "w").write(D.format(n=n, a=a, b=b, g=g))
print(len(I), "icons")
