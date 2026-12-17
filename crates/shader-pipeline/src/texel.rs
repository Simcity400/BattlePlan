use naga::Expression as E;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TexelRead {
    Offset,
    Gather,
    Load,
    Size,
}

impl TexelRead {
    pub fn describe(self) -> &'static str {
        match self {
            Self::Offset => "samples it at texel offsets",
            Self::Gather => "gathers its texels",
            Self::Load => "loads its texels",
            Self::Size => "reads its own size",
        }
    }
}

pub fn by_texel(wgsl: &str, binding: u32, texture: &str) -> Option<String> {
    match texel_reads(wgsl, binding) {
        Ok(reads) if reads.is_empty() => None,
        Ok(reads) => {
            let reads: Vec<_> = reads.into_iter().map(TexelRead::describe).collect();
            Some(format!("reads the {texture} by texel: it {}", reads.join("; it ")))
        }
        Err(error) => Some(format!("could not be read for its {texture} reads: {error}")),
    }
}

pub fn texel_reads(wgsl: &str, binding: u32) -> Result<BTreeSet<TexelRead>, String> {
    let module =
        naga::front::wgsl::parse_str(wgsl).map_err(|why| format!("compiled stage: {why}"))?;
    let target = module
        .global_variables
        .iter()
        .find_map(|(handle, variable)| {
            variable
                .binding
                .as_ref()
                .is_some_and(|resource| resource.group == 1 && resource.binding == binding)
                .then_some(handle)
        });
    let mut reads = BTreeSet::new();
    let Some(target) = target else {
        return Ok(reads);
    };
    let functions = module
        .functions
        .iter()
        .map(|(_, function)| function)
        .chain(module.entry_points.iter().map(|entry| &entry.function));
    for function in functions {
        let ours = |image: naga::Handle<naga::Expression>| match function.expressions[image] {
            E::GlobalVariable(handle) => handle == target,
            _ => true,
        };
        for (_, expression) in function.expressions.iter() {
            match *expression {
                E::ImageSample {
                    image,
                    gather,
                    offset,
                    ..
                } if ours(image) => {
                    if offset.is_some() {
                        reads.insert(TexelRead::Offset);
                    }
                    if gather.is_some() {
                        reads.insert(TexelRead::Gather);
                    }
                }
                E::ImageLoad { image, .. } if ours(image) => {
                    reads.insert(TexelRead::Load);
                }
                E::ImageQuery {
                    image,
                    query: naga::ImageQuery::Size { .. },
                } if ours(image) => {
                    reads.insert(TexelRead::Size);
                }
                _ => {}
            }
        }
    }
    Ok(reads)
}
