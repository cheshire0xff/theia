import sys, zlib, struct, numpy as np
from PIL import Image
ref_bin, sdr_in, sdr_out, out_png = sys.argv[1:5]
raw=np.fromfile(ref_bin,dtype=np.uint8); w,h=np.frombuffer(raw[:8].tobytes(),dtype='<u4')
hdr=np.frombuffer(raw[8:].tobytes(),dtype='<f4').reshape(h,w,3).astype(np.float32)  # linear Rec709 nits
def lin(p):
    v=np.asarray(Image.open(p).convert('RGB')).astype(np.float32)/255
    return np.where(v<=0.04045,v/12.92,((v+0.055)/1.055)**2.4)
a=lin(sdr_in); b=lin(sdr_out)
eps=0.004
ratio=(b+eps)/(a+eps)
# where the SDR input was clipped, DLSS can't tell us anything about the highlight: keep original
clipped=a.max(axis=2,keepdims=True)>0.98
ratio=np.where(clipped,1.0,ratio)
out=hdr*ratio
print('ratio median %.3f p1 %.3f p99 %.3f; mean nits in %.1f out %.1f; max in %.0f out %.0f'%(np.median(ratio),np.percentile(ratio,1),np.percentile(ratio,99),hdr@[.2126,.7152,.0722]@np.ones(1) if False else (hdr@np.array([.2126,.7152,.0722])).mean(),(out@np.array([.2126,.7152,.0722])).mean(),hdr.max(),out.max()))
M=np.array([[0.6274,0.3293,0.0433],[0.0691,0.9195,0.0114],[0.0164,0.0880,0.8956]],dtype=np.float32)
r2020=np.clip(out@M.T,0,10000)/10000
m1,m2,c1,c2,c3=0.1593017578125,78.84375,0.8359375,18.8515625,18.6875
p=r2020**m1; pq=((c1+c2*p)/(1+c3*p))**m2
px=np.round(pq*65535).astype('>u2')
rows=np.concatenate([np.zeros((h,1),dtype=np.uint8),px.reshape(h,-1).view(np.uint8)],axis=1)
def chunk(t,d): return struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d)&0xffffffff)
png=b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',w,h,16,2,0,0,0))+chunk(b'cICP',bytes([9,16,0,1]))+chunk(b'IDAT',zlib.compress(rows.tobytes(),6))+chunk(b'IEND',b'')
open(out_png,'wb').write(png); print('wrote',out_png)
