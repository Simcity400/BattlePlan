# bnaga

The shader compiler behind bgpu, ported from [naga](https://github.com/gfx-rs/wgpu/tree/trunk/naga).
It is pure Blood, with no capabilities and no FFI.

```blood
let ast = bnaga.wgsl.parse(source, bnaga.wgsl.Options {})?
let module = bnaga.lower(ast)?
let info = bnaga.validate(module, bnaga.ValidationOptions { capabilities: bnaga.CAP_DEFAULT })?
let words = bnaga.spv.write(module, info, bnaga.spv.Options {}, .None)?
```

`parse` builds a syntax tree, and `lower` turns it into a `Module`, which is naga's IR. Both fail with
a `bnaga.wgsl.Error`, and `Error.render` turns it into text. The second argument of `parse` keeps doc
comments. `bnaga.wgsl.print` writes a syntax tree back as WGSL.

`bnaga.spv_in.parse` reads SPIR-V into the same `Module`.

`bnaga.spv.write` gives SPIR-V, for one entry point or for all. If a module has overrides, replace them
with their values first, with `bnaga.specialize`. `bnaga.hlsl.write` and `bnaga.glsl_out.write` do the same
for Direct3D and OpenGL.

BattlePlan has its own copy, without what no program of ours can reach: Metal, WGSL as an output, GLSL as an input, the
binary format and the graphs. `strange_tests.blood` holds what we changed for shaders that are damaged or made to be odd.

## Differences from naga

- **Hex floats:** a literal with too many significant digits is an error. naga drops the high digits
  past 128 bits without reporting it, so
  `const x: f32 = 0x1000000000000000000000000000000001p0;` compiles to `1.0`.

- **Errors about operands:** where naga prints its internal description of a type, bnaga prints the
  type as WGSL writes it.
- **SPIR-V:** the words are the same, except that the variables of a function come in the order of the
  source, where naga follows a hash map. Passing a pointer to part of a variable to a function is an
  error, where naga panics.
- **HLSL and GLSL:** the text is the same, but a value nested more than a hundred deep gets a variable, where naga runs out of
  stack. Where naga panics, bnaga gives an error.
- **Reading SPIR-V:** where naga panics, bnaga gives an error. A module that would need more than about four
  million expressions in one function is refused.
- **Loops:** `while` and `for` stay in the syntax tree. naga turns them into `loop` while parsing.
