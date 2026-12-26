// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The AML opcodes and what follows each one, as data.
//!
//! Opcode values and argument lists are taken from ACPICA's `amlcode.h` and
//! `acopcode.h` (the reference implementation, BSD-3-Clause OR GPL-2.0),
//! not from memory; a test checks that every opcode listed there is here.

/// What follows an opcode in the byte stream (ACPICA's `ARGP_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arg {
    /// PkgLength: the rest of the object lies within it.
    PkgLength,
    /// A NameString that names the new object (`ARGP_NAME`).
    Name,
    /// A NameString that refers to an object (`ARGP_NAMESTRING`).
    NameString,
    TermArg,
    /// SuperName or NullName (where a result is stored).
    Target,
    SuperName,
    SimpleName,
    Byte,
    Word,
    DWord,
    QWord,
    /// NUL-terminated ASCII.
    CharList,
    /// Raw bytes to the end of the package.
    ByteList,
    /// Data objects to the end of the package.
    DataObjList,
    /// Terms to the end of the package.
    TermList,
    /// Named objects to the end of the package (same as TermList here).
    ObjList,
    FieldList,
    /// A data object (`Name`'s value).
    DataObj,
}

use Arg::*;

/// One opcode: its value (0x5bXX for extended ones), name and arguments.
#[derive(Debug)]
pub struct Op {
    pub code: u16,
    pub name: &'static str,
    pub args: &'static [Arg],
    /// Run by this interpreter; `false` means "recognised, not supported":
    /// a method using it stops with an error instead of misbehaving.
    pub supported: bool,
}

const fn op(code: u16, name: &'static str, args: &'static [Arg]) -> Op {
    Op {
        code,
        name,
        args,
        supported: true,
    }
}

const fn unsupported(code: u16, name: &'static str, args: &'static [Arg]) -> Op {
    Op {
        code,
        name,
        args,
        supported: false,
    }
}

pub const OPS: &[Op] = &[
    op(0x00, "Zero", &[]),
    op(0x01, "One", &[]),
    op(0x06, "Alias", &[NameString, Name]),
    op(0x08, "Name", &[Name, DataObj]),
    op(0x0a, "BytePrefix", &[Byte]),
    op(0x0b, "WordPrefix", &[Word]),
    op(0x0c, "DWordPrefix", &[DWord]),
    op(0x0d, "StringPrefix", &[CharList]),
    op(0x0e, "QWordPrefix", &[QWord]),
    op(0x10, "Scope", &[PkgLength, Name, TermList]),
    op(0x11, "Buffer", &[PkgLength, TermArg, ByteList]),
    op(0x12, "Package", &[PkgLength, Byte, DataObjList]),
    op(0x13, "VarPackage", &[PkgLength, TermArg, DataObjList]),
    op(0x14, "Method", &[PkgLength, Name, Byte, TermList]),
    op(0x15, "External", &[Name, Byte, Byte]),
    // 0x60-0x67 Local0-7 and 0x68-0x6e Arg0-6: no arguments.
    op(0x60, "Local0", &[]),
    op(0x61, "Local1", &[]),
    op(0x62, "Local2", &[]),
    op(0x63, "Local3", &[]),
    op(0x64, "Local4", &[]),
    op(0x65, "Local5", &[]),
    op(0x66, "Local6", &[]),
    op(0x67, "Local7", &[]),
    op(0x68, "Arg0", &[]),
    op(0x69, "Arg1", &[]),
    op(0x6a, "Arg2", &[]),
    op(0x6b, "Arg3", &[]),
    op(0x6c, "Arg4", &[]),
    op(0x6d, "Arg5", &[]),
    op(0x6e, "Arg6", &[]),
    op(0x70, "Store", &[TermArg, SuperName]),
    op(0x71, "RefOf", &[SimpleName]),
    op(0x72, "Add", &[TermArg, TermArg, Target]),
    op(0x73, "Concatenate", &[TermArg, TermArg, Target]),
    op(0x74, "Subtract", &[TermArg, TermArg, Target]),
    op(0x75, "Increment", &[SuperName]),
    op(0x76, "Decrement", &[SuperName]),
    op(0x77, "Multiply", &[TermArg, TermArg, Target]),
    op(0x78, "Divide", &[TermArg, TermArg, Target, Target]),
    op(0x79, "ShiftLeft", &[TermArg, TermArg, Target]),
    op(0x7a, "ShiftRight", &[TermArg, TermArg, Target]),
    op(0x7b, "And", &[TermArg, TermArg, Target]),
    op(0x7c, "NAnd", &[TermArg, TermArg, Target]),
    op(0x7d, "Or", &[TermArg, TermArg, Target]),
    op(0x7e, "NOr", &[TermArg, TermArg, Target]),
    op(0x7f, "XOr", &[TermArg, TermArg, Target]),
    op(0x80, "Not", &[TermArg, Target]),
    op(0x81, "FindSetLeftBit", &[TermArg, Target]),
    op(0x82, "FindSetRightBit", &[TermArg, Target]),
    op(0x83, "DerefOf", &[SuperName]),
    op(0x84, "ConcatenateResTemplate", &[TermArg, TermArg, Target]),
    op(0x85, "Mod", &[TermArg, TermArg, Target]),
    op(0x86, "Notify", &[SuperName, TermArg]),
    op(0x87, "SizeOf", &[SuperName]),
    op(0x88, "Index", &[TermArg, TermArg, Target]),
    op(
        0x89,
        "Match",
        &[TermArg, Byte, TermArg, Byte, TermArg, TermArg],
    ),
    op(0x8a, "CreateDWordField", &[TermArg, TermArg, Name]),
    op(0x8b, "CreateWordField", &[TermArg, TermArg, Name]),
    op(0x8c, "CreateByteField", &[TermArg, TermArg, Name]),
    op(0x8d, "CreateBitField", &[TermArg, TermArg, Name]),
    op(0x8e, "ObjectType", &[SimpleName]),
    op(0x8f, "CreateQWordField", &[TermArg, TermArg, Name]),
    op(0x90, "LAnd", &[TermArg, TermArg]),
    op(0x91, "LOr", &[TermArg, TermArg]),
    op(0x92, "LNot", &[TermArg]),
    op(0x93, "LEqual", &[TermArg, TermArg]),
    op(0x94, "LGreater", &[TermArg, TermArg]),
    op(0x95, "LLess", &[TermArg, TermArg]),
    op(0x96, "ToBuffer", &[TermArg, Target]),
    op(0x97, "ToDecimalString", &[TermArg, Target]),
    op(0x98, "ToHexString", &[TermArg, Target]),
    op(0x99, "ToInteger", &[TermArg, Target]),
    op(0x9c, "ToString", &[TermArg, TermArg, Target]),
    op(0x9d, "CopyObject", &[TermArg, SimpleName]),
    op(0x9e, "Mid", &[TermArg, TermArg, TermArg, Target]),
    op(0x9f, "Continue", &[]),
    op(0xa0, "If", &[PkgLength, TermArg, TermList]),
    op(0xa1, "Else", &[PkgLength, TermList]),
    op(0xa2, "While", &[PkgLength, TermArg, TermList]),
    op(0xa3, "Noop", &[]),
    op(0xa4, "Return", &[TermArg]),
    op(0xa5, "Break", &[]),
    unsupported(0xa9, "Comment", &[Byte]),
    op(0xcc, "BreakPoint", &[]),
    op(0xff, "Ones", &[]),
    // Extended opcodes (0x5b prefix).
    op(0x5b01, "Mutex", &[Name, Byte]),
    op(0x5b02, "Event", &[Name]),
    // ShiftRightBit / ShiftLeftBit are ACPI 1.0 leftovers no table uses.
    unsupported(0x5b10, "ShiftRightBit", &[]),
    unsupported(0x5b11, "ShiftLeftBit", &[]),
    op(0x5b12, "CondRefOf", &[SimpleName, Target]),
    op(0x5b13, "CreateField", &[TermArg, TermArg, TermArg, Name]),
    unsupported(
        0x5b1f,
        "LoadTable",
        &[TermArg, TermArg, TermArg, TermArg, TermArg, TermArg],
    ),
    unsupported(0x5b20, "Load", &[NameString, SuperName]),
    op(0x5b21, "Stall", &[TermArg]),
    op(0x5b22, "Sleep", &[TermArg]),
    op(0x5b23, "Acquire", &[SuperName, Word]),
    op(0x5b24, "Signal", &[SuperName]),
    op(0x5b25, "Wait", &[SuperName, TermArg]),
    op(0x5b26, "Reset", &[SuperName]),
    op(0x5b27, "Release", &[SuperName]),
    op(0x5b28, "FromBCD", &[TermArg, Target]),
    op(0x5b29, "ToBCD", &[TermArg, Target]),
    unsupported(0x5b2a, "Unload", &[SuperName]),
    op(0x5b30, "Revision", &[]),
    op(0x5b31, "Debug", &[]),
    op(0x5b32, "Fatal", &[Byte, DWord, TermArg]),
    op(0x5b33, "Timer", &[]),
    op(0x5b80, "OperationRegion", &[Name, Byte, TermArg, TermArg]),
    op(0x5b81, "Field", &[PkgLength, NameString, Byte, FieldList]),
    op(0x5b82, "Device", &[PkgLength, Name, ObjList]),
    op(
        0x5b83,
        "Processor",
        &[PkgLength, Name, Byte, DWord, Byte, ObjList],
    ),
    op(
        0x5b84,
        "PowerResource",
        &[PkgLength, Name, Byte, Word, ObjList],
    ),
    op(0x5b85, "ThermalZone", &[PkgLength, Name, ObjList]),
    op(
        0x5b86,
        "IndexField",
        &[PkgLength, NameString, NameString, Byte, FieldList],
    ),
    op(
        0x5b87,
        "BankField",
        &[PkgLength, NameString, NameString, TermArg, Byte, FieldList],
    ),
    op(0x5b88, "DataRegion", &[Name, TermArg, TermArg, TermArg]),
];

/// LNot(LLess) etc.: ACPICA lists them as opcodes 0x9293-0x9295; in the
/// byte stream they are just LNot followed by the comparison.
pub const LNOT_COMBOS: [u16; 3] = [0x9293, 0x9294, 0x9295];

/// The opcode at `code` (0x5bXX for extended ones).
pub fn lookup(code: u16) -> Option<&'static Op> {
    OPS.iter().find(|o| o.code == code)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every `AML_*_OP` value in ACPICA's amlcode.h (primary and extended),
    /// as fetched from the ACPICA repository for this table.
    const ACPICA: &[u16] = &[
        0x00, 0x01, 0x06, 0x08, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15,
        0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x7b, 0x7c, 0x7d, 0x7e,
        0x7f, 0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x8b, 0x8c, 0x8d,
        0x8e, 0x8f, 0x90, 0x91, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9c, 0x9d, 0x9e,
        0x9f, 0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa9, 0xcc, 0xff, 0x5b01, 0x5b02, 0x5b10, 0x5b11,
        0x5b12, 0x5b13, 0x5b1f, 0x5b20, 0x5b21, 0x5b22, 0x5b23, 0x5b24, 0x5b25, 0x5b26, 0x5b27,
        0x5b28, 0x5b29, 0x5b2a, 0x5b30, 0x5b31, 0x5b32, 0x5b33, 0x5b80, 0x5b81, 0x5b82, 0x5b83,
        0x5b84, 0x5b85, 0x5b86, 0x5b87, 0x5b88,
    ];

    #[test]
    fn every_acpica_opcode_is_known() {
        for &c in ACPICA {
            assert!(lookup(c).is_some(), "opcode {:#x} missing", c);
        }
        // Locals and args too.
        for c in 0x60..=0x6e {
            assert!(lookup(c).is_some(), "opcode {:#x} missing", c);
        }
    }

    #[test]
    fn no_duplicates() {
        for (i, a) in OPS.iter().enumerate() {
            for b in &OPS[i + 1..] {
                assert_ne!(a.code, b.code, "{} and {}", a.name, b.name);
            }
        }
    }

    #[test]
    fn lnot_combos_are_lnot_then_compare() {
        for c in LNOT_COMBOS {
            assert_eq!(c >> 8, 0x92);
            assert!(lookup(c & 0xff).is_some());
        }
    }
}
