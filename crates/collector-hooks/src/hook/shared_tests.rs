use super::*;
use std::os::windows::io::AsRawHandle;


fn prefix(groups: &mut [Group<'_>], flush: impl FnMut() -> Result<(), u32>) {
    publish_groups_with_order(groups, flush, true);
}

unsafe extern "system" fn original() -> usize {
    7
}
unsafe extern "system" fn callback() -> usize {
    19
}
unsafe fn invoke(address: usize) -> usize {
    let function: unsafe extern "system" fn() -> usize = unsafe { std::mem::transmute(address) };
    unsafe { function() }
}
fn hook_at(code: &TestCode, offset: usize, target: usize) -> (usize, Hook) {
    let (site, bytes) = code.stub(offset, target);
    let hook = unsafe { Hook::new(site, callback as *const () as usize, bytes) }.unwrap();
    (site, hook)
}
fn suspensions() -> usize {
    SUSPENSIONS.with(std::cell::Cell::get)
}
fn lock() -> std::sync::MutexGuard<'static, ()> {
    FAMILY_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct Held {
    site: usize,
    worker: Option<std::thread::JoinHandle<usize>>,
}
impl Held {
    fn new(site: usize) -> Self {
        let worker = std::thread::spawn(move || unsafe { invoke(site) });
        let handle = worker.as_raw_handle() as HANDLE;
        let started = std::time::Instant::now();
        loop {
            assert!(started.elapsed() < std::time::Duration::from_secs(10));
            assert_ne!(unsafe { SuspendThread(handle) }, u32::MAX);
            let mut context = AlignedContext(unsafe { std::mem::zeroed() });
            context.0.ContextFlags = CONTEXT_CONTROL_AMD64;
            assert_ne!(unsafe { GetThreadContext(handle, &raw mut context.0) }, 0);
            assert_ne!(unsafe { ResumeThread(handle) }, u32::MAX);
            if (site..site + 16).contains(&(context.0.Rip as usize)) {
                break;
            }
            std::thread::yield_now();
        }
        Self {
            site,
            worker: Some(worker),
        }
    }
    fn release(mut self) {
        let target = self.site + 11;
        let flush = || {
            assert_ne!(
                unsafe { FlushInstructionCache(GetCurrentProcess(), target as *const c_void, 8) },
                0
            );
        };
        unsafe { ptr::write_unaligned(target as *mut u64, original as *const () as u64) };
        flush();
        assert_eq!(self.worker.take().unwrap().join().unwrap(), 7);
        unsafe { ptr::write_unaligned(target as *mut u64, self.site as u64) };
        flush();
    }
}

#[test]
fn shared_publication_holds_only_the_family_a_thread_is_in() {
    let _guard = lock();
    let code = TestCode::new();
    let held_site = code.0 as usize + 64;
    let (first, first_hook) = hook_at(&code, 0, original as *const () as usize);
    let (_, held_hook) = hook_at(&code, 64, held_site);
    let (other, other_hook) = hook_at(&code, 128, original as *const () as usize);
    let mut held_family = vec![first_hook, held_hook];
    let mut free_family = vec![other_hook];
    let held = Held::new(held_site);
    let before = suspensions();
    {
        let mut groups = [
            Group::new(&mut held_family, true),
            Group::new(&mut free_family, true),
        ];
        publish_groups(&mut groups, real_flush);
        assert_eq!(groups[0].outcome(), Some(&Ok(false)));
        assert_eq!(groups[1].outcome(), Some(&Ok(true)));
    }
    assert_eq!(
        suspensions() - before,
        1,
        "one suspension for both families"
    );
    assert!(
        held_family.iter().all(|hook| !hook.is_enabled()),
        "nothing of the held family"
    );
    assert_eq!(unsafe { invoke(first) }, 7);
    assert_eq!(unsafe { invoke(other) }, 19);
    held.release();
    let before = suspensions();
    {
        let mut groups = [
            Group::new(&mut held_family, true),
            Group::new(&mut free_family, true),
        ];
        publish_groups(&mut groups, real_flush);
        assert_eq!(groups[0].outcome(), Some(&Ok(true)));
        assert_eq!(groups[1].outcome(), Some(&Ok(true)));
    }
    assert_eq!(suspensions() - before, 1);
    assert_eq!(unsafe { invoke(first) }, 19);
    let before = suspensions();
    {
        let mut groups = [
            Group::new(&mut held_family, false),
            Group::new(&mut free_family, false),
        ];
        publish_groups(&mut groups, real_flush);
        assert!(
            groups
                .iter()
                .all(|group| group.outcome() == Some(&Ok(true)))
        );
        publish_groups(&mut groups[..0], real_flush);
    }
    assert_eq!(suspensions() - before, 1);
    let before = suspensions();
    {
        let mut groups = [
            Group::new(&mut held_family, false),
            Group::new(&mut free_family, false),
        ];
        publish_groups(&mut groups, real_flush);
        assert!(
            groups
                .iter()
                .all(|group| group.outcome() == Some(&Ok(true)))
        );
    }
    assert_eq!(suspensions() - before, 0, "already restored");
    assert_eq!(unsafe { invoke(first) }, 7);
    assert_eq!(unsafe { invoke(other) }, 7);
}

#[test]
fn a_failed_shared_flush_restores_every_written_family() {
    let _guard = lock();
    let code = TestCode::new();
    let (first, first_hook) = hook_at(&code, 0, original as *const () as usize);
    let (second, second_hook) = hook_at(&code, 64, original as *const () as usize);
    let mut first_family = vec![first_hook];
    let mut second_family = vec![second_hook];
    fail_flushes(1);
    {
        let mut groups = [
            Group::new(&mut first_family, true),
            Group::new(&mut second_family, true),
        ];
        publish_groups(&mut groups, real_flush);
        for group in &groups {
            let message = group.outcome().unwrap().as_ref().unwrap_err();
            assert!(
                message.starts_with("instruction-cache publication failed"),
                "{message}"
            );
        }
    }
    assert!(
        first_family
            .iter()
            .chain(&second_family)
            .all(|hook| !hook.is_enabled())
    );
    assert_eq!(unsafe { invoke(first) }, 7);
    assert_eq!(unsafe { invoke(second) }, 7);
}

fn protection_at(site: usize) -> u32 {
    let mut region: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    assert_ne!(
        unsafe {
            VirtualQuery(
                site as *const c_void,
                &raw mut region,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        },
        0
    );
    region.Protect
}

#[test]
fn a_detach_round_restores_a_shared_page_when_one_familys_restore_fails() {
    let _guard = lock();
    let code = TestCode::new();
    let (first, first_bytes) = code.stub(0, original as *const () as usize);
    let (later, later_bytes) = code.stub(64, original as *const () as usize);
    let mut prior = 0;
    assert_ne!(
        unsafe { VirtualProtect(code.0, 4096, PAGE_EXECUTE_READ, &raw mut prior) },
        0
    );
    let hook = |site, bytes| unsafe { Hook::new(site, callback as *const () as usize, bytes) };
    let mut first_family = vec![hook(first, first_bytes).unwrap()];
    let mut later_family = vec![hook(later, later_bytes).unwrap()];
    assert_eq!(first_family[0].page_protection, PAGE_EXECUTE_READ);
    let protection =
        || -> Result<bool, String> { Err("failed to restore hook-page protection".into()) };
    for (skip, refused) in [(0, 0), (1, 1)] {
        for family in [&mut first_family, &mut later_family] {
            assert_eq!(Hook::set_family_enabled(family, true), Ok(true));
        }
        assert_eq!(protection_at(first), PAGE_EXECUTE_READ);
        assert_eq!(unsafe { invoke(first) }, 19);
        assert_eq!(unsafe { invoke(later) }, 19);
        fail_restores(skip, 1);
        {
            let mut groups = [
                Group::new(&mut first_family, false),
                Group::new(&mut later_family, false),
            ];
            publish_groups(&mut groups, real_flush);
            for (index, group) in groups.iter().enumerate() {
                let expected = if index == refused {
                    protection()
                } else {
                    Ok(true)
                };
                assert_eq!(group.outcome(), Some(&expected), "family {index}");
            }
        }
        assert_eq!(
            protection_at(first),
            PAGE_EXECUTE_READ,
            "the shared page is not left writable"
        );
        for family in [&first_family, &later_family] {
            assert!(!family[0].is_enabled() && !family[0].needs_flush);
        }
        assert_eq!(unsafe { invoke(first) }, 7);
        assert_eq!(unsafe { invoke(later) }, 7);
    }
}

#[test]
fn a_shared_verification_failure_refuses_only_its_own_family() {
    let _guard = lock();
    let code = TestCode::new();
    let (first, first_hook) = hook_at(&code, 0, original as *const () as usize);
    let (later, later_hook) = hook_at(&code, 64, original as *const () as usize);
    let mut first_family = vec![first_hook];
    let mut later_family = vec![later_hook];
    {
        let mut groups = [
            Group::new(&mut first_family, true),
            Group::new(&mut later_family, true),
        ];
        publish_groups(&mut groups, || {
            let flushed = real_flush();
            unsafe { ptr::write(first as *mut u8, 0x90) };
            flushed
        });
        let message = groups[0].outcome().unwrap().as_ref().unwrap_err();
        assert!(
            message.starts_with("patch refused or verification failed")
                && message.contains("executable storage retained"),
            "{message}"
        );
        assert_eq!(groups[1].outcome(), Some(&Ok(true)));
    }
    assert!(first_family[0].needs_flush, "storage retained for detach");
    assert_eq!(unsafe { invoke(later) }, 19);
    unsafe { ptr::write(first as *mut u8, 0xe9) };
    for family in [&mut first_family, &mut later_family] {
        assert_eq!(Hook::set_family_enabled(family, false), Ok(true));
    }
    assert_eq!(unsafe { invoke(first) }, 7);
    assert_eq!(unsafe { invoke(later) }, 7);
}

#[test]
fn a_detach_verification_failure_refuses_only_its_own_family() {
    let _guard = lock();
    let code = TestCode::new();
    let (first, first_hook) = hook_at(&code, 0, original as *const () as usize);
    let (later, later_hook) = hook_at(&code, 64, original as *const () as usize);
    let mut first_family = vec![first_hook];
    let mut later_family = vec![later_hook];
    for family in [&mut first_family, &mut later_family] {
        assert_eq!(Hook::set_family_enabled(family, true), Ok(true));
    }
    {
        let mut groups = [
            Group::new(&mut first_family, false),
            Group::new(&mut later_family, false),
        ];
        publish_groups(&mut groups, || {
            let flushed = real_flush();
            unsafe { ptr::write(first as *mut u8, 0xe9) };
            flushed
        });
        let message = groups[0].outcome().unwrap().as_ref().unwrap_err();
        assert!(
            message.starts_with("patch refused or verification failed")
                && message.contains("executable storage retained"),
            "{message}"
        );
        assert_eq!(groups[1].outcome(), Some(&Ok(true)));
    }
    assert!(
        first_family[0].is_enabled() && first_family[0].needs_flush,
        "unrestored, storage retained for detach"
    );
    assert!(!later_family[0].is_enabled());
    assert_eq!(unsafe { invoke(later) }, 7);
    unsafe { ptr::write(first as *mut u8, 0x90) };
    {
        let mut groups = [
            Group::new(&mut first_family, false),
            Group::new(&mut later_family, false),
        ];
        publish_groups(&mut groups, real_flush);
        assert!(
            groups
                .iter()
                .all(|group| group.outcome() == Some(&Ok(true)))
        );
    }
    assert!(!first_family[0].is_enabled());
    assert_eq!(unsafe { invoke(first) }, 7);
    assert_eq!(unsafe { invoke(later) }, 7);
}

#[test]
fn attach_busy_middle_publishes_only_the_prefix_and_retries_from_it() {
    assert_busy_prefix_publication(true);
}

fn assert_busy_prefix_publication(track_busy: bool) {
    let _guard = lock();
    let code = TestCode::new();
    let (first_site, first_hook) = hook_at(&code, 0, original as *const () as usize);
    let held_site = code.0 as usize + 64;
    let (_, held_hook) = hook_at(&code, 64, held_site);
    let (later_site, later_hook) = hook_at(&code, 128, original as *const () as usize);
    let mut first = vec![first_hook];
    let mut middle = vec![held_hook];
    let mut later = vec![later_hook];
    first[0]
        .publication_busy
        .store(!track_busy, Ordering::Relaxed);
    let later_bytes = later[0].original;
    let middle_bytes = middle[0].original;
    let held = Held::new(held_site);
    let before = suspensions();
    {
        let mut groups = [
            Group::new(&mut first, true),
            Group::new(&mut middle, true),
            Group::new(&mut later, true),
        ];
        groups[1].track_busy = track_busy;
        IP_SCANS.with(|count| count.set(0));
        prefix(&mut groups, real_flush);
        assert_eq!(groups[0].outcome(), Some(&Ok(true)));
        assert_eq!(groups[1].outcome(), Some(&Ok(false)));
        assert_eq!(groups[2].outcome(), Some(&Ok(false)));
    }
    assert_eq!(
        IP_SCANS.with(std::cell::Cell::get),
        2,
        "one scan per reached family"
    );
    assert_eq!(first[0].publication_busy(), !track_busy);
    assert_eq!(middle[0].publication_busy(), track_busy);
    assert!(!later[0].publication_busy());
    assert_eq!(suspensions() - before, 1);
    assert_eq!(unsafe { invoke(first_site) }, 19);
    assert_eq!(
        unsafe { std::slice::from_raw_parts(held_site as *const u8, 16) },
        middle_bytes
    );
    assert_eq!(
        unsafe { std::slice::from_raw_parts(later_site as *const u8, 16) },
        later_bytes
    );
    held.release();
    let before = suspensions();
    {
        let mut groups = [
            Group::new(&mut first, true),
            Group::new(&mut middle, true),
            Group::new(&mut later, true),
        ];
        groups[1].track_busy = track_busy;
        prefix(&mut groups, real_flush);
        assert!(
            groups
                .iter()
                .all(|group| group.outcome() == Some(&Ok(true)))
        );
    }
    assert_eq!(suspensions() - before, 1);
    assert!(
        !middle[0].publication_busy(),
        "a recovered publication clears its prior busy site"
    );
    assert_eq!(
        first[0].publication_busy(),
        !track_busy,
        "untracked markers never reset"
    );
    assert_eq!(unsafe { invoke(later_site) }, 19);
    for family in [&mut first, &mut middle, &mut later] {
        assert_eq!(Hook::set_family_enabled(family, false), Ok(true));
    }
}

#[test]
fn attach_snapshot_and_preparation_refusals_leave_later_families_untouched() {
    let _guard = lock();
    for preparation in [false, true] {
        let code = TestCode::new();
        let (_, first_hook) = hook_at(&code, 0, original as *const () as usize);
        let (middle_site, middle_hook) = hook_at(&code, 64, original as *const () as usize);
        let (later_site, later_hook) = hook_at(&code, 128, original as *const () as usize);
        let mut first = vec![first_hook];
        let mut middle = vec![middle_hook];
        let mut later = vec![later_hook];
        if preparation {
            middle[0].site = 0;
        } else {
            unsafe { ptr::write((middle_site + 15) as *mut u8, 0xcc) };
        }
        let before = suspensions();
        {
            let mut groups = [
                Group::new(&mut first, true),
                Group::new(&mut middle, true),
                Group::new(&mut later, true),
            ];
            prefix(&mut groups, real_flush);
            assert_eq!(groups[0].outcome(), Some(&Ok(true)));
            assert!(groups[1].outcome().unwrap().is_err());
            if !preparation {
                assert_eq!(
                    groups[1].outcome().unwrap().as_ref().unwrap_err(),
                    BYTE_VERIFICATION_FAILURE
                );
            }
            assert_eq!(groups[2].outcome(), Some(&Ok(false)));
        }
        assert_eq!(suspensions() - before, 1);
        assert!(first[0].is_enabled());
        assert!(!middle[0].is_enabled() && !later[0].is_enabled());
        assert_eq!(
            unsafe { std::slice::from_raw_parts(later_site as *const u8, 16) },
            later[0].original
        );
        middle[0].site = middle_site;
        unsafe { ptr::write((middle_site + 15) as *mut u8, middle[0].original[15]) };
        let before = suspensions();
        {
            let mut groups = [
                Group::new(&mut first, true),
                Group::new(&mut middle, true),
                Group::new(&mut later, true),
            ];
            prefix(&mut groups, real_flush);
            assert!(
                groups
                    .iter()
                    .all(|group| group.outcome() == Some(&Ok(true)))
            );
        }
        assert_eq!(
            suspensions() - before,
            1,
            "retry batches all three families"
        );
        for family in [&mut first, &mut middle, &mut later] {
            assert_eq!(Hook::set_family_enabled(family, false), Ok(true));
        }
    }
}

#[test]
fn attach_later_flush_failure_rolls_back_every_written_family() {
    let _guard = lock();
    let code = TestCode::new();
    let (first_site, first_hook) = hook_at(&code, 0, original as *const () as usize);
    let (_, middle_hook) = hook_at(&code, 64, original as *const () as usize);
    let (later_site, later_hook) = hook_at(&code, 128, original as *const () as usize);
    let mut first = vec![first_hook];
    let mut middle = vec![middle_hook];
    let mut later = vec![later_hook];
    let before = suspensions();
    let mut flushes = 0;
    {
        let mut groups = [
            Group::new(&mut first, true),
            Group::new(&mut middle, true),
            Group::new(&mut later, true),
        ];
        prefix(&mut groups, || {
            flushes += 1;
            if flushes == 2 { Err(31) } else { real_flush() }
        });
        for group in &groups[..2] {
            assert!(
                group
                    .outcome()
                    .unwrap()
                    .as_ref()
                    .unwrap_err()
                    .starts_with("instruction-cache publication failed")
            );
        }
        assert_eq!(groups[2].outcome(), Some(&Ok(false)));
    }
    assert_eq!(suspensions() - before, 1);
    assert_eq!(flushes, 3);
    assert!(
        first
            .iter()
            .chain(&middle)
            .chain(&later)
            .all(|hook| !hook.is_enabled())
    );
    assert_eq!(unsafe { invoke(first_site) }, 7);
    assert_eq!(
        unsafe { std::slice::from_raw_parts(later_site as *const u8, 16) },
        later[0].original
    );
}

#[test]
fn attach_rollback_reopen_failure_keeps_executable_owners_for_detach() {
    let _guard = lock();
    let code = TestCode::new();
    let (first_site, first_bytes) = code.stub(0, original as *const () as usize);
    let (second_site, second_bytes) = code.stub(64, original as *const () as usize);
    let mut prior = 0;
    assert_ne!(
        unsafe { VirtualProtect(code.0, 4096, PAGE_EXECUTE_READ, &raw mut prior) },
        0
    );
    let make = |site, bytes| {
        vec![unsafe { Hook::new(site, callback as *const () as usize, bytes) }.unwrap()]
    };
    let mut first = make(first_site, first_bytes);
    let mut second = make(second_site, second_bytes);
    FAIL_REOPENS.set((2, 1));
    let mut flushes = 0;
    {
        let mut groups = [Group::new(&mut first, true), Group::new(&mut second, true)];
        prefix(&mut groups, || {
            flushes += 1;
            if flushes == 2 { Err(31) } else { real_flush() }
        });
        let message = groups[0].outcome().unwrap().as_ref().unwrap_err();
        assert!(
            message.contains("instruction-cache publication failed")
                && message.contains("rollback page preparation failed")
                && message.contains("executable storage retained")
        );
        assert!(
            groups[1]
                .outcome()
                .unwrap()
                .as_ref()
                .unwrap_err()
                .starts_with("instruction-cache publication failed")
        );
    }
    assert!(first[0].enabled && first[0].needs_flush);
    assert!(!second[0].is_enabled());
    assert_eq!(protection_at(first_site), PAGE_EXECUTE_READ);
    assert_eq!(unsafe { invoke(first_site) }, 19);
    for family in [&mut first, &mut second] {
        assert_eq!(Hook::set_family_enabled(family, false), Ok(true));
    }
    assert_eq!(unsafe { invoke(first_site) }, 7);
}
