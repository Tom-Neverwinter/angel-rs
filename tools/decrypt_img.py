"""DES-decrypt a Chihiro Net-DIMM image (e.g. DATA/PRJD.IMG) with a 16KB PIC key, MAME naomigd.cpp style.
usage: python decrypt_img.py <iso> <start_lba> <size> <key.pic> <out>
"""
import sys
import numpy as np
from Crypto.Cipher import DES

iso, lba, size, pic_path, out = sys.argv[1], int(sys.argv[2]), int(sys.argv[3], 0), sys.argv[4], sys.argv[5]
pic = open(pic_path, 'rb').read()
key = sum(pic[0x780 + i*2] << (56 - i*8) for i in range(7)) | pic[0x7a0]
c = DES.new(key.to_bytes(8, 'little'), DES.MODE_ECB)
swap = lambda b: np.frombuffer(b, '<u8').byteswap().tobytes()  # MAME reads blocks as LE u64

with open(iso, 'rb') as f, open(out, 'wb') as o:
    f.seek(lba * 2048)
    left = (size + 7) & ~7
    while left:
        n = min(left, 8 << 20)
        o.write(swap(c.decrypt(swap(f.read(n)))))
        left -= n
    o.truncate(size)
head = open(out, 'rb').read(4)
assert head == b'FATX', head
print("ok", out, size)
