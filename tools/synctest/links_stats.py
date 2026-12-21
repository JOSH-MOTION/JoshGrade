import json, os, sys
rows = []
for d in sys.argv[1:]:
    T = json.load(open(os.path.join(d, "truth.json")))["files"]
    L = json.load(open(os.path.join(d, "links.json")))
    for l in L:
        a, b = os.path.relpath(l["a"], os.path.abspath(d)), os.path.relpath(l["b"], os.path.abspath(d))
        ta, tb = T[a], T[b]
        same = a.split("/")[0] == b.split("/")[0] and "/" in a
        if ta["start"] is None or tb["start"] is None:
            ok = False
        else:
            ok = abs(l["offset"] - (tb["start"] - ta["start"])) < 0.05
        rows.append(dict(ok=ok, same=same, good=l["good"], n=l["checked"], sharp=l["sharp"], ov=l["overlap"], d=d, a=a, b=b, off=l["offset"]))
cross = [r for r in rows if not r["same"]]
print("cross-device links: true", sum(r["ok"] for r in cross), "false", sum(not r["ok"] for r in cross))
import collections
def hist(v):
    c = collections.Counter(min(int(x), 30) for x in v); return " ".join(f"{k}:{c[k]}" for k in sorted(c))
print("true  sharp:", hist(r["sharp"] for r in cross if r["ok"]))
print("false sharp:", hist(r["sharp"] for r in cross if not r["ok"]))
print("false with sharp>=7:")
for r in sorted([r for r in cross if not r["ok"] and r["sharp"] >= 7], key=lambda r: -r["sharp"]):
    print(f"   {r['d']:5} {r['a']:22} {r['b']:22} good {r['good']}/{r['n']} sharp {r['sharp']:.1f} ov {r['ov']:.0f}")
def show(name, f):
    t = sum(1 for r in cross if r["ok"] and f(r)); fl = sum(1 for r in cross if not r["ok"] and f(r))
    print(f"{name:40} true {t:4}  false {fl:3}")
for th in [7, 8, 9, 10, 12]:
    show(f"sharp>={th} good>=2 frac>=.4", lambda r, th=th: r["sharp"] >= th and r["good"] >= 2 and r["good"] / r["n"] >= .4)
show("sharp>=8 good>=3 frac>=.5", lambda r: r["sharp"] >= 8 and r["good"] >= 3 and r["good"] / r["n"] >= .5)
