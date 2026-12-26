// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! An ACPI Machine Language (AML) interpreter for Sefar OS, written from
//! scratch (ADR 0027).
//!
//! This first part loads the namespace: it reads the DSDT and SSDTs and
//! records every named object (devices, data, methods, operation regions,
//! fields...). Method bodies are not parsed at load: a method is kept as a
//! byte range and its argument count, and parsed only when it is called,
//! because how many arguments a call takes is known only from the method's
//! declaration, which may come later or in another table.
//!
//! It never panics on bad input: every read is checked, recursion is
//! bounded, and a table that cannot be understood stops with an error.
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod interp;
pub mod opcodes;
pub mod power;

pub use interp::Host;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The bytes end in the middle of something.
    Eof,
    BadTable,
    BadPkgLength,
    BadName,
    /// A byte that is not an opcode, at this offset.
    UnknownOpcode(u16, usize),
    /// A value had to be constant at load time and was not.
    NotConstant,
    TooDeep,
    TooMany,
    /// Recognised but not supported by this interpreter.
    Unsupported(&'static str),
    /// A method ran too long (steps or time).
    Timeout,
    DivideByZero,
    NotFound(String),
    /// A value of the wrong kind (e.g. an index into an integer).
    BadType,
    /// The firmware asked to stop (the AML `Fatal` operator).
    Fatal,
}

pub type Result<T> = core::result::Result<T, Error>;

const MAX_DEPTH: usize = 64;
const MAX_OBJECTS: usize = 100_000;
const MAX_PACKAGE: usize = 4096;
const MAX_BUFFER: usize = 1 << 20;

// ------------------------------------------------------------------ bytes

/// Checked reading of one table's bytes.
pub struct Reader<'a> {
    d: &'a [u8],
    pub pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(d: &'a [u8], pos: usize) -> Self {
        Reader { d, pos }
    }

    pub fn data_len(&self) -> usize {
        self.d.len()
    }

    pub fn slice(&self, a: usize, b: usize) -> Result<&'a [u8]> {
        self.d.get(a..b).ok_or(Error::Eof)
    }

    pub fn peek(&self) -> Result<u8> {
        self.d.get(self.pos).copied().ok_or(Error::Eof)
    }

    pub fn byte(&mut self) -> Result<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Ok(b)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or(Error::Eof)?;
        let s = self.d.get(self.pos..end).ok_or(Error::Eof)?;
        self.pos = end;
        Ok(s)
    }

    pub fn uint(&mut self, n: usize) -> Result<u64> {
        let s = self.take(n)?;
        Ok(s.iter().rev().fold(0u64, |v, &b| (v << 8) | b as u64))
    }

    /// The raw PkgLength value.
    pub fn pkg_length_raw(&mut self) -> Result<usize> {
        let lead = self.byte()?;
        let follow = (lead >> 6) as usize;
        if follow == 0 {
            return Ok((lead & 0x3f) as usize);
        }
        if lead & 0x30 != 0 {
            return Err(Error::BadPkgLength); // bits 5-4 must be zero
        }
        let mut len = (lead & 0x0f) as usize;
        for i in 0..follow {
            len |= (self.byte()? as usize) << (4 + 8 * i);
        }
        Ok(len)
    }

    /// A PkgLength: returns where the package ends (the length counts from
    /// the PkgLength's own first byte).
    pub fn pkg_length(&mut self) -> Result<usize> {
        let start = self.pos;
        let len = self.pkg_length_raw()?;
        let end = start.checked_add(len).ok_or(Error::BadPkgLength)?;
        if end > self.d.len() || end < self.pos {
            return Err(Error::BadPkgLength);
        }
        Ok(end)
    }

    fn seg(&mut self) -> Result<[u8; 4]> {
        let s = self.take(4)?;
        let lead_ok = s[0].is_ascii_uppercase() || s[0] == b'_';
        let rest_ok = s[1..]
            .iter()
            .all(|&c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_');
        if !lead_ok || !rest_ok {
            return Err(Error::BadName);
        }
        Ok([s[0], s[1], s[2], s[3]])
    }

    pub fn name_string(&mut self) -> Result<NameStr> {
        let mut n = NameStr::default();
        match self.peek()? {
            b'\\' => {
                n.root = true;
                self.pos += 1;
            }
            b'^' => {
                while self.peek()? == b'^' {
                    n.up = n.up.checked_add(1).ok_or(Error::BadName)?;
                    self.pos += 1;
                }
            }
            _ => {}
        }
        match self.peek()? {
            0x00 => self.pos += 1, // NullName
            0x2e => {
                self.pos += 1;
                n.segs.push(self.seg()?);
                n.segs.push(self.seg()?);
            }
            0x2f => {
                self.pos += 1;
                let count = self.byte()?;
                for _ in 0..count {
                    n.segs.push(self.seg()?);
                }
            }
            _ => n.segs.push(self.seg()?),
        }
        Ok(n)
    }
}

/// Could this byte start a NameString?
pub fn is_name_lead(b: u8) -> bool {
    b.is_ascii_uppercase() || matches!(b, b'_' | b'\\' | b'^' | 0x2e | 0x2f)
}

/// A NameString as written: `\` (root), `^`s (parents), segments.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameStr {
    pub root: bool,
    pub up: u8,
    pub segs: Vec<[u8; 4]>,
}

impl NameStr {
    /// Only one segment and no prefix: found by searching the enclosing
    /// scopes too (the ACPI search rule).
    fn searches(&self) -> bool {
        !self.root && self.up == 0 && self.segs.len() == 1
    }

    /// The absolute path this name means in `scope` (no search).
    pub fn in_scope(&self, scope: &str) -> Option<String> {
        let mut base: Vec<&str> = if self.root { Vec::new() } else { split(scope) };
        for _ in 0..self.up {
            base.pop()?;
        }
        let mut out = String::from("\\");
        let mut first = true;
        for s in base {
            if !first {
                out.push('.');
            }
            out.push_str(s);
            first = false;
        }
        for s in &self.segs {
            if !first {
                out.push('.');
            }
            out.push_str(core::str::from_utf8(s).ok()?);
            first = false;
        }
        Some(out)
    }
}

/// Segments of an absolute path `\A.B.C`.
fn split(path: &str) -> Vec<&str> {
    path.trim_start_matches('\\')
        .split('.')
        .filter(|s| !s.is_empty())
        .collect()
}

fn parent(path: &str) -> Option<String> {
    let mut s = split(path);
    s.pop()?;
    Some(alloc::format!("\\{}", s.join(".")))
}

// ------------------------------------------------------------------ values

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Value {
    #[default]
    Uninitialized,
    Integer(u64),
    String(String),
    Buffer(Vec<u8>),
    Package(Vec<Value>),
    /// A name inside a package, resolved when used: (scope, name as written).
    Reference(String, String),
    /// What `RefOf` and `Index` return.
    Ref(alloc::boxed::Box<Ref>),
}

/// Where a reference points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ref {
    Named(String),
    /// Local n / Arg n of the call at this depth.
    Local(usize, u8),
    Arg(usize, u8),
    /// Element of a package or byte of a buffer or string.
    Elem(alloc::boxed::Box<Ref>, usize),
    /// Element of a value that is not stored anywhere (a temporary).
    TempElem(alloc::boxed::Box<Value>, usize),
    Debug,
}

/// Code to evaluate later: table, byte range, scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    pub table: usize,
    pub start: usize,
    pub end: usize,
    pub scope: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldKind {
    /// In operation region `region`.
    Region { region: String },
    /// Written through an index and a data field.
    Index { index: String, data: String },
    /// In `region`, after writing `value` to the bank field `bank`.
    Bank {
        region: String,
        bank: String,
        value: Code,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Object {
    Scope,
    Device,
    Processor {
        id: u8,
        pblk: u32,
        pblk_len: u8,
    },
    PowerResource {
        level: u8,
        order: u16,
    },
    ThermalZone,
    Data(Value),
    Method {
        code: Code,
        args: u8,
        serialized: bool,
        sync_level: u8,
    },
    Region {
        space: u8,
        offset: Code,
        length: Code,
    },
    Field {
        kind: FieldKind,
        bit_offset: u64,
        bit_len: u64,
        /// Access type (0 any, 1 byte, 2 word, 3 dword, 4 qword, 5 buffer).
        access: u8,
        lock: bool,
        /// Update rule (0 preserve, 1 write as ones, 2 write as zeros).
        update: u8,
    },
    Mutex {
        sync_level: u8,
    },
    Event,
    Alias(String),
    External {
        kind: u8,
        args: u8,
    },
    DataRegion {
        signature: Code,
        oem_id: Code,
        oem_table: Code,
    },
    /// CreateField and friends: bits of a buffer.
    BufferField {
        source: Ref,
        bit_offset: u64,
        bit_len: u64,
    },
    /// A method the interpreter provides itself (`\_OSI`).
    Builtin(Builtin),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    Osi,
}

#[derive(Clone)]
pub struct Table {
    pub data: alloc::sync::Arc<[u8]>,
    /// Revision < 2: integers are 32 bits.
    pub revision: u8,
}

/// The ACPI namespace. Cloned for dry runs (kernel/src/backlight.rs).
#[derive(Default, Clone)]
pub struct Namespace {
    pub objects: BTreeMap<String, Object>,
    pub tables: Vec<Table>,
    /// Executable code found outside methods (run when the namespace is
    /// initialised; recorded here).
    pub module_code: Vec<Code>,
    /// Operation regions already evaluated: (space, address, length).
    pub regions: BTreeMap<String, (u8, u64, u64)>,
}

impl Namespace {
    pub fn new() -> Self {
        let mut ns = Namespace::default();
        for p in ["\\", "\\_GPE", "\\_PR_", "\\_SB_", "\\_SI_", "\\_TZ_"] {
            ns.objects.insert(p.into(), Object::Scope);
        }
        // What Linux answers too: firmware takes its usual (Windows) paths.
        ns.objects
            .insert("\\_OSI".into(), Object::Builtin(Builtin::Osi));
        ns.objects.insert(
            "\\_OS_".into(),
            Object::Data(Value::String("Microsoft Windows NT".into())),
        );
        ns.objects
            .insert("\\_REV".into(), Object::Data(Value::Integer(2)));
        ns
    }

    pub fn get(&self, path: &str) -> Option<&Object> {
        self.objects.get(path)
    }

    /// Integers in table `t` are 32 bits wide (DSDT revision < 2).
    pub fn narrow(&self, t: usize) -> bool {
        self.tables.get(t).is_some_and(|t| t.revision < 2)
    }

    /// Where `name` used in `scope` points: the exact path, or for a single
    /// plain segment the first match going up through the enclosing scopes.
    pub fn resolve(&self, scope: &str, name: &NameStr) -> Option<String> {
        if !name.searches() {
            let p = name.in_scope(scope)?;
            return self.objects.contains_key(&p).then_some(p);
        }
        let mut at = String::from(scope);
        loop {
            let p = name.in_scope(&at)?;
            if self.objects.contains_key(&p) {
                return Some(p);
            }
            at = parent(&at)?;
        }
    }

    fn insert(&mut self, path: String, o: Object) -> Result<()> {
        if self.objects.len() >= MAX_OBJECTS {
            return Err(Error::TooMany);
        }
        // An External only declares; a real definition replaces it.
        match self.objects.get(&path) {
            Some(Object::External { .. }) | None => {
                self.objects.insert(path, o);
            }
            Some(_) if matches!(o, Object::External { .. }) => {}
            Some(_) => {
                self.objects.insert(path, o);
            }
        }
        Ok(())
    }

    /// Add a DSDT or SSDT (the whole table, header included).
    pub fn load_table(&mut self, bytes: &[u8]) -> Result<()> {
        if bytes.len() < 36 || !(bytes[..4] == *b"DSDT" || bytes[..4] == *b"SSDT") {
            return Err(Error::BadTable);
        }
        let len = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
        if len < 36 || len > bytes.len() {
            return Err(Error::BadTable);
        }
        let t = self.tables.len();
        self.tables.push(Table {
            data: bytes[..len].into(),
            revision: bytes[8],
        });
        let data = self.tables[t].data.clone();
        Loader {
            ns: self,
            t,
            d: &data,
        }
        .terms(36, len, "\\", 0)
    }
}

// ------------------------------------------------------------------ loading

struct Loader<'n, 'd> {
    ns: &'n mut Namespace,
    t: usize,
    d: &'d [u8],
}

impl Loader<'_, '_> {
    fn new_path(&self, scope: &str, n: &NameStr) -> Result<String> {
        n.in_scope(scope).ok_or(Error::BadName)
    }

    /// The named objects in `start..end` of the table, in `scope`.
    fn terms(&mut self, start: usize, end: usize, scope: &str, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(Error::TooDeep);
        }
        let mut r = Reader::new(&self.d[..end], start);
        while r.pos < end {
            let at = r.pos;
            let b = r.peek()?;
            if is_name_lead(b) {
                self.skip_term(&mut r, scope, depth)?;
                self.module(at, r.pos, scope);
                continue;
            }
            let op = read_op(&mut r)?;
            match op {
                0x10 | 0x5b82 | 0x5b85 => {
                    let pend = r.pkg_length()?;
                    let path = self.new_path(scope, &r.name_string()?)?;
                    let o = match op {
                        0x5b82 => Object::Device,
                        0x5b85 => Object::ThermalZone,
                        _ => Object::Scope,
                    };
                    if op != 0x10 || !self.ns.objects.contains_key(&path) {
                        self.ns.insert(path.clone(), o)?;
                    }
                    self.terms(r.pos, pend, &path, depth + 1)?;
                    r.pos = pend;
                }
                0x5b83 => {
                    let pend = r.pkg_length()?;
                    let path = self.new_path(scope, &r.name_string()?)?;
                    let id = r.byte()?;
                    let pblk = r.uint(4)? as u32;
                    let pblk_len = r.byte()?;
                    self.ns
                        .insert(path.clone(), Object::Processor { id, pblk, pblk_len })?;
                    self.terms(r.pos, pend, &path, depth + 1)?;
                    r.pos = pend;
                }
                0x5b84 => {
                    let pend = r.pkg_length()?;
                    let path = self.new_path(scope, &r.name_string()?)?;
                    let level = r.byte()?;
                    let order = r.uint(2)? as u16;
                    self.ns
                        .insert(path.clone(), Object::PowerResource { level, order })?;
                    self.terms(r.pos, pend, &path, depth + 1)?;
                    r.pos = pend;
                }
                0x08 => {
                    let path = self.new_path(scope, &r.name_string()?)?;
                    let v = self.data_obj(&mut r, scope, depth)?;
                    self.ns.insert(path, Object::Data(v))?;
                }
                0x14 => {
                    let pend = r.pkg_length()?;
                    let path = self.new_path(scope, &r.name_string()?)?;
                    let flags = r.byte()?;
                    self.ns.insert(
                        path.clone(),
                        Object::Method {
                            code: Code {
                                table: self.t,
                                start: r.pos,
                                end: pend,
                                scope: path,
                            },
                            args: flags & 7,
                            serialized: flags & 8 != 0,
                            sync_level: flags >> 4,
                        },
                    )?;
                    r.pos = pend;
                }
                0x15 => {
                    let path = self.new_path(scope, &r.name_string()?)?;
                    let kind = r.byte()?;
                    let args = r.byte()?;
                    self.ns.insert(path, Object::External { kind, args })?;
                }
                0x5b80 => {
                    let path = self.new_path(scope, &r.name_string()?)?;
                    let space = r.byte()?;
                    let offset = self.code_of(&mut r, scope, depth)?;
                    let length = self.code_of(&mut r, scope, depth)?;
                    self.ns.insert(
                        path,
                        Object::Region {
                            space,
                            offset,
                            length,
                        },
                    )?;
                }
                0x5b81 => {
                    let pend = r.pkg_length()?;
                    let region = self.name_text(&mut r, scope)?;
                    let flags = r.byte()?;
                    self.fields(&mut r, pend, scope, flags, &FieldKind::Region { region })?;
                }
                0x5b86 => {
                    let pend = r.pkg_length()?;
                    let index = self.name_text(&mut r, scope)?;
                    let data = self.name_text(&mut r, scope)?;
                    let flags = r.byte()?;
                    self.fields(
                        &mut r,
                        pend,
                        scope,
                        flags,
                        &FieldKind::Index { index, data },
                    )?;
                }
                0x5b87 => {
                    let pend = r.pkg_length()?;
                    let region = self.name_text(&mut r, scope)?;
                    let bank = self.name_text(&mut r, scope)?;
                    let value = self.code_of(&mut r, scope, depth)?;
                    let flags = r.byte()?;
                    let kind = FieldKind::Bank {
                        region,
                        bank,
                        value,
                    };
                    self.fields(&mut r, pend, scope, flags, &kind)?;
                }
                0x5b01 => {
                    let path = self.new_path(scope, &r.name_string()?)?;
                    let sync_level = r.byte()? & 0x0f;
                    self.ns.insert(path, Object::Mutex { sync_level })?;
                }
                0x5b02 => {
                    let path = self.new_path(scope, &r.name_string()?)?;
                    self.ns.insert(path, Object::Event)?;
                }
                0x06 => {
                    let target = self.name_text(&mut r, scope)?;
                    let path = self.new_path(scope, &r.name_string()?)?;
                    self.ns.insert(path, Object::Alias(target))?;
                }
                0x5b88 => {
                    let path = self.new_path(scope, &r.name_string()?)?;
                    let signature = self.code_of(&mut r, scope, depth)?;
                    let oem_id = self.code_of(&mut r, scope, depth)?;
                    let oem_table = self.code_of(&mut r, scope, depth)?;
                    self.ns.insert(
                        path,
                        Object::DataRegion {
                            signature,
                            oem_id,
                            oem_table,
                        },
                    )?;
                }
                _ => {
                    // Code outside a method (If, Store, CreateField...).
                    r.pos = at;
                    self.skip_term(&mut r, scope, depth)?;
                    self.module(at, r.pos, scope);
                }
            }
        }
        Ok(())
    }

    fn module(&mut self, start: usize, end: usize, scope: &str) {
        self.ns.module_code.push(Code {
            table: self.t,
            start,
            end,
            scope: scope.into(),
        });
    }

    /// A NameString kept as the absolute path it means here (no search: it
    /// is resolved again when used).
    fn name_text(&self, r: &mut Reader, scope: &str) -> Result<String> {
        let n = r.name_string()?;
        Ok(self
            .ns
            .resolve(scope, &n)
            .or_else(|| n.in_scope(scope))
            .unwrap_or_default())
    }

    /// Skip a TermArg, returning its byte range to evaluate later.
    fn code_of(&mut self, r: &mut Reader, scope: &str, depth: usize) -> Result<Code> {
        let start = r.pos;
        self.skip_term(r, scope, depth)?;
        Ok(Code {
            table: self.t,
            start,
            end: r.pos,
            scope: scope.into(),
        })
    }

    fn fields(
        &mut self,
        r: &mut Reader,
        pend: usize,
        scope: &str,
        flags: u8,
        kind: &FieldKind,
    ) -> Result<()> {
        let mut bit = 0u64;
        let mut access = flags & 0x0f;
        while r.pos < pend {
            match r.peek()? {
                0x00 => {
                    r.pos += 1;
                    bit = bit.saturating_add(r.pkg_length_raw()? as u64);
                }
                0x01 => {
                    r.pos += 1;
                    access = r.byte()? & 0x0f;
                    r.byte()?; // access attribute
                }
                0x02 => {
                    r.pos += 1;
                    if r.peek()? == 0x11 {
                        self.skip_term(r, scope, 0)?;
                    } else {
                        r.name_string()?;
                    }
                }
                0x03 => {
                    r.pos += 1;
                    access = r.byte()? & 0x0f;
                    r.byte()?;
                    r.byte()?;
                }
                _ => {
                    let seg = r.seg()?;
                    let len = r.pkg_length_raw()? as u64;
                    let name = NameStr {
                        segs: alloc::vec![seg],
                        ..Default::default()
                    };
                    let path = self.new_path(scope, &name)?;
                    self.ns.insert(
                        path,
                        Object::Field {
                            kind: kind.clone(),
                            bit_offset: bit,
                            bit_len: len,
                            access,
                            lock: flags & 0x10 != 0,
                            update: (flags >> 5) & 3,
                        },
                    )?;
                    bit = bit.saturating_add(len);
                }
            }
        }
        if r.pos != pend {
            return Err(Error::BadPkgLength);
        }
        Ok(())
    }

    fn ones(&self) -> u64 {
        if self.ns.narrow(self.t) {
            0xffff_ffff
        } else {
            u64::MAX
        }
    }

    /// A data object at load (`Name`'s value, package elements).
    fn data_obj(&mut self, r: &mut Reader, scope: &str, depth: usize) -> Result<Value> {
        if depth > MAX_DEPTH {
            return Err(Error::TooDeep);
        }
        let narrow = self.ns.narrow(self.t);
        let int = |v: u64| Value::Integer(if narrow { v & 0xffff_ffff } else { v });
        let op = read_op(r)?;
        Ok(match op {
            0x00 => Value::Integer(0),
            0x01 => Value::Integer(1),
            0xff => Value::Integer(self.ones()),
            0x0a => int(r.uint(1)?),
            0x0b => int(r.uint(2)?),
            0x0c => int(r.uint(4)?),
            0x0e => int(r.uint(8)?),
            0x5b30 => Value::Integer(2), // Revision of this interpreter's AML
            0x0d => {
                let mut s = String::new();
                loop {
                    match r.byte()? {
                        0 => break,
                        c if c < 0x80 => s.push(c as char),
                        _ => s.push('?'),
                    }
                }
                Value::String(s)
            }
            0x11 => {
                let pend = r.pkg_length()?;
                let size = self.const_int(r, scope, depth)? as usize;
                if size > MAX_BUFFER || r.pos > pend {
                    return Err(Error::BadPkgLength);
                }
                let mut b: Vec<u8> = r.d.get(r.pos..pend).ok_or(Error::Eof)?.into();
                b.resize(size.max(b.len()), 0);
                r.pos = pend;
                Value::Buffer(b)
            }
            0x12 | 0x13 => {
                let pend = r.pkg_length()?;
                let n = if op == 0x12 {
                    r.byte()? as usize
                } else {
                    self.const_int(r, scope, depth)? as usize
                };
                if n > MAX_PACKAGE {
                    return Err(Error::TooMany);
                }
                let mut items = Vec::new();
                let mut sub = Reader::new(&r.d[..pend], r.pos);
                while sub.pos < pend {
                    if is_name_lead(sub.peek()?) {
                        let name = sub.name_string()?;
                        items.push(Value::Reference(scope.into(), name_to_text(&name)));
                    } else {
                        items.push(self.data_obj(&mut sub, scope, depth + 1)?);
                    }
                    if items.len() > MAX_PACKAGE {
                        return Err(Error::TooMany);
                    }
                }
                if items.len() < n {
                    items.resize(n, Value::Uninitialized);
                }
                r.pos = pend;
                Value::Package(items)
            }
            other => return Err(Error::UnknownOpcode(other, r.pos)),
        })
    }

    /// A TermArg that must be a constant at load (a buffer's size).
    fn const_int(&mut self, r: &mut Reader, scope: &str, depth: usize) -> Result<u64> {
        match self.data_obj(r, scope, depth + 1)? {
            Value::Integer(v) => Ok(v),
            _ => Err(Error::NotConstant),
        }
    }

    /// Step over one term (with its arguments), using the opcode table.
    fn skip_term(&mut self, r: &mut Reader, scope: &str, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(Error::TooDeep);
        }
        if is_name_lead(r.peek()?) {
            let n = r.name_string()?;
            // A method call: skip as many arguments as it was declared with.
            let args = match self.ns.resolve(scope, &n).and_then(|p| self.ns.get(&p)) {
                Some(Object::Method { args, .. }) => *args,
                Some(Object::External { kind: 8, args }) => *args,
                _ => 0,
            };
            for _ in 0..args {
                self.skip_term(r, scope, depth + 1)?;
            }
            return Ok(());
        }
        let at = r.pos;
        let op = read_op(r)?;
        let info = opcodes::lookup(op).ok_or(Error::UnknownOpcode(op, at))?;
        let mut pend = None;
        for a in info.args {
            use opcodes::Arg::*;
            match a {
                PkgLength => pend = Some(r.pkg_length()?),
                Name | NameString => {
                    r.name_string()?;
                }
                TermArg | DataObj => self.skip_term(r, scope, depth + 1)?,
                Target | SuperName | SimpleName => {
                    if r.peek()? == 0 {
                        r.pos += 1; // NullName: no target
                    } else {
                        self.skip_term(r, scope, depth + 1)?;
                    }
                }
                Byte => r.pos = r.pos.checked_add(1).ok_or(Error::Eof)?,
                Word => r.pos = r.pos.checked_add(2).ok_or(Error::Eof)?,
                DWord => r.pos = r.pos.checked_add(4).ok_or(Error::Eof)?,
                QWord => r.pos = r.pos.checked_add(8).ok_or(Error::Eof)?,
                CharList => while r.byte()? != 0 {},
                ByteList | DataObjList | TermList | ObjList | FieldList => {
                    r.pos = pend.ok_or(Error::BadPkgLength)?;
                }
            }
        }
        if r.pos > r.d.len() {
            return Err(Error::Eof);
        }
        Ok(())
    }
}

/// Read an opcode: one byte, or 0x5b and a second byte.
pub fn read_op(r: &mut Reader) -> Result<u16> {
    let b = r.byte()?;
    if b == 0x5b {
        Ok(0x5b00 | r.byte()? as u16)
    } else {
        Ok(b as u16)
    }
}

/// A NameString in ASL notation (`\_SB_.PCI0`, `^FOO`).
pub fn name_to_text(n: &NameStr) -> String {
    let mut s = String::new();
    if n.root {
        s.push('\\');
    }
    for _ in 0..n.up {
        s.push('^');
    }
    let segs: Vec<&str> = n
        .segs
        .iter()
        .map(|g| core::str::from_utf8(g).unwrap_or("????"))
        .collect();
    s.push_str(&segs.join("."));
    s
}

#[cfg(test)]
mod tests;
