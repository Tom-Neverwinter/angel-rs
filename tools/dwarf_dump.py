"""Dump structs/enums/functions from an ELF's DWARF as a C-like header, skipping glibc/libstdc++ internals.
usage: python dwarf_dump.py <elf> <out.h>
"""
import sys
from elftools.elf.elffile import ELFFile

elf_path, out_path = sys.argv[1:3]
e = ELFFile(open(elf_path, 'rb'))
dw = e.get_dwarf_info()
SKIP = ('/usr/src/build', '/usr/include', '/usr/lib/gcc', 'crtstuff', 'init.c', 'initfini.c')

def name(d):
    a = d.attributes.get('DW_AT_name')
    return a.value.decode('latin1') if a else None

def tname(d, depth=0):
    """Readable type name for a DIE's DW_AT_type."""
    if 'DW_AT_type' not in d.attributes: return 'void'
    t = d.get_DIE_from_attribute('DW_AT_type')
    tag, n = t.tag, name(t)
    if depth > 8: return '?'
    if tag in ('DW_TAG_pointer_type', 'DW_TAG_reference_type'):
        return tname(t, depth + 1) + ('*' if tag == 'DW_TAG_pointer_type' else '&')
    if tag in ('DW_TAG_const_type', 'DW_TAG_volatile_type'):
        return tname(t, depth + 1)
    if tag == 'DW_TAG_array_type':
        dims = ''.join(f"[{s.attributes['DW_AT_upper_bound'].value + 1}]" if 'DW_AT_upper_bound' in s.attributes else '[]'
                       for s in t.iter_children() if s.tag == 'DW_TAG_subrange_type')
        return tname(t, depth + 1) + dims
    if tag == 'DW_TAG_subroutine_type': return 'fnptr'
    if n: return n
    return {'DW_TAG_structure_type': 'struct <anon>', 'DW_TAG_union_type': 'union <anon>'}.get(tag, tag)

def member_offset(loc):
    """DW_AT_data_member_location: a constant, or a DW_OP_plus_uconst <ULEB128> expression."""
    if loc is None: return 0
    if isinstance(loc.value, int): return loc.value
    expr = list(loc.value)
    assert expr and expr[0] == 0x23, expr  # DW_OP_plus_uconst
    val = shift = 0
    for b in expr[1:]:
        val |= (b & 0x7f) << shift; shift += 7
        if not b & 0x80: break
    return val

seen, out, funcs, lines = set(), [], [], 0
for cu in dw.iter_CUs():
    top = cu.get_top_DIE()
    cu_name = name(top) or '?'
    if any(s in cu_name for s in SKIP): continue
    lp = dw.line_program_for_CU(cu)
    if lp: lines += len({en.state.line for en in lp.get_entries() if en.state})
    out.append(f"\n/* ===== CU {cu_name} ===== */")
    for d in top.iter_children():
        n = name(d)
        # typedef struct { ... } Name;  -> print the anonymous struct under the typedef's name
        if d.tag == 'DW_TAG_typedef' and 'DW_AT_type' in d.attributes:
            t = d.get_DIE_from_attribute('DW_AT_type')
            if t.tag in ('DW_TAG_structure_type', 'DW_TAG_union_type', 'DW_TAG_enumeration_type') and not name(t):
                d = t
        decl = d.attributes.get('DW_AT_decl_file')
        if d.tag in ('DW_TAG_structure_type', 'DW_TAG_union_type', 'DW_TAG_class_type', 'DW_TAG_enumeration_type') and n and 'DW_AT_byte_size' in d.attributes:
            key = (d.tag, n)
            if key in seen: continue
            seen.add(key)
            kw = {'DW_TAG_enumeration_type': 'enum', 'DW_TAG_union_type': 'union'}.get(d.tag, 'struct')
            out.append(f"{kw} {n} {{ /* size {d.attributes['DW_AT_byte_size'].value:#x} */")
            for m in d.iter_children():
                if m.tag == 'DW_TAG_member':
                    loc = m.attributes.get('DW_AT_data_member_location')
                    off = member_offset(loc)
                    out.append(f"  /* {off:#05x} */ {tname(m)} {name(m)};")
                elif m.tag == 'DW_TAG_enumerator':
                    v = m.attributes.get('DW_AT_const_value')
                    out.append(f"  {name(m)} = {v.value if v else '?'},")
                elif m.tag == 'DW_TAG_subprogram' and name(m):
                    out.append(f"  /* method */ {tname(m)} {name(m)}(...);")
            out.append("};")
        elif d.tag == 'DW_TAG_subprogram' and n and 'DW_AT_low_pc' in d.attributes:
            params = ', '.join(f"{tname(p)} {name(p)}" for p in d.iter_children() if p.tag == 'DW_TAG_formal_parameter')
            pc = d.attributes['DW_AT_low_pc'].value
            out.append(f"{tname(d)} {n}({params}); /* @{pc:#x} */")
            funcs.append(n)
        elif d.tag == 'DW_TAG_variable' and n and 'DW_AT_location' in d.attributes:
            out.append(f"extern {tname(d)} {n};")

open(out_path, 'w', encoding='utf-8').write(f"/* {elf_path}: {len(funcs)} functions, ~{lines} source lines */\n" + '\n'.join(out) + '\n')
print(f"{elf_path}: {len(funcs)} functions, ~{lines} distinct source lines, {len(seen)} types -> {out_path}")
