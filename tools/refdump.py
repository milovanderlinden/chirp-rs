import sys, json
sys.path.insert(0, sys.argv[1])
from chirp.drivers import baofeng_wp970i as w
cls = getattr(w, sys.argv[2])
r = cls(sys.argv[3])
out = []
for n in range(128):
    m = r.get_memory(n)
    if m.empty:
        continue
    out.append(dict(number=n, freq=m.freq, duplex=m.duplex, offset=m.offset, name=m.name,
        tmode=m.tmode, rtone=m.rtone, ctone=m.ctone, dtcs=m.dtcs, rx_dtcs=m.rx_dtcs,
        dtcs_polarity=m.dtcs_polarity, cross_mode=m.cross_mode, skip=m.skip,
        power=str(m.power), mode=m.mode))
print(json.dumps(out, indent=1))
