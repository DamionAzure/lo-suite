import json,sys
from PIL import Image, ImageDraw, ImageFont
d=json.load(open(sys.argv[1])); W,H=int(d['w']),int(d['h'])
c=lambda v:tuple(int(max(0,min(1,x))*255) for x in v[:3])
bg=c(d['bg']); im=Image.new('RGB',(W,H),bg); dr=ImageDraw.Draw(im,'RGBA')
R='assets/CascadiaMono-Regular.ttf'; B='assets/Fairfax.ttf'
cache={}
def font(b,px):
    k=(b,px); 
    if k not in cache: cache[k]=ImageFont.truetype(B if b else R,px*(1.0 if b else 0.8605))
    return cache[k]
import os
RES=os.environ.get('WEBLO_RES','.')
for cmd in d['cmds']:
    if cmd[0]=='i':
        x,y,w,h=cmd[1]
        try:
            pic=Image.open(os.path.join(RES,cmd[2].split('?')[0].lstrip('./'))).convert('RGBA').resize((max(1,int(w)),max(1,int(h))))
            im.paste(pic,(int(x),int(y)),pic)
        except Exception as e: print('image',cmd[2],e)
    elif cmd[0]=='r':
        x,y,w,h=cmd[1]; col=cmd[2]; dr.rectangle([x,y,x+w,y+h],fill=tuple(int(max(0,min(1,v))*255) for v in col[:3])+(int(col[3]*255),))
    else:
        _,x,y,t,px,b,col=cmd; dr.text((x,y),t,font=font(b,px),fill=tuple(int(max(0,min(1,v))*255) for v in col[:3])+(int(col[3]*255),))
im.save(sys.argv[2])
