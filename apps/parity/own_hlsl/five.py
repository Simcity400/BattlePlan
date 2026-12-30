"""Made-up stages of seven kinds, each through DXC and through ours: written whole numbers of up to 64 bits, truths beside one another, functions of one name
declared before and behind their callers, components of written numbers, and choices by a truth that is known while one reads; with them what a function
changes standing twice among its values and places behind a choice of components, and few names that hide one another: of locals, of what the head of a loop
declares, of what a function takes, of constants from inside and outside. The kind is the seed's rest by seven, and every stage gives eight colours
that hold all of its variables. `python five.py SEED COUNT [own.exe]`. What differs is a fault, and so is a stage at which ours ends itself."""
import collections, multiprocessing as M, multiprocessing.pool as T, random, re, struct, subprocess, sys
import atoms, make, ours
OUTSIDE = "cbuffer dx11_cb1 : register(b1) { float u1; float2 u2; float3 u3; float4 u4; int k1; uint w1; bool q1; bool2 q2; }\n"
KINDS = ("written wholes", "truths", "order of functions", "components of written ones", "what is known", "places", "names")
FUNCTIONS = """struct Pack { float2 p; float l[3]; float2x2 m; float4 c; };
float both( inout float a, inout float b ) { a += 1; b *= 3; a -= b; return a * 7 + b; }
float2 both2( inout float2 a, inout float2 b ) { a += 1; b *= a; a = a.yx; return a - b; }
float one( inout float a, float b ) { a += 2; return a * b; }
float first( float b, inout float a ) { a = b + 3; return a * b; }
void given( out float a, float b ) { a = 5; a += b; }
void turn( inout float2 a ) { a = float2( a.y * 2, a.x + 1 ); }
void turn3( inout float3 a, inout float b ) { b += a.z; a = a.yzx * 2; b -= a.x; }
void grow( inout int a, inout float b ) { a += 2; b += a; }
void pack( inout Pack a, inout float b, float2 c ) { a.p += c; b = b * 2 + a.l[1]; a.l[1] = c.x; a.c.zw *= 3; }
bool bump( inout int a ) { a += 3; return a > 4; }
bool gone( float a ) { clip( a + 100 ); return a > 1; }
float plain( float a ) { return a * 0.5f; }
"""
def many(n, t="float"): return t if n == 1 else f"{t}{n}"
NAMES = ("a", "b", "k1", "u1", "C1")
class Stage:
    def __init__(s, seed): s.r = random.Random(seed); s.kind = seed % 7
    def pick(s, *a): return s.r.choice(a)
    def letters(s, of, n): return "".join(s.r.choice(of) for _ in range(n))
    def wide(s, d):
        r = s.r.random()
        if d <= 0 or r < .15:
            k = s.pick(2, 3, 8, 12, 15, 16, 24, 25, *((31, 32, 53, 62) if s.r.random() < .06 else ())); v = max(0, (1 << k) + s.r.randint(-3, 3)) if s.r.random() < .8 else s.r.getrandbits(k); t = s.pick(str(v), hex(v)) if v < 10 ** 11 else hex(v); return f"({t})" if s.r.random() < .8 else f"(-{t})"
        a, b = s.wide(d - 1), s.wide(d - 1)
        if s.r.random() < .3: b = f"({a} {s.pick('+', '-')} {s.pick(0, 1, 2)})"
        if r < .55: return f"({a} {s.pick('+', '-', '*', '-', '+', '/', '%')} {b})"
        if r < .75: return f"{s.pick('min', 'max')}( {a}, {b} )"
        if r < .9: return f"({s.held(d - 1)} ? {a} : {b})"
        return f"(-{a})"
    def held(s, d): a = s.wide(d); b = f"({a} {s.pick('+', '-')} {s.pick(0, 1, 1)})" if s.r.random() < .5 else s.wide(d); return f"({a} {s.pick('==', '!=', '<', '>', '<=', '>=')} {b})" if s.r.random() < .85 else f"(!{a})"
    def number(s):
        a, b = s.wide(2), s.wide(1); t = s.held(2)
        return s.pick(t, t, t, f"({t} ? 0.25 : u1)", f"(float){a}", f"(int){a}", f"(uint){a}", f"(bool){a}", f"({a} * u1)", f"(u1 + {a})", f"(k1 + {a})", f"(w1 * {a})", f"(k1 > {a})", f"(w1 == {a})", f"(u1 < {a})", f"({a} * 0.5)", f"({a} + 0.25 == {b} + 0.25)", f"({a} - 1.0f)", f"({a} == {s.pick('16777216.0f', '9007199254740992.0', '0.5')})", f"saturate( {a} )", f"sqrt( {a} )", f"floor( {a} )", f"pow( {a}, 2 )", f"(q1 ? {a} : {b})", f"(q1 ? {a} : 0.5)", f"min( k1, {a} )", f"max( u1, {a} )", f"dot( {a}, {b} )", f"mul( {a}, {b} )", f"lerp( {a}, {b}, 0.5 )", a, f"float2( {a}, u1 ).x", f"int2( {a}, 1 ).x", f"{a}.xx.y", f"(true ? {a} : 0.5)", f"(-{a})", f"(!{a})", f"clamp( u1, {a}, {a} )", f"l[{s.r.randrange(3)} + 0x100000000]", f"any( {a} )", f"fmod( {a}, {b} )", f"((float){a} == {b})", f"((int){a} == {b})", f"plain( {a} )")
    def truth(s, n, d):
        r = s.r.random()
        if d <= 0 or r < .15: return s.pick("q1", "true", "false", "t1", "(2.0 % 1.5 == 0.5)", "(5 % 4 == 1)", "(bool)(uint)-1", "(u1 > 0.5)", "(k1 == 2)", "any( u2 )") if n == 1 else s.pick("q2", "t2", "(u2 > 0.5)", "bool2( q1, t1 )", "(u4.xy < u4.zw)", "t2.yx")
        a = lambda m=n: s.truth(m, d - 1); near = lambda: a(n if s.r.random() < .8 else 1)
        if r < .5: return f"({a()} {s.pick('==', '!=')} {near()})"
        if r < .58: return f"({a()} {s.pick('<', '>', '<=', '>=')} {s.pick(near(), '1', 'k1', '0.5', 'w1')})"
        if r < .72: return f"({a()} {s.pick('&&', '||')} {near()})"
        if r < .8: return f"(!{a()})"
        if r < .87: return f"({a(1)} ? {a()} : {a()})"
        if r < .93: return f"({a()} {s.pick('+', '-', '*')} {near()} {s.pick('==', '>', '<')} {s.pick('1', '0', 'k1', '0.5')})"
        return f"(bool{n if n > 1 else ''})({s.pick('max', 'min')}( {a()}, {near()} ))"
    def order(s):
        takes = [("float",), ("int",), ("uint",), ("bool",), ("float2",), ("float", "float"), ("int", "int"), ("float", "int"), ("float3",)]; names = ("fa", "fa", "ga", "plus"); rows = []; done = []
        def value(t): return s.pick(*{"float": ("a", "a * 2", "u1"), "int": ("(int)a", "k1"), "uint": ("(uint)a", "w1"), "bool": ("a > 1", "q1"), "float2": ("a.xx", "u2"), "float3": ("a.xxx", "u3")}[t])
        known = []
        for at in range(s.r.randint(4, 9)):
            r = s.r.random()
            if r < .15: rows.append(f"static const float K{at} = {at + 1}{s.pick('', '.5', ' + K' + str(max(0, at - 1)) if at and any(x.startswith(f'static const float K{at - 1} ') for x in rows) else '')};"); continue
            name = s.pick(*names) if at else "fa"; own = s.pick(*takes)
            if r < .27: rows.append(f"float {name}( {', '.join(f'{t} p{k}' for k, t in enumerate(own))} );"); known.append((name, own)); continue
            if (name, own) in done: continue
            calls = [c for c in known if c != (name, own)]; body = f"{at + 2}"
            for c in s.r.sample(calls, min(len(calls), s.r.randint(0, 2))): body += f" + {s.r.randint(2, 9)} * {c[0]}( {', '.join(value(s.pick(t, t, *[q for q in ('float', 'int') if '2' not in t and '3' not in t])) for t in c[1])} )"
            if s.r.random() < .3: body += f" + {s.pick('frac( a * 1.25f )', 'max( a, 2.0f )')}"
            if s.r.random() < .2: body += f" + K{at + s.r.randint(-3, 1)}".replace("K-", "K")
            first = {"float": "p0", "int": "p0", "uint": "p0", "bool": "p0", "float2": "p0.y", "float3": "p0.z"}[own[0]]
            rows.append(f"float {name}( {', '.join(f'{t} p{k}' for k, t in enumerate(own))} ) {{ float a = {first}; return {body}; }}"); done.append((name, own)); known.append((name, own))
        if s.r.random() < .4: rows.append("float frac( float a ) { return 77; }")
        if s.r.random() < .4: rows.append("float max( float a, float b ) { return 99; }")
        return "\n".join(rows) + "\n", [f"{c[0]}( {', '.join(value(s.pick(t, t, *[q for q in ('float', 'int') if '2' not in t and '3' not in t])).replace('a', 'h') for t in c[1])} )" for c in s.r.sample(known, min(len(known), 4))]
    def ordered(s):
        """Only what DXC may take: promises that are kept, constants that stand there, and no function that comes to itself."""
        while True:
            head, calls = s.order(); rows = head.strip().split("\n"); names = {re.match(r"static const float (K\d+)", x)[1]: n for n, x in enumerate(rows) if x.startswith("static")}
            def fine(n, x): return all(k in names and names[k] < n for k in re.findall(r"\bK\d+", x.split("=", 1)[1] if x.startswith("static") else x))
            rows = [x if fine(n, x) else re.sub(r" \+ K\d+", "", x) for n, x in enumerate(rows)]; made = [re.sub(r"\bp\d", "", x.split(" {")[0]) for x in rows if "{" in x]
            if all(re.sub(r"\bp\d", "", x[:-1]) in made for x in rows if x.endswith(" );") and "{" not in x and "static" not in x): return "\n".join(rows) + "\n", calls
    def written(s, d):
        if d <= 0 or s.r.random() < .3: return s.pick("0.5", "3.0", "1.0", "2", "0.25", "7", "0.1", "1e-3", "16777217", "255.0", "0.75", "0.5", "2.5", "8", "64.0", "0.125", "(-1.5)", "(-2)")
        return s.pick(f"({s.written(d - 1)} {s.pick('+', '-', '*', '/')} {s.written(d - 1)})", f"(-{s.written(d - 1)})", f"({s.pick('true', 'q1', '1 > 2')} ? {s.written(d - 1)} : {s.written(d - 1)})", f"{s.pick('floor', 'saturate', 'abs')}( {s.written(d - 1)} )")
    def component(s, n):
        a = f"({s.written(1)}).{'x' * n}"
        if s.r.random() < .2: a = f"({s.written(1)}).{'x' * s.r.randint(2, 4)}.{s.letters('xy', n)}"
        b = s.pick("u1", "u4." + s.letters("xyzw", n), "0.3", "0.1", "2", "0.7f", "k1", f"({s.written(1)}).{'x' * n}", s.written(1), "1.0/3.0")
        t = s.pick("{0}", "({0} + {1})", "({1} - {0})", "({0} * {1})", "({0} / {1})", "({0} * {1} + {2})", "(q1 ? {0} : {1})", "(true ? {0} : {1})", "max( {0}, {1} )", "lerp( {0}, {1}, u1 )", "saturate( {0} )", "(-{0})", "(int" + (str(n) if n > 1 else "") + "){0}", "({0} == {1})", "({0} * u1 * {1})", "floor( {0} * {1} )", "pow( u4." + "w" * n + ", {0} )")
        return t.format(a, b, s.pick("0.3", "u1", "0.1f", "3"))
    def known(s, d):
        r = s.r.random()
        if d <= 0 or r < .2: return s.pick("true", "false", "0", "1", "0.0", "0.5", "C0", "C1", "C2", "n0", "n1", "n2", "(1 > 2)", "(2.0f > 1)", "!1", "0u", "(bool)1", "(int)0.5", "min( 0, 1 )", "(2.0 % 1.5 == 0.5)", "(3.0f % 2.0f)", "(5 % 4)", "(uint)-1")
        return s.pick(f"({s.known(d - 1)} {s.pick('&&', '||')} {s.any(d - 1)})", f"({s.any(d - 1)} {s.pick('&&', '||')} {s.known(d - 1)})", f"(!{s.known(d - 1)})", f"({s.known(d - 1)} {s.pick('+', '*', '==', '<')} {s.known(d - 1)} {s.pick('> 0', '== 1', '!= 0')})", f"({s.known(d - 1)} ? {s.known(d - 1)} : {s.known(d - 1)})", f"saturate( {s.known(d - 1)} )")
    def any(s, d): return s.pick("q1", "(u1 > 0.5)", "n3", "v1", "(i > 1)", "(k1 == 1)", s.known(d - 1))
    def change(s): return s.pick("( plain( g ) > 1 )", "( i > j )", "q1", "( u2.x > g )", "( i > 1 )", "( plain( u1 ) > 1 )", "( j < 9 )")
    def left_out(s):
        a = s.known(2) if s.r.random() < .6 else s.any(1); lit = s.pick("3", "0.1", "0.3", "2.5f", "i", "u1", "C1", "n1", "300", "7u", "-1", "(0.1 + 0.2)", "true")
        return s.pick(f"( {a} {s.pick('&&', '||')} {s.change()} )", f"( {s.change()} {s.pick('&&', '||')} {a} )", f"( {a} ? {lit} : {s.pick('0.2', '4', 'i', 'j', 'u1')} )", f"( {a} ? {s.pick('i', 'j', 'g', '0.1', '5')} : {lit} )", f"( ( {a} ? {lit} : {s.pick('0.1', '0.2', '4')} ) {s.pick('+', '*')} {s.pick('0.3', 'u1', '2', 'k1')} )")
    def value(s, n, d=1):
        a = s.pick("f", "g", "h", "v." + s.letters("xyzw", 1), "w." + s.letters("xyz", 1), f"v[{s.r.randrange(4)}]", "s.p.x", f"s.l[{s.r.randrange(3)}]", f"m[{s.r.randrange(3)}][{s.r.randrange(3)}]", "u1", "u4.y", "0.5", "2", "-1.5f", "i", f"v.{s.letters('xyzw', 2)}[{s.r.randrange(2)}]", "(float)k1", f"l[{s.r.randrange(3)}]", "i++", "++f") if n == 1 else s.pick(f"v.{s.letters('xyzw', n)}", f"v.{s.letters('xyzw', n)}", f"u4.{s.letters('xyzw', n)}", *([f"w.{s.letters('xyz', n)}", "m[1]", "m[2].zyx", "w", "u3"] if n == 3 else []), *(["s.p", "s.p.yx", f"m[{s.r.randrange(3)}].{s.letters('xyz', 2)}", "s.m[1]"] if n == 2 else []), *(["v", "s.c.wzyx"] if n == 4 else []))
        return f"({a} {s.pick('+', '*', '-')} {s.value(n if s.r.random() < .5 else 1, d - 1)})" if d and s.r.random() < .4 else a
    def place(s, n):
        if n == 1:
            if s.r.random() < .25: base, of = s.pick(("v", "xyzw"), ("w", "xyz"), ("s.p", "xy"), (f"m[{s.r.randrange(3)}]", "xyz"), ("s.m[1]", "xy"), ("s.c", "xyzw")); k = s.r.randint(2, len(of)); return f"{base}.{''.join(s.r.sample(of, k))}[{s.r.randrange(k)}]"
            return s.pick("f", "g", "h", "f", "g", "v." + s.letters("xyzw", 1), f"v[{s.r.randrange(4)}]", "w." + s.letters("xyz", 1), f"w[{s.r.randrange(3)}]", f"m[{s.r.randrange(3)}][{s.r.randrange(3)}]", f"m[{s.r.randrange(3)}].{s.letters('xyz', 1)}", f"s.l[{s.r.randrange(3)}]", "s.p.y", "s.p[0]", "s.m[0][1]", f"l[{s.r.randrange(3)}]", "v.wzyx.y", f"s.c[{s.r.randrange(4)}]", "l[i]", "v[i]")
        base, of = s.pick(("v", "xyzw"), ("v", "xyzw"), *([("w", "xyz"), ("m[1]", "xyz"), ("m[0]", "xyz")] if n < 4 else []), *([("s.p", "xy"), ("s.m[0]", "xy")] if n == 2 else []), ("s.c", "xyzw"))
        return base if n == len(of) and s.r.random() < .5 else f"{base}.{''.join(s.r.sample(of, n))}" + ("." + "".join(s.r.sample("xyzw"[:n], n)) if s.r.random() < .25 else "")
    def call(s):
        two = lambda n, k: (lambda p: (p, p if n == k and s.r.random() < .4 else s.place(k)))(s.place(n)); near = lambda n, *of: s.pick(*of) if s.r.random() < .5 else s.value(n); name = s.pick("sincos", "sincos", "both", "both", "both2", "one", "first", "given", "turn", "turn3", "grow", "pack"); to = s.place(1)
        if name == "sincos": n = s.pick(1, 1, 2, 3); p, q = two(n, n); return f"sincos( {near(n, p, q)}, {p}, {q} );"
        if name in ("both", "both2"): n = 1 if name == "both" else 2; p, q = two(n, n); return f"{s.place(n)} = {name}( {p}, {q} );"
        if name in ("one", "given"): p = s.place(1); return f"{to + ' = ' if name == 'one' else ''}{name}( {p}, {near(1, p)} );"
        if name == "first": p = s.place(1); return f"{to} = first( {near(1, p)}, {p} );"
        if name == "turn": return f"turn( {s.place(2)} );"
        if name == "turn3": p, q = two(3, 1); return f"turn3( {p}, {q} );"
        if name == "grow": return f"grow( i, {s.pick('i', s.place(1))} );"
        return f"pack( s, {s.pick('s.l[1]', 's.p.yx[0]', s.place(1))}, {s.pick('s.p.yx', s.value(2))} );"
    def put(s):
        n = s.pick(1, 1, 1, 2, 3, 4); p = s.place(n); r = s.r.random()
        if n == 1 and r < .15: return s.pick(f"{p}++;", f"--{p};")
        if r < .25: return f"{p} = {s.place(n)} = {s.value(n)};"
        return f"{p} {s.pick('=', '=', '+=', '*=', '-=')} {s.value(n if s.r.random() < .8 else 1)};"
    def named(s): n = s.pick(*NAMES); return s.pick(n, n, f"{n} * {s.r.randint(2, 9)}", f"( {n} + {s.pick(*NAMES)} )", f"plain( {n} )", f"( {n} > 2 ? {s.pick(*NAMES)} : 5 )", str(s.r.randint(1, 9)))
    def declared(s, open):
        free = [n for n in NAMES if n not in open[-1] or s.r.random() < .05]
        if not free: return "g += 1;"
        n = s.pick(*free); is_fixed = s.r.random() < .25; value = s.named()
        while re.search(rf"\b{n}\b", value) and s.r.random() < .9: value = s.named()
        open[-1][n] = is_fixed; return f"{'const ' if is_fixed else ''}{s.pick('float', 'int', 'int')} {n} = {value};"
    def used(s, open, loops):
        n = s.pick(*NAMES); held = next((b[n] for b in reversed(open) if n in b), True)
        if not held and n not in loops and s.r.random() < .4: return s.pick(f"{n} += {s.named()};", f"++{n};", f"{n} = {s.named()};", f"g += {n}++;")
        return s.pick(f"g = g * 3 + {s.named()};", f"h += {n} * 7;", f"v.{s.pick(*'xyzw')} += {s.named()};", f"w.{s.pick(*'xyz')} = w.x + {n};")
    def scoped(s, open, loops, d):
        r = s.r.random()
        if d <= 0 or r < .3: return s.used(open, loops)
        if r < .5: return s.declared(open)
        inside = lambda names, own: s.scoped(open + [{}], names, d - 1) if own < .4 else "{ " + s.block(open + [{}], names, d - 1) + " }"
        if r < .6: return inside(loops, 1)
        if r < .72: return f"if ( {s.pick('q1', 'u2.x > 0.5', s.named() + ' > 4')} ) {inside(loops, s.r.random())}" + (f" else {inside(loops, s.r.random())}" if s.r.random() < .5 else "")
        n = s.pick(*NAMES); more = ""; open[-1][n] = False
        if s.r.random() < .25: m = s.pick(*[x for x in NAMES if x != n]); more = f", {m} = {s.r.randint(3, 9)}"; open[-1][m] = False
        return f"for ( int {n} = {s.r.randint(0, 1)}{more}; {n} < {s.r.randint(2, 3)}; {s.pick('++' + n, n + '++')} ) {inside(loops + [n], s.r.random())}"
    def block(s, open, loops, d): return " ".join(s.scoped(open, loops, d) for _ in range(s.r.randint(2, 4))) + f" g = g * 2 + {s.pick(*NAMES)};"
    def hidden(s):
        head = ""
        for k in range(s.r.randint(0, 2)):
            takes = s.r.sample(NAMES, 2); known = {n: False for n in takes}
            head += f"float own{k}( {s.pick('float', 'int')} {takes[0]}, {s.pick('float', 'int')} {takes[1]} ) {{ float g = 1; float h = 2; float4 v = 3; float3 w = 4; {s.block([known], [], 2)} return g + h + v.x + v.y + v.z + v.w + w.x + w.y + w.z; }}\n"
        rows = [s.block([{}], [], 3)] + [f"g += own{k}( {s.pick(*NAMES)}, {s.pick(*NAMES)} );" for k in range(head.count("\n"))]
        return head, ["{ " + rows[0] + " " + " ".join(rows[1:]) + " }", f"h += {' + '.join(f'{n} * {k + 2}' for k, n in enumerate(NAMES[2:]))};"]
    def whole(s):
        head = "static const bool C0 = false;\nstatic const int C1 = 3;\nstatic const float C2 = 0.1;\n"; rows = []
        if s.kind == 0: rows = [f"v.{c} = {s.number()};" for c in "xyzw"] + ([f"j = {s.wide(2)}; uint b = {s.wide(2)}; bool c = {s.wide(1)}; float d = {s.wide(2)}; w = float3( b, c, d ); g = Z1; h = Z2;"] if s.r.random() < .5 else []); head += f"static const int Z1 = {s.wide(1)};\nstatic const float Z2 = {s.wide(1)};\n"
        elif s.kind == 1: rows = ["bool t1 = u2.y > 1; bool2 t2 = u3.xy < u2;"] + [s.pick(f"v.{c} = {s.truth(1, 2)};", f"v.{c}{s.pick('x', 'y', 'z', 'w')} = {s.truth(2, 2)};".replace(f".{c}{c}", f".{c}{'xyzw'[('xyzw'.index(c) + 1) % 4]}"), f"if ( {s.truth(1, 2)} ) g += 1; else h = 3;") for c in "xyzw"]
        elif s.kind == 2: own, calls = s.ordered(); head += own; rows = [f"{p} = {c};" for p, c in zip(("v.x", "v.y", "v.z", "g"), calls)]
        elif s.kind == 3: rows = [f"v.{c} = {s.component(1)};" for c in "xy"] + [f"w.{s.pick('xy', 'zx')} = {s.component(2)};", f"s.c = {s.component(4)};", f"h = plain( {s.component(1)} );"]
        elif s.kind == 4:
            rows = [f"const bool n0 = {s.pick('false', 'true')}; const int n1 = {s.pick('0', '5')}; const float n2 = {s.pick('0', '0.1', '2')}; const bool n3 = u1 > 0.5; bool v1 = {s.pick('false', 'true')};"]
            rows += [s.pick(f"v.{c} = {s.left_out()};", f"v.{c} = {s.left_out()};", f"if ( {s.left_out()} ) g += 1; else h -= i;", f"{s.pick('i', 'j', 'g')} {s.pick('=', '+=')} {s.left_out()};", f"s.c.{c} = plain( {s.left_out()} );", f"for ( int z = 0; z < 2 && {s.left_out()}; ++z ) g += 2;", f"w = {s.left_out()};") for c in "xyzw"]
        elif s.kind == 6: own, rows = s.hidden(); head = "static const float a = 2;\nstatic const int b = 3;\n" + head + own
        else:
            rows = [s.call() if s.r.random() < .5 else s.put() for _ in range(s.r.randint(1, 5))]
            if s.r.random() < .25: k = s.r.randrange(len(rows)); rows[k] = f"{s.pick('if ( u1 > 0.5f )', 'for ( int z = 0; z < 2; ++z )', 'if ( q1 )')} {{ {rows[k]} }}"
        begin = "\tfloat f = u1; float g = 1.5f; float h = u2.y; float4 v = float4( 1, u1, 3, u2.x ); float3 w = u3; int i = 1; int j = 2; float l[3] = { 1, u1, 3 };\n\tfloat3x3 m = float3x3( u3, 1, 2, 3, 4, 5, u1 ); Pack s = { u2, 4, 5, u1, 6, 7, u2, u4 };\n"
        end = "\tr = v; r1 = float4( w, f ); r2 = float4( g, h, i, j ); r3 = float4( m[0] + m[1] * 2, m[2].x ); r4 = float4( m[2].yz, s.p ); r5 = float4( s.l[0], s.l[1], s.l[2], s.m[0].x ); r6 = float4( s.m[0].y, s.m[1], l[0] + l[1] * 2 + l[2] * 4 ); r7 = s.c;\n}\n"
        return OUTSIDE + FUNCTIONS + head + "void main( out float4 r : SV_TARGET0, " + ", ".join(f"out float4 r{k} : SV_TARGET{k}" for k in range(1, 8)) + " )\n{\n" + begin + "".join(f"\t{t}\n" for t in rows) + end
def answers(exe, texts):
    """What ours says to each text. One at which it ends itself is found by halves."""
    b = [(make.PROLOGUE + t).encode() for t in texts]; open("five.bin", "wb").write(b"".join(struct.pack("<BI", 1, len(t)) + t for t in b)); r = subprocess.run([exe, "five.bin", "five.out", "1"], capture_output=True, text=True)
    if r.returncode and len(texts) == 1: return [(2, r.stderr.split("\n")[0].encode())]
    if r.returncode: k = len(texts) // 2; return answers(exe, texts[:k]) + answers(exe, texts[k:])
    d = open("five.out", "rb").read(); at = 0; out = []
    while at < len(d): ok, n = struct.unpack_from("<BI", d, at); out.append((ok, d[at + 5:at + 5 + n])); at += 5 + n
    return out
def by_numbers(job):
    import spv
    try: return spv.held(job[3][1], job[2], range(8))
    except Exception as why: return f"not worked out: {type(why).__name__} {why}"
def rest(text): return text[text.index("static const float C2"):].split("\n", 1)[1]
if __name__ == "__main__" and sys.argv[1] == "alone":
    first, count = int(sys.argv[2]), int(sys.argv[3]); own = answers(sys.argv[4], [Stage(k).whole() for k in range(first, first + count)]); print(collections.Counter(("refused", "read", "FALLS")[ok] for ok, _ in own), [(first + k, why.decode()) for k, (ok, why) in enumerate(own) if ok == 2][:10]); sys.exit()
if __name__ == "__main__":
    first, count = int(sys.argv[1]), int(sys.argv[2]); exe = sys.argv[3] if len(sys.argv) > 3 else "./own.exe"; rows = [Stage(k).whole() for k in range(first, first + count)]; step = count // 32 + 1
    with T.ThreadPool(8) as pool: right = sum(pool.map(atoms.several, [rows[k:k + step] for k in range(0, count, step)], 1), [])
    c = collections.Counter(); show = collections.defaultdict(list); jobs = []
    for k, ((done, why), (ok, own)) in enumerate(zip(right, answers(exe, rows))):
        seed = first + k
        if ok == 2: c[KINDS[seed % 7], "OURS FALLS"] += 1; show["OURS FALLS"].append((seed, own.decode())); continue
        if ok and done: jobs.append((str(seed), "ps", done, (1, own))); continue
        said = own.decode().split(": ", 1)[-1] if not ok else next((l.split("error: ")[-1] for l in why.split("\n") if "error" in l), why)[:120]; name = "both refuse" if not ok and not done else "ours refuses" if not ok else "OURS READS WHAT DXC REFUSES"; c[KINDS[seed % 7], name] += 1; show[name].append((seed, said))
    with M.Pool(8) as pool: out = pool.map(ours.one, jobs, 16)
    held = {j[0]: j for j in jobs}; own = [j for j, o in zip(jobs, out) if o[2] != "equal"]
    with M.Pool(8) as pool: numbers = dict(zip([j[0] for j in own], pool.map(by_numbers, own, 1)))
    for seed, _, why in out: name = "equal" if why == "equal" else "other words, the same numbers" if not numbers[seed] else "DIFFERENT"; why = f"{numbers.get(seed)} / {why}"; c[KINDS[int(seed) % 7], name] += 1; name == "equal" or show[name].append((seed, why[:240]))
    print(f"{first} to {first + count - 1}:", sum(v for (_, k), v in c.items() if k == "equal"), "equal,", len(show["DIFFERENT"]), "different")
    for k in KINDS: print("  ", k, {n: v for (q, n), v in sorted(c.items()) if q == k})
    for k, v in show.items():
        print("--", k, len(v))
        if k == "DIFFERENT":
            for seed, why in v[:24]: print("  ##", seed, KINDS[int(seed) % 7], why); print("    ", " ".join(rows[int(seed) - first].split("u2, u4 };\n")[1].split("\n\tr = v;")[0].split())[:700])
        else: [print("  ", n, w, next(q for q, x in v if re.sub(r"\d+", "0", x) == w)) for w, n in collections.Counter(re.sub(r"\d+", "0", w) for _, w in v).most_common(16)]
