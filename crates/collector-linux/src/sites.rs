use engine_sites::Rva;
use engine_sites::linux::observation::{RED_ZONE, SCHEDULED_SITE};
use engine_sites::linux::{
    Located, event_sites,
    scheduled::{self, Placement},
};
use iced_x86::{
    BlockEncoder, BlockEncoderOptions, Code, Decoder, DecoderOptions, FlowControl, Instruction,
    InstructionBlock, Mnemonic,
};
use std::io::{self, Error};

const RX: i32 = libc::PROT_READ | libc::PROT_EXEC;
const RW: i32 = libc::PROT_READ | libc::PROT_WRITE;
const BRANCH: usize = 5;
const SHORT_BRANCH: usize = 2;

struct Patch {
    address: usize,
    end: usize,
    original: Vec<u8>,
    redirect: Vec<u8>,
}

struct Site<'a> {
    address: usize,
    source: &'a [u8],
}

impl<'a> Site<'a> {
    fn locate(image: &Located, executable: &'a [u8], key: Rva) -> io::Result<Self> {
        let address = image
            .at(key)
            .ok_or_else(|| Error::other("unlocated native event site"))?;
        let source = image
            .file_offset(key)
            .and_then(|offset| executable.get(offset..))
            .ok_or_else(|| Error::other("native event site outside the verified image"))?;
        Ok(Self { address, source })
    }

    fn decoder(&self) -> Decoder<'_> {
        Decoder::with_ip(64, self.source, self.address as u64, DecoderOptions::NONE)
    }

    unsafe fn patch(&self, span: usize, redirect: Vec<u8>) -> io::Result<Patch> {
        let expected = self
            .source
            .get(..span)
            .filter(|bytes| bytes.len() >= redirect.len())
            .ok_or_else(|| Error::other("invalid native event span"))?;
        // SAFETY: the located event site is within the verified live text.
        let live = unsafe { std::slice::from_raw_parts(self.address as *const u8, span) };
        if live != expected {
            return Err(Error::other("native event site changed before startup"));
        }
        Ok(Patch {
            address: self.address,
            end: self.address + span,
            original: expected[..redirect.len()].to_vec(),
            redirect,
        })
    }
}

fn branch(address: usize, entry: usize, call: bool) -> io::Result<Vec<u8>> {
    let displacement = i32::try_from(entry as i64 - (address + BRANCH) as i64)
        .map_err(|_| Error::other("native event collector outside branch range"))?;
    let mut redirect = vec![if call { 0xe8 } else { 0xe9 }];
    redirect.extend(displacement.to_le_bytes());
    Ok(redirect)
}

fn stack_adjust(code: &mut Vec<u8>, bytes: i32) {
    code.extend([0x48, 0x8d, 0xa4, 0x24]);
    code.extend(bytes.to_le_bytes());
}

fn observe(code: &mut Vec<u8>, site: Rva, call: bool) -> io::Result<()> {
    let word = size_of::<usize>() as i32;
    let reserve = RED_ZONE as i32 - if call { word } else { 0 };
    stack_adjust(code, -reserve);
    let tag = if scheduled::exclusive().any(|key| key == site) {
        site.0 | SCHEDULED_SITE
    } else {
        site.0
    };
    code.push(0x68);
    code.extend(i32::try_from(tag).map_err(Error::other)?.to_le_bytes());
    code.extend([0xff, 0x15]);
    let next = i32::try_from(code.len() + size_of::<i32>()).map_err(Error::other)?;
    code.extend((-next).to_le_bytes());
    stack_adjust(code, reserve + word);
    Ok(())
}

unsafe fn prepare(
    image: &Located,
    executable: &[u8],
    site: Rva,
    start: usize,
    code: &mut Vec<u8>,
    patches: &mut Vec<Patch>,
) -> io::Result<()> {
    let placement = scheduled::placement(site);
    let (at, minimum) = match placement {
        Placement::Before(at) | Placement::After(at) => (at, BRANCH),
        Placement::ViaPadding(_) => (site, SHORT_BRANCH),
    };
    let target = Site::locate(image, executable, at)?;
    let mut decoder = target.decoder();
    let mut instructions = Vec::new();
    let mut call = false;
    while decoder.position() < minimum {
        let mut instruction = decoder.decode();
        if instruction.is_invalid() {
            return Err(Error::other(format!(
                "invalid native event instruction at {site:?}"
            )));
        }
        match instruction.flow_control() {
            FlowControl::Next
            | FlowControl::ConditionalBranch
            | FlowControl::UnconditionalBranch => {}
            FlowControl::Call
                if instruction.code() == Code::Call_rel32_64
                    && instruction.len() == BRANCH
                    && instructions.is_empty() =>
            {
                call = true;
                instruction.set_code(Code::Jmp_rel32_64);
            }
            _ => {
                return Err(Error::other(format!(
                    "unsupported native event instruction at {site:?}"
                )));
            }
        }
        instructions.push(instruction);
    }
    let entry = start + code.len();
    if let Placement::ViaPadding(padding) = placement {
        let relay = Site::locate(image, executable, padding)?;
        let nop = relay.decoder().decode();
        if call || nop.mnemonic() != Mnemonic::Nop || nop.len() < BRANCH {
            return Err(Error::other("invalid native event branch padding"));
        }
        let distance = i8::try_from(relay.address as i64 - (target.address + SHORT_BRANCH) as i64)
            .map_err(|_| Error::other("native event padding outside short branch range"))?;
        let redirect = branch(relay.address, entry, false)?;
        // SAFETY: the verified image reserves the unreachable alignment NOP for this site.
        unsafe {
            patches.push(relay.patch(nop.len(), redirect)?);
            patches.push(target.patch(decoder.position(), vec![0xeb, distance as u8])?);
        }
    } else {
        let redirect = branch(target.address, entry, call)?;
        // SAFETY: the decoded span belongs to the verified executable.
        patches.push(unsafe { target.patch(decoder.position(), redirect)? });
    }
    if matches!(placement, Placement::After(_)) {
        if image.at(site) != Some(decoder.ip() as usize)
            || instructions
                .iter()
                .any(|op| op.flow_control() != FlowControl::Next || op.is_ip_rel_memory_operand())
        {
            return Err(Error::other("invalid native event prelude"));
        }
        code.extend_from_slice(&target.source[..decoder.position()]);
        instructions.clear();
    }
    observe(code, site, call)?;
    if instructions
        .last()
        .is_none_or(|last| last.flow_control() != FlowControl::UnconditionalBranch)
    {
        instructions.push(
            Instruction::with_branch(Code::Jmp_rel32_64, decoder.ip()).map_err(Error::other)?,
        );
    }
    let block = InstructionBlock::new(&instructions, (start + code.len()) as u64);
    let relocated =
        BlockEncoder::encode(64, block, BlockEncoderOptions::NONE).map_err(Error::other)?;
    code.extend(relocated.code_buffer);
    Ok(())
}

struct Mapping {
    start: usize,
    size: usize,
}

impl Mapping {
    fn near_image(image: &Located, page_size: usize) -> io::Result<Self> {
        let first = event_sites()
            .next()
            .ok_or_else(|| Error::other("no native event sites"))?;
        let base = image
            .at(first)
            .and_then(|at| at.checked_sub(image.file_offset(first)?));
        let frame = 8 + 8 + 5 + 6;
        let max_instructions = BRANCH + 1;
        let per_site = frame + max_instructions * 15;
        let size =
            (size_of::<usize>() + per_site * event_sites().count()).next_multiple_of(page_size);
        let hint = base.and_then(|at| at.checked_sub(size)).unwrap_or_default();
        // SAFETY: a hint only. Existing mappings are never replaced and every
        // branch is checked against the address actually returned by mmap.
        let ptr = unsafe {
            libc::mmap(
                hint as *mut _,
                size,
                RW,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(Error::last_os_error());
        }
        Ok(Self {
            start: ptr as usize,
            size,
        })
    }

    fn seal(&mut self, code: &[u8]) -> io::Result<()> {
        if code.len() > self.size {
            return Err(Error::other(
                "native event instructions exceed their mapping",
            ));
        }
        // SAFETY: exclusive, writable anonymous mapping of at least code.len() bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), self.start as *mut u8, code.len());
            protect(self.start, self.size, RX)
        }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: only unpublished mappings reach Drop.
        unsafe { libc::munmap(self.start as *mut _, self.size) };
    }
}

unsafe fn protect(address: usize, size: usize, mode: i32) -> io::Result<()> {
    // SAFETY: the caller owns the aligned pages and excludes concurrent access.
    if unsafe { libc::mprotect(address as *mut _, size, mode) } == 0 {
        Ok(())
    } else {
        Err(Error::last_os_error())
    }
}

unsafe fn restore(pages: &[usize], page_size: usize, mode: i32) {
    for &page in pages {
        // SAFETY: these pages previously had this protection during startup.
        if unsafe { protect(page, page_size, mode) }.is_err() {
            // SAFETY: _exit takes no pointers. Rollback failed so returning
            // could execute incomplete instructions or non-executable pages.
            unsafe { libc::_exit(126) };
        }
    }
}

unsafe fn write(patches: &[Patch], install: bool) {
    for patch in patches {
        let bytes = if install {
            &patch.redirect
        } else {
            &patch.original
        };
        // SAFETY: all affected pages are writable and all spans are disjoint.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), patch.address as *mut u8, bytes.len())
        };
    }
}

unsafe fn publish(patches: &[Patch], page_size: usize) -> io::Result<()> {
    let mut pages = Vec::new();
    for patch in patches {
        for address in [patch.address, patch.address + patch.redirect.len() - 1] {
            pages.push(address / page_size * page_size);
        }
    }
    pages.dedup();
    // SAFETY: startup excludes execution of these verified private RX pages.
    // No writes until every page is writable. On failure undo the successful
    // prefix of the transition before restoring bytes and protections.
    unsafe {
        for (index, &page) in pages.iter().enumerate() {
            if let Err(error) = protect(page, page_size, RW) {
                restore(&pages[..index], page_size, RX);
                return Err(error);
            }
        }
        write(patches, true);
        for (index, &page) in pages.iter().enumerate() {
            if let Err(error) = protect(page, page_size, RX) {
                restore(&pages[..index], page_size, RW);
                write(patches, false);
                restore(&pages, page_size, RX);
                return Err(error);
            }
        }
    }
    Ok(())
}

/// Install the native event observer once, before the game starts.
///
/// # Safety
/// The constructor must have exclusive access to the verified executable's
/// live private RX text. Its event sites must have no incoming control flow
/// inside the replaced bytes. The callback must remain loaded until exit,
/// preserve registers, vector state and flags, and return without unwinding.
/// Its stack holds the return PC, tagged Rva and the protected SysV red zone.
/// Direct calls already have their original return PC on the normal and shadow
/// stacks. The stub tail-jumps to the original callee after observation.
/// Alternate entrances must be single-entry, straight-line spans. Short branches
/// must use alignment NOPs unreachable from the unmodified game.
pub(super) unsafe fn install(
    image: &Located,
    executable: &[u8],
    callback: usize,
) -> io::Result<()> {
    // SAFETY: sysconf takes a constant name and has no pointer arguments.
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if page_size <= 0 {
        return Err(Error::last_os_error());
    }
    let page_size = page_size as usize;
    let mut mapping = Mapping::near_image(image, page_size)?;
    let mut code = callback.to_le_bytes().to_vec();
    let mut patches = Vec::new();
    for site in event_sites() {
        // SAFETY: the live image and executable refer to the same verified game.
        unsafe {
            prepare(
                image,
                executable,
                site,
                mapping.start,
                &mut code,
                &mut patches,
            )?
        };
    }
    patches.sort_unstable_by_key(|patch| patch.address);
    if patches.windows(2).any(|pair| pair[0].end > pair[1].address) {
        return Err(Error::other("overlapping native event sites"));
    }
    mapping.seal(&code)?;
    // SAFETY: all sites and their disjoint spans have been checked before publication.
    unsafe { publish(&patches, page_size)? };
    std::mem::forget(mapping);
    Ok(())
}
