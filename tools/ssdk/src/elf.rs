// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Is a file a Sefar OS program? What the system's loader expects
//! (kernel/src/elf.rs): a static x86-64 executable at a fixed address,
//! no part both writable and executable (W^X), and the ELF note "Sefar"
//! (type 1), without which the system runs it as a Linux program. A program
//! linked without the SDK's settings may still link, then fail on the
//! machine in ways that are hard to trace: ssdk checks it here instead.

/// The newest program ABI (the note's value) this SDK makes.
pub const ABI: u32 = 1;

/// The lowest address of a program (`user.ld`).
const BASE: u64 = 0x40_0000;

pub struct Info {
    /// The program ABI its note gives.
    pub abi: u32,
}

pub fn check(d: &[u8]) -> Result<Info, String> {
    if d.len() < 64 || &d[..4] != b"\x7fELF" {
        return Err("not an ELF file".into());
    }
    if d[4] != 2 || d[5] != 1 {
        return Err("not a 64-bit, little-endian ELF file".into());
    }
    if u16_at(d, 18) != 62 {
        return Err("not made for x86-64".into());
    }
    if u16_at(d, 16) != 2 {
        return Err(
            "not an executable at a fixed address (ELF type EXEC): build it with ssdk build".into(),
        );
    }
    let entry = u64_at(d, 24);
    let phoff = u64_at(d, 32) as usize;
    let (phentsize, phnum) = (u16_at(d, 54) as usize, u16_at(d, 56) as usize);
    let end = phnum
        .checked_mul(phentsize)
        .and_then(|n| n.checked_add(phoff));
    if phentsize < 56 || phnum == 0 || end.is_none_or(|e| e > d.len()) {
        return Err("its program headers are missing or cut".into());
    }
    let (mut abi, mut entry_ok, mut lowest) = (None, false, u64::MAX);
    for i in 0..phnum {
        let p = &d[phoff + i * phentsize..];
        let (ty, flags) = (u32_at(p, 0), u32_at(p, 4));
        let (off, vaddr, filesz, memsz) =
            (u64_at(p, 8), u64_at(p, 16), u64_at(p, 32), u64_at(p, 40));
        match ty {
            1 => {
                if flags & 2 != 0 && flags & 1 != 0 {
                    return Err(format!(
                        "the part at {vaddr:#x} is both writable and executable (Sefar OS refuses W^X breaks)"
                    ));
                }
                lowest = lowest.min(vaddr);
                if flags & 1 != 0 && entry >= vaddr && entry - vaddr < memsz {
                    entry_ok = true;
                }
            }
            2 => return Err("it is linked dynamically: Sefar OS programs are static".into()),
            3 => {
                return Err(
                    "it asks for a program loader (PT_INTERP): Sefar OS programs are static".into(),
                );
            }
            4 => {
                let note = usize::try_from(off)
                    .ok()
                    .zip(usize::try_from(filesz).ok())
                    .and_then(|(o, n)| d.get(o..o.checked_add(n)?));
                let Some(note) = note else {
                    return Err("a note lies outside the file".into());
                };
                abi = abi.or(sefar_note(note));
            }
            _ => {}
        }
    }
    if lowest < BASE {
        return Err(format!(
            "it loads at {lowest:#x}, below {BASE:#x}: the SDK's link script was not used"
        ));
    }
    if !entry_ok {
        return Err(format!("its start ({entry:#x}) is not in executable code"));
    }
    let abi = abi.ok_or(
        "it has no \"Sefar\" note, so the system would run it as a Linux program: does it \
         start with sefar_sdk::main!?",
    )?;
    if abi > ABI {
        return Err(format!(
            "it is made for program ABI {abi}; this SDK knows {ABI}"
        ));
    }
    Ok(Info { abi })
}

/// The value of the note "Sefar" (type 1) in a note area, if there.
fn sefar_note(mut n: &[u8]) -> Option<u32> {
    while n.len() >= 12 {
        let (namesz, descsz, ty) = (u32_at(n, 0) as usize, u32_at(n, 4) as usize, u32_at(n, 8));
        let name_end = 12usize.checked_add(namesz)?;
        let desc = 12 + namesz.next_multiple_of(4);
        let next = desc.checked_add(descsz.next_multiple_of(4))?;
        if name_end > n.len() {
            return None;
        }
        // "OpenOS": the note of programs built before 0.80 (old name).
        if ty == 1
            && matches!(&n[12..name_end], b"Sefar\0" | b"OpenOS\0")
            && descsz >= 4
            && desc + 4 <= n.len()
        {
            return Some(u32_at(n, desc));
        }
        n = n.get(next..)?;
    }
    None
}

fn u16_at(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([d[o], d[o + 1]])
}

fn u32_at(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

fn u64_at(d: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(d[o..o + 8].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file with the header and program headers `phs` (type, flags,
    /// vaddr, memsz), and the note `note` at the end of the file.
    fn file(ty: u16, entry: u64, phs: &[(u32, u32, u64, u64)], note: &[u8]) -> Vec<u8> {
        let mut d = vec![0u8; 64];
        d[..4].copy_from_slice(b"\x7fELF");
        d[4] = 2;
        d[5] = 1;
        d[16..18].copy_from_slice(&ty.to_le_bytes());
        d[18..20].copy_from_slice(&62u16.to_le_bytes());
        d[24..32].copy_from_slice(&entry.to_le_bytes());
        d[32..40].copy_from_slice(&64u64.to_le_bytes());
        d[54..56].copy_from_slice(&56u16.to_le_bytes());
        d[56..58].copy_from_slice(&(phs.len() as u16).to_le_bytes());
        let note_off = 64 + 56 * phs.len() as u64;
        for &(t, flags, vaddr, memsz) in phs {
            let mut p = vec![0u8; 56];
            p[0..4].copy_from_slice(&t.to_le_bytes());
            p[4..8].copy_from_slice(&flags.to_le_bytes());
            if t == 4 {
                p[8..16].copy_from_slice(&note_off.to_le_bytes());
                p[32..40].copy_from_slice(&(note.len() as u64).to_le_bytes());
            }
            p[16..24].copy_from_slice(&vaddr.to_le_bytes());
            p[40..48].copy_from_slice(&memsz.to_le_bytes());
            d.extend(p);
        }
        d.extend(note);
        d
    }

    fn note(name: &[u8], ty: u32, value: u32) -> Vec<u8> {
        let mut n = Vec::new();
        n.extend((name.len() as u32).to_le_bytes());
        n.extend(4u32.to_le_bytes());
        n.extend(ty.to_le_bytes());
        n.extend(name);
        while n.len() % 4 != 0 {
            n.push(0);
        }
        n.extend(value.to_le_bytes());
        n
    }

    const TEXT: (u32, u32, u64, u64) = (1, 5, 0x40_0000, 0x1000);
    const DATA: (u32, u32, u64, u64) = (1, 6, 0x40_2000, 0x1000);
    const NOTE: (u32, u32, u64, u64) = (4, 4, 0x40_1000, 0x18);

    #[test]
    fn a_good_program() {
        let n = note(b"Sefar\0", 1, 1);
        let d = file(2, 0x40_0000, &[TEXT, DATA, NOTE], &n);
        assert_eq!(check(&d).unwrap().abi, 1);
        // Another note before ours.
        let mut two = note(b"GNU\0", 3, 7);
        two.extend(&n);
        assert!(check(&file(2, 0x40_0000, &[TEXT, NOTE], &two)).is_ok());
    }

    #[test]
    fn bad_programs() {
        let n = note(b"Sefar\0", 1, 1);
        let cases: [(Vec<u8>, &str); 9] = [
            (b"#!/bin/sh\n".to_vec(), "not an ELF"),
            (file(3, 0x40_0000, &[TEXT, NOTE], &n), "fixed address"),
            (file(2, 0x40_0000, &[TEXT, DATA], &[]), "no \"Sefar\" note"),
            (
                file(2, 0x40_0000, &[TEXT, NOTE], &note(b"Linux\0", 1, 1)),
                "no \"Sefar\" note",
            ),
            (
                file(2, 0x40_0000, &[TEXT, NOTE], &note(b"Sefar\0", 1, 2)),
                "ABI 2",
            ),
            (
                file(2, 0x40_0000, &[(1, 7, 0x40_0000, 0x1000), NOTE], &n),
                "W^X",
            ),
            (
                file(2, 0x40_0000, &[TEXT, (3, 4, 0x40_1000, 0x1c), NOTE], &n),
                "static",
            ),
            (
                file(2, 0x20_0000, &[(1, 5, 0x20_0000, 0x1000), NOTE], &n),
                "below",
            ),
            (
                file(2, 0x40_2000, &[TEXT, DATA, NOTE], &n),
                "not in executable code",
            ),
        ];
        for (d, want) in cases {
            let e = check(&d).err().unwrap();
            assert!(e.contains(want), "{e} (wanted {want})");
        }
    }

    #[test]
    fn cut_files_are_refused_without_panicking() {
        let d = file(2, 0x40_0000, &[TEXT, DATA, NOTE], &note(b"Sefar\0", 1, 1));
        for len in 0..d.len() {
            let _ = check(&d[..len]);
        }
    }
}
