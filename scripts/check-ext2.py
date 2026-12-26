#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Check a Sefar data volume (ext2) inside a disk image, from outside the
system: marked clean, no block used twice or marked free while in use, free
counts exact, and every file /users/*/fN made of whole copies of SOURCE.

Usage: check-ext2.py IMAGE SOURCE
"""
import struct,sys,hashlib
f=open(sys.argv[1],'rb'); want=open(sys.argv[2],'rb').read()
f.seek(1024); e=f.read(128*8); base=None
for i in range(8):
    a,=struct.unpack_from('<Q',e,i*128+32)
    if not a: continue
    f.seek(a*512+1024); s=f.read(1024)
    if struct.unpack_from('<H',s,56)[0]==0xef53: base=a*512; sb=s
u=lambda o:struct.unpack_from('<I',sb,o)[0]; h=lambda o:struct.unpack_from('<H',sb,o)[0]
bs=1024<<u(24); print('state',h(58),'total MiB',u(4)*bs>>20,'used MiB',(u(4)-u(12))*bs>>20,'free',u(12))
def blk(n,c=1): f.seek(base+n*bs); return f.read(bs*c)
bpg,ipg,isz,fd=u(32),u(40),h(88),u(20); groups=-(-(u(4)-fd)//bpg)
gdt=blk(fd+1,-(-groups*32//bs)); used=set()
def inode(n):
    g,i=divmod(n-1,ipg); t=struct.unpack_from('<I',gdt,g*32+8)[0]; o=i*isz; return blk(t+o//bs)[o%bs:o%bs+isz]
def blocks(n,meta=False):
    p=struct.unpack_from('<15I',n,40); out=[]
    def walk(b,d):
        if not b: return
        assert b not in used,('block used twice',b); used.add(b)
        if d==0: out.append(b); return
        for x in struct.unpack(f'<{bs//4}I',blk(b)): walk(x,d-1)
    for b in p[:12]: walk(b,0)
    for d in (1,2,3): walk(p[11+d],d)
    return out
def ls(ino):
    r={}
    for b in blocks(inode(ino)):
        d=blk(b); o=0
        while o<bs:
            n,l,k=struct.unpack_from('<IHB',d,o)
            if n: r[d[o+8:o+8+k].decode()]=n
            o+=l
    return r
def tree(ino,path):
    for name,n in ls(ino).items():
        if name in('.','..'): continue
        i=inode(n); m=struct.unpack_from('<H',i)[0]>>12
        if m==4: tree(n,path+'/'+name)
        elif m==8:
            bl=blocks(i); size=struct.unpack_from('<I',i,4)[0]|struct.unpack_from('<I',i,108)[0]<<32
            if name[0]=='f' and name[1:].isdigit():
                ok=size%len(want)==0; left=size; H=hashlib.sha256(); W=hashlib.sha256(); k=0
                while k<len(bl):
                    c=1
                    while k+c<len(bl) and c<256 and bl[k+c]==bl[k]+c: c+=1
                    x=blk(bl[k],c)[:left]; left-=len(x); H.update(x); k+=c
                for _ in range(size//len(want)): W.update(want)
                ok=ok and left==0 and H.digest()==W.digest()
                print(path+'/'+name,size>>20,'MiB content','as written' if ok else 'DIFFERENT'); ok or bad.append(name)
bad=[]
tree(2,'')
wrong=0
for g in range(groups):
    m=blk(struct.unpack_from('<I',gdt,g*32)[0]); c=min(bpg,u(4)-fd-g*bpg); fr=sum(not m[i//8]>>(i%8)&1 for i in range(c))
    wrong+=fr!=struct.unpack_from('<H',gdt,g*32+12)[0]
maps=[blk(struct.unpack_from('<I',gdt,g*32)[0]) for g in range(groups)]
lost=sum(1 for b in used if not maps[(b-fd)//bpg][(b-fd)%bpg//8]>>((b-fd)%bpg%8)&1)
print('groups with a wrong free count',wrong,'; blocks in use but marked free',lost)
sys.exit(bool(bad or wrong or lost or not h(58)&1))
