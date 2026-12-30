import struct, base64
def test_font():
    """A font for the browser: ascent 0.8, descent 0.2, each letter half as wide as high, East Asian ones as wide as high, combining marks without width."""
    widths=[500,500,1000,0]  # .notdef, half, full, none
    be=lambda f,*a: struct.pack('>'+f,*a)
    # an empty font would be refused, so .notdef has a small square
    glyph=be('hhhhh',1,0,0,10,10)+be('H',3)+be('H',0)+bytes([1,1,1,1])+be('hhhh',0,10,0,-10)+be('hhhh',0,0,10,0)
    loca=be('IIIII',0,len(glyph),len(glyph),len(glyph),len(glyph))
    groups=[(0x20, 0x2ff, 1), (0x300, 0x36f, 3), (0x2000, 0x27ff, 1), (0x4f00, 0x4fff, 2)]
    # format 13 maps ranges to one glyph; browsers want 12, so each code point has a group
    g=[(c,c,gl) for a,b,gl in groups for c in range(a,b+1)]
    c12=be('HHIII',12,0,16+12*len(g),0,len(g))+b''.join(be('III',*x) for x in g)
    seg=[(0x20,0x7e)]
    ids=b''.join(be('H',1) for _ in range(0x7e-0x20+1))
    f4=be('HHHHHHH',4,16+8*2+len(ids),0,4,4,1,0)+be('HH',0x7e,0xffff)+be('H',0)+be('HH',0x20,0xffff)+be('hh',0,1)+be('HH',4,0)+ids
    cmap=be('HH',0,2)+be('HHI',3,1,20)+be('HHI',3,10,20+len(f4))+f4+c12
    head=be('IIIIHHqqhhhhHHhhh',0x10000,0x10000,0,0x5F0F3CF5,3,1000,0,0,0,0,10,10,0,8,2,1,0)
    hhea=be('IhhhHhhhhhhhhhhhH',0x10000,800,-200,0,1000,0,0,10,1,0,0,0,0,0,0,0,4)
    maxp=be('IHHHHHHHHHHHHHH',0x10000,4,4,1,0,0,2,0,0,0,0,0,0,0,0)
    hmtx=b''.join(be('Hh',w,0) for w in widths)
    os2=be('HhHHHhhhhhhhhhhh',4,500,400,5,0,650,600,0,75,650,600,0,350,50,250,0)+bytes(10)+be('IIII',1,0,0,0)+b'KRAI'+be('HHHhhhHHII',0x40,0x20,0xffff,800,-200,0,800,200,1,0)+be('hhHHH',500,700,0,0x20,1)
    names=[(1,'Test'),(2,'Regular'),(3,'Test'),(4,'Test'),(6,'Test')]
    st=b'';rec=b''
    for i,n in names: e=n.encode('utf-16-be'); rec+=be('HHHHHH',3,1,0x409,i,len(e),len(st)); st+=e
    name=be('HHH',0,len(names),6+len(rec))+rec+st
    post=be('IIhhIIIII',0x30000,0,-100,50,1,0,0,0,0)
    T={'OS/2':os2,'cmap':cmap,'glyf':glyph,'head':head,'hhea':hhea,'hmtx':hmtx,'loca':loca,'maxp':maxp,'name':name,'post':post}
    def cs(b): b+=bytes(-len(b)%4); return sum(struct.unpack('>%dI'%(len(b)//4),b))&0xffffffff
    off=12+16*len(T); d=b'';body=b''
    for k in sorted(T):
        b=T[k]; d+=k.encode()+be('III',cs(b),off+len(body),len(b)); body+=b+bytes(-len(b)%4)
    f=be('IHHHH',0x10000,len(T),128,3,len(T)*16-128)+d+body
    adj=(0xB1B0AFBA-cs(f))&0xffffffff
    i=off
    for k in sorted(T):
        if k=='head': f=f[:i+8]+be('I',adj)+f[i+12:]
        i+=len(T[k])+(-len(T[k])%4)
    return f
