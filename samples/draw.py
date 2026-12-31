"""Three pictures of the Pi desktop, as rootshell could show them.
The desktop itself is 560 x 368 square pixels, each 4 x 4 on the screen; a character is 4 x 8 of them (140 x 46).
Terminals inside windows use a normal, smooth font and keep their own colours."""
import math, sys
import numpy as np
from PIL import Image, ImageDraw, ImageFont, ImageFilter

W, H, P = 560, 368, 4
FONT = ImageFont.truetype("/System/Library/Fonts/Menlo.ttc", 26, index=0)
BOLD = ImageFont.truetype("/System/Library/Fonts/Menlo.ttc", 26, index=1)

# 5 x 7 letters, one byte for each column, lowest bit on top; from the space on
F = bytes.fromhex(
 "0000000000" "00005F0000" "0007000700" "147F147F14" "242A7F2A12" "2313086462" "3649552250" "0005030000"
 "001C224100" "0041221C00" "14083E0814" "08083E0808" "0050300000" "0808080808" "0060600000" "2010080402"
 "3E5149453E" "00427F4000" "4261514946" "2141454B31" "1814127F10" "2745454539" "3C4A494930" "0171090503"
 "3649494936" "064949291E" "0036360000" "0056360000" "0814224100" "1414141414" "0041221408" "0201510906"
 "324979413E" "7E1111117E" "7F49494936" "3E41414122" "7F4141221C" "7F49494941" "7F09090901" "3E4149497A"
 "7F0808087F" "00417F4100" "2040413F01" "7F08142241" "7F40404040" "7F020C027F" "7F0408107F" "3E4141413E"
 "7F09090906" "3E4151215E" "7F09192946" "4649494931" "01017F0101" "3F4040403F" "1F2040201F" "3F4038403F"
 "6314081463" "0708700807" "6151494543" "007F414100" "0204081020" "0041417F00" "0402010204" "4040404040"
 "0001020400" "2054545478" "7F48444438" "3844444420" "384444487F" "3854545418" "087E090102" "18A4A49C78"
 "7F08040478" "00447D4000" "2040443D00" "7F10284400" "00417F4000" "7C04180478" "7C08040478" "3844444438"
 "FC18242418" "18242418FC" "7C08040408" "4854545420" "043F444020" "3C4040207C" "1C2040201C" "3C4030403C"
 "4428102844" "4C9090907C" "4464544C44")
def glyph(c):
    i = (ord(c) - 32) * 5
    return F[i:i+5] if 0 <= i <= len(F) - 5 else F[75:80]

B4 = np.array([[0,8,2,10],[12,4,14,6],[3,11,1,9],[15,7,13,5]]) / 16 + 1/32
BAYER = np.tile(B4, (H // 4 + 1, W // 4 + 1))[:H, :W]

class Pic:
    """Pixels by step of light: 0 ground, 1 quiet, 2 text, 3 brightest, 4 lifted ground, 5 deep."""
    def __init__(s): s.a = np.zeros((H, W), np.uint8); s.late = []
    def rect(s, x, y, w, h, l):
        s.a[max(y,0):max(y+h,0), max(x,0):max(x+w,0)] = l
    def frame(s, x, y, w, h, l, t=1):
        s.rect(x,y,w,t,l); s.rect(x,y+h-t,w,t,l); s.rect(x,y,t,h,l); s.rect(x+w-t,y,t,h,l)
    def box(s, x, y, w, h, fill, edge, cut=(4,2,1,1)):
        """rounded in steps"""
        for j in range(h):
            k = min(j, h-1-j); c = cut[k] if k < len(cut) else 0
            s.rect(x+c, y+j, w-2*c, 1, edge if k == 0 else fill)
            if k: 
                p = max(cut[k-1] - c, 1) if k <= len(cut) else 1
                s.rect(x+c, y+j, p, 1, edge); s.rect(x+w-c-p, y+j, p, 1, edge)
    def text(s, x, y, t, l, k=1):
        for n, c in enumerate(t):
            for i, col in enumerate(glyph(c)):
                for j in range(8):
                    if col >> j & 1: s.rect(x + (n*6+i)*k, y + j*k, k, k, l)
    def art(s, x, y, g, k=1, map=None):
        g = np.kron(g, np.ones((k,k), np.int8)); h, w = g.shape
        part = s.a[y:y+h, x:x+w]; m = g[:part.shape[0], :part.shape[1]]
        v = m if map is None else np.vectorize(lambda q: map.get(q, q))(m)
        part[m >= 0] = v[m >= 0]
    def shade(s, x, y, w, h, l, amount=0.5):
        r = s.a[y:y+h, x:x+w]; r[BAYER[y:y+h, x:x+w] < amount] = l

# Icons: 32 x 32, -1 lets the ground through, 0 dark, 1 to 3 light --------------------------------------------
def G(): return np.full((32,32), -1, np.int8)
def r(g,x,y,w,h,l): g[y:y+h, x:x+w] = l
def f(g,x,y,w,h,l,t=2):
    r(g,x,y,w,t,l); r(g,x,y+h-t,w,t,l); r(g,x,y,t,h,l); r(g,x+w-t,y,t,h,l)
def disc(g,cx,cy,rad,l,inner=-1):
    yy,xx=np.mgrid[:32,:32]; d=np.hypot(xx-cx,yy-cy); g[(d<=rad)&(d>inner)]=l
def files():
    g=G(); r(g,3,6,12,4,2); r(g,3,9,26,18,2); r(g,7,4,18,10,3); r(g,10,7,9,2,0); r(g,10,10,12,2,0)
    r(g,1,13,30,15,2); r(g,1,13,30,2,3); r(g,1,26,30,2,1); r(g,12,18,8,4,0); r(g,13,19,6,2,3); return g
def term():
    g=G(); r(g,1,3,30,22,3); r(g,3,5,26,18,0)
    for i in range(5): r(g,6+i,9+min(i,4-i)*0+i if i<3 else 9+4-i+0,2,2,3)
    g[8:16,5:13]=0
    for i in range(4): r(g,6+i,8+i,2,1,3); r(g,6+i,14-i,2,1,3)
    r(g,14,15,8,2,2); r(g,12,25,8,3,1); r(g,7,28,18,2,2); return g
def edit():
    g=G(); r(g,4,2,20,28,3); r(g,19,2,5,5,1); 
    for j,w in ((8,10),(12,14),(16,9),(20,12),(24,7)): r(g,7,j,w,2,1)
    for i in range(13): r(g,28-i,9+i,3,3,2); 
    r(g,14,22,3,3,0); r(g,28,7,3,3,3); return g
def gauge():
    g=G(); disc(g,16,18,14,2); disc(g,16,18,11,0); g[25:,:]=-1; r(g,3,25,26,3,3)
    for a in (180,225,270,315,360):
        x,y=16+9*math.cos(math.radians(a)),18+9*math.sin(math.radians(a)); r(g,int(x)-1,int(y)-1,2,2,1)
    for i in range(10): r(g,int(16+i*.72)-1,int(19-i)-1+1,2,2,3)
    disc(g,16,20,2.5,3); return g
def web():
    g=G(); yy,xx=np.mgrid[:32,:32]; x=xx-15.5; y=yy-15.5; d=np.hypot(x,y)
    g[d<=14.5]=0; g[(d<=14.5)&(d>12.7)]=3
    for k in (5.5,): g[(np.abs(np.hypot(x/k*14,y)-13.8)<1.3+0.9*(np.abs(y)<11))&(d<13)]=2
    g[(np.abs(x)<1)&(d<13)]=2
    for q in (-7,0,7): g[(np.abs(y-q)<1)&(d<13)]=2
    return g
def gear():
    g=G(); yy,xx=np.mgrid[:32,:32]; x=xx-15.5;y=yy-15.5;d=np.hypot(x,y);a=np.arctan2(y,x)
    g[(d<=11)|((d<=15)&(np.cos(a*8)>0.15))]=3; g[d<=8]=2; g[d<=4.6]=0; return g
def notes():
    g=G(); r(g,5,3,23,27,2); r(g,7,3,21,25,3); r(g,3,3,4,27,1)
    for j in range(5,29,5): r(g,1,j,5,2,3)
    for j,w in ((8,13),(13,15),(18,9)): r(g,10,j,w,2,1)
    for i in range(4): r(g,18+i,22+i-0 if i<2 else 25-i,2,2,1)
    return g
def trash():
    g=G(); r(g,12,2,8,2,2); r(g,5,4,22,3,3); r(g,7,9,18,20,2)
    for x in (10,15,20): r(g,x,11,2,15,0)
    r(g,7,28,18,2,3); return g
ICONS = dict(files=files(),term=term(),edit=edit(),gauge=gauge(),web=web(),notes=notes(),gear=gear(),trash=trash())
NAMES = ["files","term","edit","notes","web","gauge","gear","trash"]

# Terminals: real characters in a smooth font. Lines are lists of (text, colour). -------------------------------
C=dict(t="#d6d9de",d="#7f8792",g="#8fd18a",b="#7fb2f0",y="#e8c778",r="#ee8a83",m="#c9a0ee",c="#78cfd0",w="#ffffff",k="#3b4149")
def spans(s):
    out=[];i=0;col="t"
    for part in s.split("~"):
        if out or i: col,part=part[0],part[1:]
        out.append((part,C[col])); i=1
    return out
CODE=[
"~d  1 ~muse~t std::collections::~yVecDeque~t;","~d  2 ","~d  3 ~d// Every window is its own terminal.","~d  4 ~mpub struct ~yWindow~t {",
"~d  5 ~t    ~bplace~t: ~yRect~t,","~d  6 ~t    ~bshell~t: ~yPty~t,","~d  7 ~t    ~bscreen~t: ~yTerm~t,","~d  8 ~t}","~d  9 ","~d 10 ~mimpl ~yWindow~t {",
"~d 11 ~t    ~mpub fn ~bdrag~t(&~mmut self~t, to: ~yPoint~t) {","~d 12 ~t        self.place.x = to.x.~bmax~t(~r0~t);","~d 13 ~t        self.place.y = to.y.~bmax~t(~r1~t);","~d 14 ~t    }","~d 15 ~t}","~d 16 "]
SHELL=["~gryuzaki@pi~t ~b~/code~t $ git log --oneline -4".replace("~/","\0"),
"~ya41f0c2~t windows stay after a lost line","~y77be913~t drag by the title bar","~y0d2c5aa~t first shell in a window","~y5e19b07~t start",
"~gryuzaki@pi~t ~b\0code~t $ cargo test","~g   Compiling~t desktop v0.1.0","~g    Finished~t in 3.41s","test drag_stays_on_screen ... ~gok","test shell_survives_detach ... ~gok","",
"~gryuzaki@pi~t ~b\0code~t $ "]
def term_text(img, cx, cy, cols, rows, lines, bg, cursor=None, status=None, palette=None):
    """cx, cy, cols, rows in characters"""
    d=ImageDraw.Draw(img); X,Y=cx*16,cy*32
    d.rectangle([X,Y,X+cols*16-1,Y+rows*32-1],fill=bg)
    for j,l in enumerate(lines[:rows]):
        n=0
        for t,c in spans(l):
            t=t.replace("\0","~/")
            if palette: c=palette.get(c,c)
            for ch in t:
                if n<cols: d.text((X+n*16,Y+j*32),ch,font=FONT,fill=c)
                n+=1
        if cursor==j: d.rectangle([X+n*16,Y+j*32+1,X+n*16+14,Y+j*32+30],fill="#d6d9de" if not palette else "#222")
    if status:
        y=Y+(rows-1)*32; d.rectangle([X,y,X+cols*16-1,y+31],fill=C["k"] if not palette else "#c4c6bd")
        d.rectangle([X,y,X+16*8-1,y+31],fill=C["g"]); d.text((X+16,y),"NORMAL",font=BOLD,fill="#16181c")
        d.text((X+16*9,y),status,font=FONT,fill="#d6d9de" if not palette else "#222")

def finish(p, pal, glow=None, scan=1.0, bevel=0.0):
    lut=np.array(pal,np.uint8); a=lut[p.a]
    big=np.kron(a,np.ones((P,P,1),np.uint8)).astype(float)
    if scan<1: big[P-1::P]*=scan
    if glow is not None:
        w=np.array([0,.12,.4,.8,0,0])[p.a]; s=Image.fromarray((np.kron(w,np.ones((P,P)))*255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(7))
        big+= (np.asarray(s)[...,None]/255)*np.array(glow)*0.55
    return Image.fromarray(np.clip(big,0,255).astype(np.uint8))

def globe(p,cx,cy,a,b,word,l=(1,2,3),band=.3,dots=True):
    def ell(rx,ry,lv,step=1):
        n=int(7*max(rx,ry))
        for i in range(n):
            t=2*math.pi*i/n; x,y=cx+rx*math.cos(t),cy+ry*math.sin(t)
            if abs(y-cy)>b*band or rx==a: p.rect(int(round(x)),int(round(y)),1,1,lv)
    ell(a,b,l[1])
    for k in (.3,.64): ell(a*k,b,l[0])
    y=int(b*band); hw=int(a*math.sqrt(1-band**2))
    for q in (-y,y): p.rect(cx-hw,cy+q,2*hw,1,l[1])
    k=max(1,int(1.2*y/7)); w=(len(word)*6-1)*k; p.text(cx-w//2,cy-7*k//2,word,l[2],k)

def meter(p,x,y,w,v,n=14):
    for i in range(n): p.rect(x+i*(w//n),y,w//n-1,6,(3 if i<v*n-1 else 2) if i<v*n else 1)

# A: the picture tube -------------------------------------------------------------------------------------------
def tube():
    p=Pic(); globe(p,120,254,92,38,"HELLO",l=(1,2,3),band=.34)
    p.rect(0,0,W,16,4); disc_=[(4,5),(3,7),(4,9)]
    p.rect(8,5,6,6,3)
    for i,(t,x) in enumerate((("PI",20),("FILE",44),("EDIT",80),("VIEW",116),("WINDOW",152),("HELP",200))): p.text(x,5,t,3 if i==0 else 2)
    for i in range(6): p.rect(244+i*5,7,2,3,3 if i==2 else 1)
    p.text(438,5,"41 C",2); p.text(478,5,"1 JAN  02:41",3)
    def win(x,y,w,h,title,on):
        p.box(x,y,w,h,0,2 if on else 1)
        p.box(x+4,y+4,w-8,9,2 if on else 4,2 if on else 4,(1,))
        for i in range(3): p.rect(x+8+i*9,y+6,5,5,0 if on else 1); 
        if on:
            for i in range(3): p.rect(x+10+i*9,y+8,1,1,2) if i else None
        n=len(title)*6; p.text(x+(w-n)//2,y+5,title,0 if on else 2)
    # characters: windows sit on the 4 x 8 grid
    win(20,32,292,176,"EDITOR",False)
    win(376,32,164,136,"THIS MACHINE",False)
    x=388
    for i,(n,v,t) in enumerate((("CPU",.12,"12%"),("MEMORY",.31,"2.5 OF 8 GB"),("DISK",.58,"58%"))):
        y=54+i*24; p.text(x,y,n,2); p.text(540-12-len(t)*6,y,t,3); meter(p,x,y+10,140,v)
    p.rect(x,127,140,1,1); p.text(x,134,"FAN QUIET",2)
    win(228,144,312,136,"SHELL",True)
    dock(p,2,0,1)
    im=finish(p,[(5,18,12),(30,112,60),(96,224,134),(214,255,226),(12,48,28),(18,80,44)],glow=(20,235,80),scan=.78)
    # the window behind is cut off by the one in front
    term_text(im,6,6,71,19,CODE,"#0d1013",status="window.rs            11:20")
    shot=finish(p,[(5,18,12),(30,112,60),(96,224,134),(214,255,226),(12,48,28),(18,80,44)],glow=(20,235,80),scan=.78)
    box=(228*P,144*P,540*P,280*P); im.paste(shot.crop(box),box[:2])
    term_text(im,59,20,74,14,SHELL,"#0d1013",cursor=11)
    return im

def dock(p,on,fill,edge,y0=300,labels=True,pick=1,cap=None):
    n=len(NAMES); step=42; w=n*step+14; x=(W-w)//2
    p.box(x,y0,w,48 if not labels else 52,fill,edge,(6,4,3,2,1,1))
    for i,k in enumerate(NAMES):
        ix=x+12+i*step
        if i==n-1: p.rect(ix-6,y0+8,1,34,edge)
        p.art(ix,y0+7,ICONS[k])
        if k in("term","edit","gauge"): p.rect(ix+14,y0+43,4,2,3)
    if cap:
        ix=x+12+pick*step+16; w2=len(cap)*6+9; p.box(ix-w2//2,y0-17,w2,13,3,3,(2,1)); p.text(ix-w2//2+5,y0-14,cap,0)

# B: paper ------------------------------------------------------------------------------------------------------
def paper():
    p=Pic(); p.a[:]=0
    # steps: 0 paper, 3 ink, 1 light grey, 2 mid grey
    p.shade(0,0,W,H,3,.5); 
    chk=(np.indices((H,W)).sum(0)%2)==0; p.a[:]=np.where(chk,1,2)
    p.rect(0,0,W,16,0); p.rect(0,16,W,1,3)
    p.rect(8,4,8,8,3); p.rect(10,6,4,4,0)
    for t,x in (("File",26),("Edit",60),("View",94),("Window",128),("Help",174)): p.text(x,4,t,3)
    p.rect(122,0,46,16,3); p.text(128,4,"Window",0)
    p.text(480,4,"1 Jan  02:41",3); p.text(420,4,"41 C",3)
    def win(x,y,w,h,title,on):
        p.rect(x+3,y+3,w,h,3); p.rect(x,y,w,h,0); p.frame(x,y,w,h,3); p.rect(x,y+15,w,1,3)
        if on:
            for j in range(3,14,2): p.rect(x+3,y+j,w-6,1,3)
            for i in range(3): p.rect(x+7+i*13,y+2,11,12,0); p.frame(x+8+i*13,y+3,9,9,3)
            p.rect(x+11,y+6,3,3,3); p.rect(x+23,y+9,5,1,3); p.frame(x+36,y+5,5,5,3)
        n=len(title)*6; p.rect(x+(w-n)//2-6,y+2,n+11,12,0); p.text(x+(w-n)//2,y+4,title,3 if on else 2)
    win(20,108,252,152,"Files",False)
    p.text(30,128,"6 things",2); p.text(186,128,"58% full",2); p.rect(20,139,252,1,3)
    for i,(k,t) in enumerate((("files","code"),("files","photos"),("notes","diary"),("edit","todo.md"),("web","links"),("files","music"))):
        cx=62+(i%3)*84; cy=148+(i//3)*54; 
        p.art(cx-16,cy,ICONS[k],1,{3:0,2:1,1:2,0:3}); outline(p,cx-16,cy,ICONS[k]); 
        if i==0: p.rect(cx-len(t)*3-3,cy+34,len(t)*6+5,11,3)
        p.text(cx-len(t)*3,cy+36,t,0 if i==0 else 3)
    win(252,48,288,232,"Shell",True)
    # the open menu
    p.rect(125,19,120,78,3); p.rect(122,16,120,78,0); p.frame(122,16,120,78,3)
    for i,(t,k) in enumerate((("New shell","N"),("Side by side","S"),("Full screen","F"),("Next window","TAB"),("Close","W"))):
        y=21+i*14
        if i==1: p.rect(123,y-3,118,14,3)
        p.text(130,y,t,0 if i==1 else 3); p.text(236-len(k)*6,y,k,0 if i==1 else 2)
    n=len(NAMES); step=42; w=n*step+14; x=(W-w)//2
    p.rect(x+3,303,w,48,3); p.rect(x,300,w,48,0); p.frame(x,300,w,48,3)
    for i,k in enumerate(NAMES):
        ix=x+12+i*step; 
        if i==n-1: p.rect(ix-6,300,1,48,3)
        if i==1: p.rect(ix-3,303,38,42,3)
        p.art(ix,306,ICONS[k],1,{3:0,2:1,1:2,0:3}); 
        if i!=1: outline(p,ix,306,ICONS[k])
        if k in("term","edit"): p.rect(ix+14,341,4,2,0 if i==1 else 3)
    im=finish(p,[(236,237,230),(190,192,184),(128,131,125),(24,25,24),(0,0,0),(0,0,0)])
    dark={C["t"]:"#22252a",C["d"]:"#7d817c",C["g"]:"#23702f",C["b"]:"#1f55a8",C["y"]:"#8a5a00",C["m"]:"#7a359e",C["r"]:"#b02a22"}
    im2=im.copy(); term_text(im2,64,8,70,26,SHELL+["","","",""],"#f4f4ee",cursor=11,palette=dark)
    menu=im.crop((122*P,16*P,245*P,97*P)); im2.paste(menu,(122*P,16*P)); 
    return im2
def outline(p,x,y,g):
    m=np.pad(g>=0,1); e=np.zeros_like(m)
    for dy,dx in ((0,1),(1,0),(0,-1),(-1,0)): e|=np.roll(m,(dy,dx),(0,1))
    e&=~m; ys,xs=np.nonzero(e)
    for j,i in zip(ys,xs): p.rect(x+i-1,y+j-1,1,1,3)

# C: night ------------------------------------------------------------------------------------------------------
def night():
    p=Pic(); yy,xx=np.mgrid[:H,:W]
    sky=np.clip((yy/250)**2.2*.95,0,1); p.a[(BAYER<sky)]=5
    sky2=np.clip((yy-150)/110,0,.75); p.a[(BAYER<sky2)&(yy<260)]=1
    rng=np.random.default_rng(4)
    for x,y in zip(rng.integers(0,W,90),rng.integers(18,150,90)): p.rect(x,y,1,1,[1,2,3][(x+y)%3])
    d=np.hypot(xx-496,yy-62); p.a[d<=28]=3; 
    for cx,cy,q in ((486,54,6),(506,72,8),(502,46,3),(484,74,3)): p.a[np.hypot(xx-cx,yy-cy)<=q]=2
    def ridge(base,amp,seed,l,hl):
        rg=np.random.default_rng(seed); ph=rg.uniform(0,6,6); x=np.arange(W)
        h=sum(np.abs(((x/(170/(k+1))+ph[k])%2)-1)*amp/(k+1.3) for k in range(5)); top=(base-h).astype(int)
        for i in range(W): p.a[top[i]:,i]=l; p.a[top[i]:top[i]+1,i]=hl
        for i in range(W-1):
            if top[i+1]>top[i]: p.a[top[i]:top[i]+int(4+amp*.25),i][BAYER[top[i]:top[i]+int(4+amp*.25),i]<.5]=hl
    ridge(268,60,3,5,2); ridge(300,42,8,4,1)
    p.a[304:,:]=np.where(BAYER[304:,:]<.18,5,0)
    for y in range(306,H,5): 
        w=int(12+ (y-306)*.7); 
        p.rect(496-w+(y*7%9),y,w*2-(y*5%14),1,2 if y%2 else 1)
    p.rect(0,0,W,15,0); 
    p.a[3:12,8:17][np.hypot(*(np.mgrid[:9,:9]-4))<=4.2]=3; p.a[2:10,11:18][np.hypot(*(np.mgrid[:8,:7]-3))<=3.4]=0
    p.text(24,4,"Shell",3)
    for t,x in (("File",62),("Edit",94),("View",126),("Window",158),("Help",202)): p.text(x,4,t,2)
    p.text(480,4,"1 Jan  02:41",3); p.text(436,4,"41 C",2)
    def win(x,y,w,h,title,on):
        p.shade(x+4,y+4,w+2,h+2,0,.6)
        p.box(x,y,w,h,0,2 if on else 1,(5,3,2,1,1))
        for j in range(1,14): 
            c=(5,3,2,1,1)[j] if j<5 else 0; p.rect(x+c+1+(1 if j<4 else 0),y+j,w-2*c-2-(2 if j<4 else 0),1,5 if on else 4)
        for i in range(3):
            q=x+9+i*11; l=(3,2,1)[i] if on else 1
            p.rect(q+1,y+4,5,7,l); p.rect(q,y+5,7,5,l)
        n=len(title)*6; p.text(x+(w-n)//2,y+4,title,3 if on else 2)
    win(20,24,300,208,"window.rs",False); win(228,136,312,144,"Shell",False)
    pal=[(12,11,26),(92,82,176),(158,146,244),(238,234,255),(26,23,56),(50,43,112)]
    # search
    q=Pic(); q.a[:]=p.a; p2=q; sx,sy,sw,sh=132,64,296,132
    p2.shade(sx+5,sy+5,sw+2,sh+2,0,.7); p2.box(sx,sy,sw,sh,4,3,(6,4,3,2,1,1))
    p2.art(sx+12,sy+8,lens()); p2.text(sx+32,sy+9,"se",3,2); p2.rect(sx+58,sy+9,9,14,2)
    p2.rect(sx+1,sy+30,sw-2,1,1)
    for i,(t,s) in enumerate((("Settings","colors, keys, sound"),("Services","14 running"),("search.rs","in code/src"))):
        y=sy+36+i*30
        if i==0: p2.box(sx+8,y,176,26,2,2,(3,2,1)); 
        p2.text(sx+16,y+4,t,0 if i==0 else 3); p2.text(sx+16,y+15,s,0 if i==0 else 2)
    p2.rect(sx+192,sy+38,1,84,1); p2.art(sx+212,sy+46,ICONS["gear"],2)
    dock(p,0,4,2,labels=False,pick=6,cap="Settings"); dock(p2,0,4,2,labels=False,pick=6,cap="Settings")
    im=finish(p,pal); term_text(im,6,5,73,23,CODE,"#101116",status="window.rs            11:20")
    clean=finish(p,pal); b=(228*P,136*P,540*P,280*P); im.paste(clean.crop(b),b[:2])
    term_text(im,59,19,74,15,SHELL,"#101116",cursor=11)
    top=finish(p2,pal); b=(sx*P,sy*P,(sx+sw)*P,(sy+sh)*P)
    mask=np.ones((sh,sw),bool)
    for j,c in enumerate((6,4,3,2,1,1)):
        for y in (j,sh-1-j): mask[y,:c]=False; mask[y,sw-c:]=False
    im.paste(top.crop(b),b[:2],Image.fromarray((np.kron(mask,np.ones((P,P)))*255).astype(np.uint8)))
    return im
def lens():
    g=np.full((16,16),-1,np.int8); yy,xx=np.mgrid[:16,:16]; d=np.hypot(xx-6,yy-6); g[(d<=6)&(d>4)]=3
    for i in range(5): g[10+i:12+i,10+i:12+i]=3
    return g

if __name__=="__main__":
    for n,fn in (("a-tube",tube),("b-paper",paper),("c-night",night)):
        if len(sys.argv)<2 or sys.argv[1]==n[0]: fn().save(f"samples/{n}.png")
