//! Direct x86-64 Sefar ABI for relibc. Unsupported PAL methods return ENOSYS.
#![no_std]

#[macro_use]
pub mod macros;
pub mod nr;

#[inline(always)]
unsafe fn raw(n: usize, a: [usize; 6]) -> usize {
    if n == usize::MAX {
        return (-38isize) as usize;
    }
    let mut r = n;
    // SAFETY: the Sefar system call ABI (rax, rdi, rsi, rdx, r10, r8, r9).
    unsafe {
        core::arch::asm!("syscall",
            inout("rax") r,
            in("rdi") a[0], in("rsi") a[1], in("rdx") a[2],
            in("r10") a[3], in("r8") a[4], in("r9") a[5],
            out("rcx") _, out("r11") _,
            options(nostack));
    }
    r
}

macro_rules! entry {
    ($name:ident ($($a:ident),*) => [$($v:expr),*]) => {
        #[inline(always)]
        pub unsafe fn $name(n: usize $(, $a: usize)*) -> usize {
            unsafe { raw(n, [$($v),*]) }
        }
    };
}

entry!(syscall0() => [0, 0, 0, 0, 0, 0]);
entry!(syscall1(a1) => [a1, 0, 0, 0, 0, 0]);
entry!(syscall2(a1, a2) => [a1, a2, 0, 0, 0, 0]);
entry!(syscall3(a1, a2, a3) => [a1, a2, a3, 0, 0, 0]);
entry!(syscall4(a1, a2, a3, a4) => [a1, a2, a3, a4, 0, 0]);
entry!(syscall5(a1, a2, a3, a4, a5) => [a1, a2, a3, a4, a5, 0]);
entry!(syscall6(a1, a2, a3, a4, a5, a6) => [a1, a2, a3, a4, a5, a6]);
