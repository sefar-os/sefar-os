#!/usr/bin/env python3
# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0
"""Check the actual initrd and each deferred executable against the staging tree."""
import argparse
from pathlib import Path
import subprocess
import tempfile

CHECK = r"""
extern crate alloc;
mod inflate;
use std::{env,fs,path::Path};
fn main(){
    let args:Vec<_>=env::args().collect();
    let packed=fs::read(&args[1]).unwrap();
    let (_,offset)=inflate::member(&packed,&mut |_|Ok(())).unwrap();
    let mut remaining=&packed[offset..];
    let mut seen=std::collections::BTreeSet::new();
    while !remaining.is_empty(){
        let (name,size,parts,span)=inflate::program_parts(remaining).unwrap();
        assert!(inflate::program_parts(&remaining[..span-1]).is_err());
        if parts.len()>1 {
            assert!(inflate::program_parts(&remaining[parts[0].len()..]).is_err());
        }
        let expected=fs::read(Path::new(&args[2]).join("bin").join(name)).unwrap();
        let mut n=0;
        assert!(seen.insert(name));
        for member in parts {
        let (_,piece,end)=inflate::program_header(member).unwrap();

        for cut in (0..25+name.len()).chain([end-1]){
            assert!(inflate::program_header(&member[..cut]).is_err());
        }
        let mut changed=member.to_vec();
        changed[24]^=1;
        assert!(inflate::program_header(&changed).is_err());
        changed[24]^=1;
        changed[end-8]^=1;
        assert!(inflate::member(&changed,&mut |_| Ok(())).is_err());
        let (decoded,consumed)=inflate::member(member,&mut |part|{
            assert!(expected[n..].starts_with(part));n+=part.len();Ok(())
        }).unwrap();
        assert_eq!((piece,end),(decoded as usize,consumed));
        }
        assert_eq!((n,size),(expected.len(),expected.len()));
        println!("PASS {name} {n} bytes");
        remaining=&remaining[span..];
    }
    assert!(!seen.is_empty());
    let browser=Path::new(&args[2]).join("bin/sefar-browser").exists();
    assert_eq!(browser,seen.contains("sefar-browser"));
}
"""

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("initrd", type=Path)
parser.add_argument("stage", type=Path)
args = parser.parse_args()
with tempfile.TemporaryDirectory() as d:
    root = Path(d)
    src = Path(__file__).resolve().parents[1] / "kernel/src/fs/inflate.rs"
    (root / "inflate.rs").write_bytes(src.read_bytes())
    (root / "check.rs").write_text(CHECK)
    exe = root / "check"
    subprocess.run(["rustc", "--edition=2024", "-O", root / "check.rs", "-o", exe], check=True)
    subprocess.run([exe, args.initrd, args.stage], check=True)
