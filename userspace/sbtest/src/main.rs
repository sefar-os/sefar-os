// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Sandbox self-test (run by the kernel tests). Exits 0, or the number of
//! the first check that failed.
#![no_std]
#![no_main]
use libsefar::{self as os, Errno, cap, entry, o};

entry!(main);

const EACCES: Errno = Errno(13);

fn crypto_ok() -> bool {
    use os::crypto::{Hmac, hex, pbkdf2_sha256, sha256};
    // FIPS 180-4, RFC 4231 (cases 1-2) and RFC 7914 §11 vectors
    hex(&sha256(b"")) == "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        && hex(&sha256(b"abc"))
            == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        && hex(&sha256(
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
        )) == "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        && hex(&Hmac::new(&[0x0b; 20]).mac(b"Hi There"))
            == "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        && hex(&Hmac::new(b"Jefe").mac(b"what do ya want for nothing?"))
            == "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        && hex(&pbkdf2_sha256(b"password", b"salt", 1))
            == "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        && hex(&pbkdf2_sha256(b"password", b"salt", 4096))
            == "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a"
}

fn main(args: &[&str]) -> i32 {
    // Optional fixture on the disposable FAT test disk. No user app is installed.
    const ID: &str = "org.sefar.check";
    const PATH: &str = "/disk/apps/org.sefar.check/program";
    if args.first() == Some(&ID) {
        if os::open("/disk/HOST.TXT", o::READ) != Err(EACCES) {
            return 21;
        }
        // Messages go out, and nothing comes in.
        if os::write(1, b"limits: a message\n").is_err()
            || os::read(1, &mut [0]).is_ok()
            || os::read(0, &mut [0]).is_ok()
        {
            return 28;
        }
        // The language and the colours: read, never written.
        if os::open("/disk/desktop.cfg", o::READ) == Err(EACCES)
            || os::open("/disk/desktop.cfg", o::WRITE | o::CREATE) != Err(EACCES)
        {
            return 27;
        }
        if os::open("/tmp/not-allowed", o::WRITE | o::CREATE) != Err(EACCES) {
            return 22;
        }
        if os::spawn("/bin/hello", &["hello"], os::INHERIT, os::INHERIT) != Err(EACCES) {
            return 23;
        }
        return match os::socket(os::SOCK_TCP) {
            Err(EACCES) => 0,
            Ok(_) => 1,
            _ => 24,
        };
    }
    if args.contains(&"--limits") {
        if os::open("/disk/HOST.TXT", o::READ).is_err() {
            return 25;
        }
        for (mask, expected) in [(0, 0), (cap::NET, 1), (0, 0)] {
            let result = os::spawn_limited(PATH, ID, mask | cap::FS_WRITE).and_then(os::wait);
            os::println!("limits result {:?}", result);
            if result != Ok(expected) {
                return 26;
            }
        }
        os::println!("LIMITS PASS");
        return 0;
    }
    // 100: password-hashing primitives match the published test vectors
    if !crypto_ok() {
        return 100;
    }
    let _ = os::mkdir("/tmp/sb");
    // 1: start sandboxed: may write only under /tmp/sb, no network/spawn/display.
    if os::sandbox(cap::FS_WRITE, &["/tmp/sb"]) != Ok(cap::FS_WRITE) {
        return 1;
    }
    // 2-3: writes inside are fine, outside are refused
    let Ok(fd) = os::open("/tmp/sb/ok.txt", o::WRITE | o::CREATE) else {
        return 2;
    };
    let _ = os::write(fd, b"inside");
    let _ = os::close(fd);
    if os::open("/tmp/outside.txt", o::WRITE | o::CREATE) != Err(EACCES) {
        return 3;
    }
    // 4: no escaping with ".." or prefix tricks
    if os::open("/tmp/sb/../x.txt", o::WRITE | o::CREATE) != Err(EACCES) {
        return 4;
    }
    if os::open("/tmp/sbx", o::WRITE | o::CREATE) != Err(EACCES) {
        return 4;
    }
    // 5: the sandbox root itself cannot be removed, nor files elsewhere
    if os::unlink("/tmp/sb") != Err(EACCES) || os::mkdir("/tmp/new") != Err(EACCES) {
        return 5;
    }
    // 6: reading is still allowed
    if os::open("/etc/motd", o::READ).is_err() {
        return 6;
    }
    // 7-9: capabilities that were dropped
    if os::socket(os::SOCK_TCP) != Err(EACCES) || os::ping(0x0A00_0202, 1, 100) != Err(EACCES) {
        return 7;
    }
    if os::spawn("/bin/hello", &["hello"], os::INHERIT, os::INHERIT) != Err(EACCES) {
        return 8;
    }
    if os::fb_acquire().is_ok() {
        return 9;
    }
    // 14: installing the system on a disk is refused to a sandboxed
    // program (even root), before any disk is looked at
    if os::install(0, 0, true) != Err(Errno(1)) {
        return 14;
    }
    // 15: owner and mode are changes like any other: inside its folder only
    if os::chmod("/tmp/sb/ok.txt", 0o600).is_err()
        || os::chmod("/tmp", 0o777) != Err(EACCES)
        || os::chown("/tmp", 0) != Err(EACCES)
        || os::chmod("/disk/secrets", 0o777) != Err(EACCES)
    {
        return 15;
    }
    // 16: a terminal's Ctrl+C ends nobody else's programs
    let Ok((keys, screen)) = os::pty_open(80, 24) else {
        return 16;
    };
    if os::pty_leader(keys, 1).is_ok() || os::pty_leader(keys, os::getpid()).is_err() {
        return 16;
    }
    let _ = (os::close(keys), os::close(screen));
    // 17: a length that cannot be rounded up is an error, not an overflow
    if os::raw_syscall(68, [0, u64::MAX, 0, 0, 0, 0]) != -22
        || os::raw_syscall(351, [0, u64::MAX, 4096, 1, 0, 0]) != -22
        || os::raw_syscall(351, [0, 4096, u64::MAX, 1, 0, 0]) != -22
    {
        return 17;
    }
    // 10: cannot widen: other roots, or capabilities back
    if os::sandbox(u64::MAX, &["/"]) != Err(EACCES)
        || os::sandbox(u64::MAX, &[]) != Ok(cap::FS_WRITE)
    {
        return 10;
    }
    // 11: can narrow further, then lose writing completely
    if os::sandbox(u64::MAX, &["/tmp/sb/deeper"]).is_err()
        || os::open("/tmp/sb/ok.txt", o::WRITE).is_ok()
    {
        return 11;
    }
    if os::sandbox(0, &[]) != Ok(0) || os::mkdir("/tmp/sb/deeper/x") != Err(EACCES) {
        return 12;
    }
    // 13: the console is a device, not a file: still writable
    if os::write(1, b"sbtest: all sandbox checks passed\n").is_err() {
        return 13;
    }
    0
}
