// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Tiny built-in ring-3 programs (position-independent machine code),
//! used until the ELF loader and initrd arrive in M6.

use core::arch::global_asm;

macro_rules! programs {
    ($($name:ident),* $(,)?) => {
        unsafe extern "C" {
            $(
                #[allow(dead_code)]
                static ${concat(up_, $name, _start)}: u8;
                #[allow(dead_code)]
                static ${concat(up_, $name, _end)}: u8;
            )*
        }
        $(
            #[allow(dead_code)]
            pub fn $name() -> &'static [u8] {
                // SAFETY: start/end symbols delimit bytes in .rodata.
                unsafe {
                    let s = &raw const ${concat(up_, $name, _start)};
                    let e = &raw const ${concat(up_, $name, _end)};
                    core::slice::from_raw_parts(s, e as usize - s as usize)
                }
            }
        )*
    };
}

programs!(
    hello,
    busy,
    spin,
    read_kernel,
    exec_kernel,
    write_code,
    privileged,
    bad_pointers,
    sleeper
);

global_asm!(
    ".pushsection .rodata.user_programs, \"a\"",
    // write(1, msg, len); exit(0)
    ".global up_hello_start",
    "up_hello_start:",
    "    mov eax, 1",
    "    mov edi, 1",
    "    lea rsi, [rip + up_hello_msg]",
    "    lea rdx, [rip + up_hello_end]",
    "    sub rdx, rsi",
    "    syscall",
    "    xor eax, eax",
    "    xor edi, edi",
    "    syscall",
    "up_hello_msg: .ascii \"[user] Hello from ring 3!\\n\"",
    ".global up_hello_end",
    "up_hello_end:",
    // Busy loop with no syscalls (only the timer can preempt it); exit(7).
    ".global up_busy_start",
    "up_busy_start:",
    "    mov rcx, 100000000",
    "up_busy_loop:",
    "    dec rcx",
    "    jnz up_busy_loop",
    "    xor eax, eax",
    "    mov edi, 7",
    "    syscall",
    ".global up_busy_end",
    "up_busy_end:",
    // Endless loop with no syscalls: only `kill` (via the timer) stops it.
    ".global up_spin_start",
    "up_spin_start:",
    "up_spin_loop:",
    "    jmp up_spin_loop",
    ".global up_spin_end",
    "up_spin_end:",
    // Read kernel memory -> #PF, process killed.
    ".global up_read_kernel_start",
    "up_read_kernel_start:",
    "    movabs rax, 0xffffffff80000000",
    "    mov rax, [rax]",
    "    ud2",
    ".global up_read_kernel_end",
    "up_read_kernel_end:",
    // Jump into kernel code -> #PF (supervisor page), process killed.
    ".global up_exec_kernel_start",
    "up_exec_kernel_start:",
    "    movabs rax, 0xffffffff80001000",
    "    jmp rax",
    ".global up_exec_kernel_end",
    "up_exec_kernel_end:",
    // Write to its own read-only code page -> #PF.
    ".global up_write_code_start",
    "up_write_code_start:",
    "    lea rax, [rip + up_write_code_start]",
    "    mov byte ptr [rax], 0x90",
    "    ud2",
    ".global up_write_code_end",
    "up_write_code_end:",
    // Privileged instruction -> #GP.
    ".global up_privileged_start",
    "up_privileged_start:",
    "    cli",
    "    ud2",
    ".global up_privileged_end",
    "up_privileged_end:",
    // Bad syscall arguments must return errors, not crash. exit(0) if all
    // results are right, otherwise exit(n) naming the failed check.
    ".global up_bad_pointers_start",
    "up_bad_pointers_start:",
    "    mov eax, 1", // write(1, kernel addr, 16)
    "    mov edi, 1",
    "    movabs rsi, 0xffffffff80000000",
    "    mov edx, 16",
    "    syscall",
    "    mov edi, 1",
    "    cmp rax, -14",
    "    jne up_bad_fail",
    "    mov eax, 1", // write(1, unmapped user addr, 4)
    "    mov edi, 1",
    "    mov esi, 0x1000",
    "    mov edx, 4",
    "    syscall",
    "    mov edi, 2",
    "    cmp rax, -14",
    "    jne up_bad_fail",
    "    mov eax, 1", // write(1, wraps around, 32)
    "    mov edi, 1",
    "    mov rsi, -8",
    "    mov edx, 32",
    "    syscall",
    "    mov edi, 3",
    "    cmp rax, -14",
    "    jne up_bad_fail",
    "    mov eax, 1", // write(7, ...) bad fd
    "    mov edi, 7",
    "    lea rsi, [rip + up_bad_pointers_start]",
    "    mov edx, 1",
    "    syscall",
    "    mov edi, 4",
    "    cmp rax, -9",
    "    jne up_bad_fail",
    "    mov eax, 99", // unknown syscall
    "    syscall",
    "    mov edi, 5",
    "    cmp rax, -38",
    "    jne up_bad_fail",
    "    mov eax, 2", // read(0, read-only code page, 1)
    "    xor edi, edi",
    "    lea rsi, [rip + up_bad_pointers_start]",
    "    mov edx, 1",
    "    syscall",
    "    mov edi, 6",
    "    cmp rax, -14",
    "    jne up_bad_fail",
    "    xor edi, edi",
    "up_bad_fail:",
    "    xor eax, eax",
    "    syscall",
    ".global up_bad_pointers_end",
    "up_bad_pointers_end:",
    // sleep_ms(50); exit(0)
    ".global up_sleeper_start",
    "up_sleeper_start:",
    "    mov eax, 6",
    "    mov edi, 50",
    "    syscall",
    "    xor eax, eax",
    "    xor edi, edi",
    "    syscall",
    ".global up_sleeper_end",
    "up_sleeper_end:",
    ".popsection",
);
