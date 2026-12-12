//! Public read-only Mach task identity plus birth-bound libproc signalling.
//! Foundation can reap a completed NSTask asynchronously, so a cached PID
//! must never be used to kill it.
use crate::devin_dispatch::runtime::{LiveEvidence, SystemEvidence};
use std::io;
#[derive(Clone, Copy)]
#[repr(C)]
pub(super) struct Token {
    values: [u32; 8],
}
unsafe extern "C" {
    fn mach_task_self() -> u32;
    fn task_name_for_pid(task: u32, pid: i32, name: *mut u32) -> i32;
    fn task_info(task: u32, flavor: u32, info: *mut i32, count: *mut u32) -> i32;
    fn mach_port_deallocate(task: u32, name: u32) -> i32;
    fn proc_signal_with_audittoken(token: *mut Token, signal: i32) -> i32;
}
impl Token {
    pub(super) fn capture(pid: i32) -> io::Result<Self> {
        let e = SystemEvidence::default();
        let owner = e.process(std::process::id() as i32).ok_or_else(refused)?;
        let process = e
            .process(pid)
            .filter(|p| {
                p.pid == pid
                    && pid > 0
                    && p.parent == owner.pid
                    && p.uid == owner.uid
                    && p.start != 0
            })
            .ok_or_else(refused)?;
        let token = read(pid)?;
        if token.values[5] != pid as u32
            || token.values[1] != owner.uid
            || token.values[7] == 0
            || e.process(pid) != Some(process)
        {
            return Err(refused());
        }
        Ok(token)
    }
    pub(super) fn kill(&self) -> io::Result<()> {
        let mut token = *self;
        // SAFETY: token is the exact audit token read from this owned child's
        // task-name right. libproc checks PID version atomically with signal
        // delivery; this cannot target a recycled PID.
        if unsafe { proc_signal_with_audittoken(&mut token, libc::SIGKILL) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            Ok(())
        } else {
            Err(error)
        }
    }
}
fn refused() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "The owned Devin task identity could not be captured",
    )
}
fn read(pid: i32) -> io::Result<Token> {
    let mut name = 0;
    let mut token = Token { values: [0; 8] };
    let mut count = 8;
    // SAFETY: all buffers are initialized and correctly sized for the public
    // Mach ABI (TASK_AUDIT_TOKEN=15, eight integer_t words). We request only
    // the task-name read right and release that send right on every path.
    unsafe {
        let task = mach_task_self();
        if task_name_for_pid(task, pid, &mut name) != 0 {
            return Err(refused());
        }
        let result = task_info(name, 15, token.values.as_mut_ptr().cast(), &mut count);
        mach_port_deallocate(task, name);
        if result != 0 || count != 8 {
            return Err(refused());
        }
    }
    Ok(token)
}
