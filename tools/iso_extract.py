"""List/extract a 2048-byte-sector ISO9660 image (recursive). usage: python iso_extract.py <iso> [outdir] [maxsize]"""
import sys, os, struct
iso, out = sys.argv[1], (sys.argv[2] if len(sys.argv) > 2 else None)
maxsize = int(sys.argv[3], 0) if len(sys.argv) > 3 else 1 << 62
f = open(iso, 'rb')
def sec(l, n=1): f.seek(l * 2048); return f.read(2048 * n)
pvd = sec(16); assert pvd[1:6] == b'CD001'
def walk(lba, size, path):
    d = sec(lba, (size + 2047) // 2048); pos = 0
    while pos < len(d):
        if d[pos] == 0: pos = (pos // 2048 + 1) * 2048; continue
        l, = struct.unpack_from('<I', d, pos + 2); s, = struct.unpack_from('<I', d, pos + 10)
        name = d[pos+33:pos+33+d[pos+32]].split(b';')[0].decode('latin1'); flags = d[pos+25]; pos += d[pos]
        if name in ('\0', '\1'): continue
        p = f"{path}/{name}"
        print(f"{'<dir>' if flags & 2 else s:>12} lba={l:<7} {p}")
        if flags & 2: walk(l, s, p)
        elif out and s <= maxsize:
            dst = os.path.join(out, p.lstrip('/')); os.makedirs(os.path.dirname(dst), exist_ok=True)
            open(dst, 'wb').write(sec(l, (s + 2047) // 2048)[:s])
r = pvd[156:190]
walk(struct.unpack_from('<I', r, 2)[0], struct.unpack_from('<I', r, 10)[0], '')
