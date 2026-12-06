"""List / extract a FATX partition image (Chihiro DIMM image after decryption).
usage: python fatx_extract.py <image> [outdir]
"""
import sys, os, struct

img_path = sys.argv[1]
outdir = sys.argv[2] if len(sys.argv) > 2 else None
f = open(img_path, 'rb')
size = os.path.getsize(img_path)
sb = f.read(0x1000)
assert sb[:4] == b'FATX'
spc, root_cluster = struct.unpack_from('<II', sb, 8)
csize = spc * 512
# FAT is sized for the whole DIMM (power of two), not the file; observed 16-bit entries
# shortcut: FAT16 assumed (true for Quest of D's 1GB image), check other Chihiro images if listing is empty
# (a 14MB update image still has the 1GB-sized FAT), so probe sizes until the root dir parses
fat32 = False
for shift in range((size - 1).bit_length(), 33):
    nclusters = (1 << shift) // csize
    fat_bytes = (nclusters * 2 + 4095) & ~4095
    data_start = 0x1000 + fat_bytes
    f.seek(data_start + (root_cluster - 1) * csize); e = f.read(64)
    if 0 < e[0] <= 42 and e[2:2 + e[0]].isascii(): break
else:
    sys.exit("could not locate FATX root directory")
f.seek(0x1000); fat = f.read(fat_bytes)
print(f"cluster={csize:#x} clusters={nclusters} fat{'32' if fat32 else '16'} data@{data_start:#x}")
END = 0xfffffff0 if fat32 else 0xfff0

def chain(c):
    seen = set()
    while 0 < c < END and c not in seen:
        seen.add(c); yield c
        c = struct.unpack_from('<I' if fat32 else '<H', fat, c * (4 if fat32 else 2))[0]

def read(c, n=None):
    out = bytearray()
    for cl in chain(c):
        f.seek(data_start + (cl - 1) * csize); out += f.read(csize)
        if n is not None and len(out) >= n: break
    return bytes(out[:n]) if n is not None else bytes(out)

def walk(c, path):
    d = read(c)
    for i in range(0, len(d), 64):
        nl, attr = d[i], d[i+1]
        if nl in (0x00, 0xff): return
        if nl == 0xe5: continue
        name = d[i+2:i+2+nl].decode('latin1')
        first, fsize = struct.unpack_from('<II', d, i + 44)
        p = f"{path}/{name}"
        if attr & 0x10:
            print(f"{'<dir>':>12} {p}"); walk(first, p)
        else:
            data = read(first, fsize)
            tag = ' XBE' if data[:4] == b'XBEH' else ''
            print(f"{fsize:12d} {p}{tag}")
            if outdir:
                dst = os.path.join(outdir, p.lstrip('/'))
                os.makedirs(os.path.dirname(dst), exist_ok=True)
                open(dst, 'wb').write(data)

walk(root_cluster, '')
