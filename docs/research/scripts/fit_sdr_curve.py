import io, sys, numpy as np
from PIL import Image, ImageCms
import os  # WORK: folder holding jxrdump/ref.bin (from jxr_dump_wic.ps1) and grid/*.png; TEST: folder with the pairs
S=os.environ.get('WORK','.'); D=os.environ.get('TEST','.')
raw=np.fromfile(S+'/jxrdump/ref.bin',dtype=np.uint8)
w,h=np.frombuffer(raw[:8].tobytes(),dtype='<u4')
ref=np.frombuffer(raw[8:].tobytes(),dtype='<f4').reshape(h,w,3)  # linear Rec709 nits
Yref=ref@np.array([.2126,.7152,.0722],dtype=np.float32)

def srgb_lin(v):
    v=v/255.0; return np.where(v<=0.04045,v/12.92,((v+0.055)/1.055)**2.4)

def load_as_srgb_linear(path):
    im=Image.open(path).convert('RGB')
    if 'icc_profile' in im.info:
        src=ImageCms.ImageCmsProfile(io.BytesIO(im.info['icc_profile']))
        im=ImageCms.profileToProfile(im,src,ImageCms.createProfile('sRGB'),renderingIntent=1,outputMode='RGB')
    return srgb_lin(np.asarray(im).astype(np.float32))

if sys.argv[1]=='curve':
    z=load_as_srgb_linear(D+'/11 zonerama SDR from jxr_to_avif.jpg')
    Yz=z@np.array([.2126,.7152,.0722],dtype=np.float32)
    # also profile TRC check
    im=Image.open(D+'/11 zonerama SDR from jxr_to_avif.jpg')
    print('profile:',ImageCms.getProfileDescription(ImageCms.ImageCmsProfile(io.BytesIO(im.info['icc_profile']))))
    edges=np.geomspace(0.05,900,40)
    idx=np.digitize(Yref.ravel(),edges)
    yz=Yz.ravel(); yr=Yref.ravel()
    print(' src nits  -> zonerama rel.lum (1=white)   ratio (lum/srcnits*100)  n')
    for i in range(1,len(edges)):
        m=idx==i
        if m.sum()<200: continue
        med=np.median(yz[m]); c=np.sqrt(edges[i-1]*edges[i])
        print(f'{c:9.2f} -> {med:7.4f}   {med/c*100:8.4f}   {m.sum()}')
    # saturation check: chroma in linear sRGB
    mask=(Yref>5)&(Yref<150)
    def sat(a,Y): return (a.max(axis=2)-a.min(axis=2))[mask]/np.maximum(Y[mask],1e-6)
    print('median saturation src',np.median(sat(ref,Yref)),'zonerama',np.median(sat(z,Yz)))

if sys.argv[1]=='grid':
    import glob, os
    def to_srgb_codes(path):
        im=Image.open(path).convert('RGB')
        if 'icc_profile' in im.info:
            src=ImageCms.ImageCmsProfile(io.BytesIO(im.info['icc_profile']))
            im=ImageCms.profileToProfile(im,src,ImageCms.createProfile('sRGB'),renderingIntent=1,outputMode='RGB')
        return np.asarray(im).astype(np.float32)
    z=to_srgb_codes(D+'/11 zonerama SDR from jxr_to_avif.jpg')
    zl=z@np.array([.2126,.7152,.0722],dtype=np.float32)
    rows=[]
    for p in sorted(glob.glob(S+'/grid/*.png'))+[D+'/07 SDR jpeg white80 default.jpg',D+'/08 SDR jpeg white203.jpg']:
        a=to_srgb_codes(p)
        d=np.abs(a-z)
        rows.append((d.mean(), np.abs(a@np.array([.2126,.7152,.0722],dtype=np.float32)-zl).mean(), (a-z).mean(), os.path.basename(p).split('24_')[-1] if '24_' in p else os.path.basename(p)))
    for r in sorted(rows): print(f'mean|d| {r[0]:5.2f}  luma|d| {r[1]:5.2f}  bias {r[2]:+6.2f}  {r[3]}')

if sys.argv[1]=='match':
    def to_srgb_codes(path):
        im=Image.open(path).convert('RGB')
        src=ImageCms.ImageCmsProfile(io.BytesIO(im.info['icc_profile']))
        im=ImageCms.profileToProfile(im,src,ImageCms.createProfile('sRGB'),renderingIntent=1,outputMode='RGB')
        return np.asarray(im).astype(np.float32)
    z=to_srgb_codes(D+'/11 zonerama SDR from jxr_to_avif.jpg')
    zlin=srgb_lin(z); Yz=zlin@np.array([.2126,.7152,.0722],dtype=np.float32)
    # fit LUT: source nits -> output relative luminance
    edges=np.geomspace(0.01,1000,300); c=np.sqrt(edges[:-1]*edges[1:])
    idx=np.digitize(Yref.ravel(),edges)-1
    med=np.full(len(c),np.nan)
    yr=Yz.ravel()
    for i in range(len(c)):
        m=idx==i
        if m.sum()>50: med[i]=np.median(yr[m])
    ok=~np.isnan(med); xs=np.concatenate([[0],c[ok]]); ys=np.maximum.accumulate(np.concatenate([[0],med[ok]]))
    f=lambda n: np.interp(n,xs,ys)
    M709to2020=np.array([[0.6274,0.3293,0.0433],[0.0691,0.9195,0.0114],[0.0164,0.0880,0.8956]],dtype=np.float32)
    M2020to709=np.linalg.inv(M709to2020).astype(np.float32)
    def enc(lin): 
        lin=np.clip(lin,0,1); return np.where(lin<=0.0031308,lin*12.92,1.055*lin**(1/2.4)-0.055)*255
    variants={}
    r=f(Yref)/np.maximum(Yref,1e-6); variants['luminance ratio (709)']=ref*r[...,None]
    r2020=ref@M709to2020.T
    variants['per-channel (2020)']=f(np.maximum(r2020,0))@M2020to709.T
    variants['per-channel (709)']=f(np.maximum(ref,0))
    mx=r2020.max(axis=2); variants['maxRGB ratio (2020)']=(r2020*(f(mx)/np.maximum(mx,1e-6))[...,None])@M2020to709.T
    best=None
    for k,v in variants.items():
        codes=enc(v); d=np.abs(codes-z).mean(); b=(codes-z).mean()
        print(f'{k:24s} mean|d| {d:5.2f} bias {b:+5.2f}')
        if best is None or d<best[0]: best=(d,k,codes)
    print('best:',best[1])
    Image.fromarray(np.round(best[2]).astype(np.uint8)).save(D+'/12 matched to zonerama (fitted curve).jpg',quality=95,icc_profile=ImageCms.ImageCmsProfile(ImageCms.createProfile('sRGB')).tobytes())
    np.savetxt(S+'/zonerama_curve.txt',np.stack([xs,ys],1),fmt='%.5f',header='source_nits output_relative_luminance')
    for n in [1,10,50,100,203,400,881]: print(f'  {n:4d} nits -> {f(n):.3f}')
