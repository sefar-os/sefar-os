//! Numbers for the Sefar PAL. No host syscall numbers enter this interface.
macro_rules! sefar_abi {
    (core { $($core:ident = $id:literal,)* } posix { $($name:ident = $num:literal,)* }) => {
        $(pub const $core: usize = $id;)*
        $(pub const $name: usize = $num;)*
    };
}
include!("abi.rs");
pub const SCHED_YIELD: usize = YIELD;

// Unimplemented PAL methods must never alias an unrelated native call.
macro_rules! unsupported {
    ($($name:ident,)*) => { $(pub const $name: usize = usize::MAX;)* };
}
unsupported! {
    BRK,
    CLOCK_SETTIME,
    EXECVE,
    EXECVEAT,
    FALLOCATE,
    FCHMODAT,
    FCHOWNAT,
    FLOCK,
    GETGROUPS,
    GETITIMER,
    GETPGID,
    GETPRIORITY,
    GETRESGID,
    GETRESUID,
    GETSID,
    LINKAT,
    MKNODAT,
    MLOCK,
    MLOCKALL,
    MSYNC,
    MUNLOCK,
    MUNLOCKALL,
    PTRACE,
    RENAMEAT2,
    RT_SIGPENDING,
    RT_SIGQUEUEINFO,
    RT_SIGTIMEDWAIT,
    SETGROUPS,
    SETITIMER,
    SETPGID,
    SETPRIORITY,
    SETRESGID,
    SETRESUID,
    SETRLIMIT,
    SETSID,
    SHUTDOWN,
    SYMLINKAT,
    SYNC,
    TIMERFD_CREATE,
    TIMERFD_GETTIME,
    TIMERFD_SETTIME,
    TIMER_CREATE,
    TIMER_DELETE,
    TIMER_GETTIME,
    TIMER_SETTIME,
    TIMES,
}
