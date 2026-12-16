import os,re,sys
root=sys.argv[1]
def spaces(path, key='formats2'):
    cs=set(); fm=set()
    for l in open(path):
        m=re.match(key+r' (\S+)\((-?\d+)\) (\S+)\((\d+)\)',l)
        if m: fm.add(m.group(1)); cs.add(m.group(3))
    return cs,fm
for v in ['v0','v1','v2','v3']:
    d=os.path.join(root,v)
    for name in ['base','base-no-colorspace-ext','all']:
        p=os.path.join(d,name+'.out')
        if not os.path.exists(p): continue
        cs,fm=spaces(p); cs1,_=spaces(p,'formats1')
        print(v,name,'formats',sorted(fm)); print('   spaces',sorted(cs), '' if cs==cs1 else 'FORMATS1 DIFFERS '+str(sorted(cs1)))
allcs,_=spaces(os.path.join(root,'v3','all.out'))
print('v3 removal experiments (spaces lost vs all):')
for f in sorted(os.listdir(os.path.join(root,'v3'))):
    if f.startswith('all-without') and f.endswith('.out') or f=='nothing.out':
        cs,_=spaces(os.path.join(root,'v3',f))
        lost=allcs-cs; gained=cs-allcs
        print('  ',f[:-4],'lost',sorted(lost), ('gained '+str(sorted(gained))) if gained else '')
