# Lists names, types and defaults of the public API by asking the running program.
import bpy, json, sys
out={'structs':{}, 'ops':{}}
def prop(p):
    d={'t':p.type}
    try:
        if p.type in('INT','FLOAT','BOOLEAN'):
            d['d']=list(p.default_array) if p.is_array else p.default
        elif p.type=='STRING': d['d']=p.default
        elif p.type=='ENUM':
            d['d']=sorted(p.default_flag) if p.is_enum_flag else p.default
            d['e']=[i.identifier for i in p.enum_items]
        elif p.type in('POINTER','COLLECTION'): d['s']=p.fixed_type.identifier
        if p.type=='FLOAT' and p.subtype!='NONE': d['u']=p.subtype
    except Exception as e: d['x']=str(e)
    if p.is_readonly: d['r']=1
    return d
for n in dir(bpy.types):
    t=getattr(bpy.types,n,None)
    r=getattr(t,'bl_rna',None)
    if r is None: continue
    b=r.base.identifier if r.base else None
    base=set(r.base.properties.keys()) if r.base else set()
    out['structs'][n]={'base':b,'p':{p.identifier:prop(p) for p in r.properties if p.identifier!='rna_type' and p.identifier not in base},
      'f':{f.identifier:[(q.identifier,int(q.is_output)) for q in f.parameters] for f in r.functions}}
for m in dir(bpy.ops):
    if m.startswith('_'): continue
    mod=getattr(bpy.ops,m)
    for o in dir(mod):
        try: r=getattr(mod,o).get_rna_type()
        except Exception as e: continue
        out['ops'][m+'.'+o]={p.identifier:prop(p) for p in r.properties if p.identifier!='rna_type'}
json.dump(out,open(sys.argv[-1],'w'),separators=(',',':'))
print(len(out['structs']),len(out['ops']))
