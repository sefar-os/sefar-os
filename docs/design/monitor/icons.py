"""Draws the System Monitor icon three ways, all with lines: icon-1..3.svg."""
import os
HERE = os.path.dirname(os.path.abspath(__file__))
# Heights (0..1) at even steps: a calm line, then one beat.
PULSE = [(4,36),(17,36),(21,31),(25,36),(28,38.5),(33,13),(38.5,52),(42.5,31),(45.5,36),(60,36)]
def pts(p): return " ".join(f"{x},{y}" for x, y in p)
def curve(ys, x0=4, x1=60):
    n = len(ys) - 1; X = [x0 + (x1-x0)*i/n for i in range(n+1)]
    d = f"M{X[0]:.1f} {ys[0]}"
    for i in range(n):
        m = (X[i]+X[i+1])/2
        d += f"C{m:.1f} {ys[i]} {m:.1f} {ys[i+1]} {X[i+1]:.1f} {ys[i+1]}"
    return d
def grid(col, o):
    return "".join(f'<path d="M{v} 3V61M3 {v}H61" stroke="{col}" stroke-opacity="{o}" stroke-width=".7"/>' for v in (12,22,32,42,52))
def icon(i, top, bottom, rim, inner):
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><defs>
<linearGradient id="m{i}f" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{top}"/><stop offset="1" stop-color="{bottom}"/></linearGradient>
<linearGradient id="m{i}r" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity="{rim}"/><stop offset="1" stop-color="#fff" stop-opacity=".06"/></linearGradient>
<linearGradient id="m{i}a" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#3B82F6"/><stop offset=".55" stop-color="#7DB2FF"/><stop offset="1" stop-color="#5BE3B0"/></linearGradient>
<clipPath id="m{i}c"><rect x="1" y="1" width="62" height="62" rx="14"/></clipPath>
<filter id="m{i}g" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="2.4"/></filter></defs>
<rect width="64" height="64" rx="14.5" fill="url(#m{i}f)"/><g clip-path="url(#m{i}c)" fill="none" stroke-linecap="round" stroke-linejoin="round">{inner}</g>
<rect x=".6" y=".6" width="62.8" height="62.8" rx="14" fill="none" stroke="url(#m{i}r)" stroke-width="1.2"/></svg>'''
# 1: one beat, crossing the whole icon.
one = grid("#9DB4D6", .16) + f'<polyline points="{pts(PULSE)}" stroke="#4C93FF" stroke-width="6" opacity=".55" filter="url(#m1g)"/><polyline points="{pts(PULSE)}" stroke="url(#m1a)" stroke-width="3.8"/>'
# 2: the app's three lines, in its own colours.
L = [("#3BA53A",[50,48,50,44,47,40,44,39]),("#D6569F",[40,39,37,38,33,34,30,31]),("#3B82F6",[34,28,33,15,30,20,25,14])]
two = grid("#9DB4D6", .16)
for c, y in L:
    d = curve(y, 5, 55)
    two += f'<path d="{d}" stroke="{c}" stroke-width="6" opacity=".4" filter="url(#m2g)"/><path d="{d}" stroke="{c}" stroke-width="3.4"/><circle cx="55" cy="{y[-1]}" r="3" fill="#fff"/>'
# 3: the beat on a light face.
three = grid("#40587E", .13) + f'<polyline points="{pts(PULSE)}" stroke="#2F69C4" stroke-width="4.2"/>'
for i, a in enumerate([("#2B384D","#0D131D",.5,one),("#2B384D","#0D131D",.5,two),("#FFFFFF","#D9E1EC",.9,three)], 1):
    open(f"{HERE}/icon-{i}.svg", "w").write(icon(i, *a))
