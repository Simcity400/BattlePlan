use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32};
use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE};
use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, CREATE_SUSPENDED, THREAD_SUSPEND_RESUME};

pub(super) struct Job(OwnedHandle);

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: the job handle stays open through drop, including after the recorder has exited.
        unsafe {
            TerminateJobObject(self.0.as_raw_handle() as HANDLE, 1);
        }
    }
}

fn job() -> io::Result<OwnedHandle> {
    // SAFETY: both pointers may be null: no security attributes (so the handle is not inherited) and no name.
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle was just created and is owned by nothing else.
    let job = unsafe { OwnedHandle::from_raw_handle(raw.cast()) };
    // SAFETY: the structure is plain data for which all zeroes is a valid value.
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the job handle is open and the pointer and size describe the structure above.
    let set = unsafe { SetInformationJobObject(job.as_raw_handle() as HANDLE, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32) };
    if set == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}

fn resume(pid: u32) -> io::Result<()> {
    // SAFETY: a thread snapshot of the whole system takes no pointers.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the snapshot handle was just created and is owned by nothing else.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot.cast()) };
    // SAFETY: the structure is plain data for which all zeroes is a valid value; its size field is set before use.
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<THREADENTRY32>() as u32;
    let mut resumed = 0;
    // SAFETY: the snapshot handle is open and the entry is sized as the call requires.
    let mut more = unsafe { Thread32First(snapshot.as_raw_handle() as HANDLE, &raw mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == pid {
            // SAFETY: opening a thread by id takes no pointers; a null result is checked.
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
            if !thread.is_null() {
                // SAFETY: the thread handle was just opened with the right to resume it, and is closed once.
                unsafe {
                    if ResumeThread(thread) != u32::MAX {
                        resumed += 1;
                    }
                    CloseHandle(thread);
                }
            }
        }
        // SAFETY: as for the first entry.
        more = unsafe { Thread32Next(snapshot.as_raw_handle() as HANDLE, &raw mut entry) } != 0;
    }
    if resumed == 0 {
        return Err(io::Error::other(format!("the new process {pid} had no thread to resume")));
    }
    Ok(())
}

fn abandon(child: &mut Child, why: io::Error) -> io::Error {
    let _ = child.kill();
    let _ = child.wait();
    why
}

pub(super) fn spawn(command: &mut Command) -> io::Result<(Job, Child)> {
    let job = job()?;
    let mut child = command.creation_flags(CREATE_SUSPENDED).spawn()?;
    // SAFETY: both handles are open: the job is owned above and the process handle by the child.
    if unsafe { AssignProcessToJobObject(job.as_raw_handle() as HANDLE, child.as_raw_handle() as HANDLE) } == 0 {
        return Err(abandon(&mut child, io::Error::last_os_error()));
    }
    if let Err(why) = resume(child.id()) {
        return Err(abandon(&mut child, why));
    }
    Ok((Job(job), child))
}
