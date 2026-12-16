import sys
def rd(p):
    b=open(p,'rb').read(); parts=b.split(b'\n',3); w,h=map(int,parts[1].split()); return w,h,parts[3]
w1,h1,a=rd(sys.argv[1]); w2,h2,b=rd(sys.argv[2])
print("sizes",(w1,h1),(w2,h2))
if (w1,h1)!=(w2,h2): sys.exit(1)
d=[abs(x-y) for x,y in zip(a,b)]; n=sum(1 for x in d if x); print("max diff",max(d),"nonzero",n,"of",len(d))
