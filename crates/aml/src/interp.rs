// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Running AML methods (part 2 of ADR 0027).
//!
//! Methods are parsed as they run, straight from the table's bytes. The
//! hardware is reached only through [`Host`], so the same code runs in the
//! kernel and in host tests with a pretend machine.
//!
//! Limits, so firmware code can never hang or crash the kernel: a call
//! depth, a number of steps and a time per evaluation; every error stops
//! that evaluation only.

use crate::opcodes;
use crate::{
    Builtin, Code, Error, FieldKind, NameStr, Namespace, Object, Reader, Ref, Result, Value,
    is_name_lead, read_op,
};
use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

/// What the interpreter needs from the machine.
pub trait Host {
    fn read_io(&mut self, port: u16, bytes: u8) -> u64;
    fn write_io(&mut self, port: u16, bytes: u8, value: u64);
    fn read_mem(&mut self, addr: u64, bytes: u8) -> u64;
    fn write_mem(&mut self, addr: u64, bytes: u8, value: u64);
    fn read_pci(&mut self, seg: u16, bus: u8, dev: u8, func: u8, off: u16, bytes: u8) -> u64;
    #[allow(clippy::too_many_arguments)]
    fn write_pci(&mut self, seg: u16, bus: u8, dev: u8, func: u8, off: u16, bytes: u8, v: u64);
    /// Embedded controller byte (part 3); None: not available.
    fn read_ec(&mut self, _off: u8) -> Option<u8> {
        None
    }
    fn write_ec(&mut self, _off: u8, _v: u8) -> Option<()> {
        None
    }
    fn sleep_ms(&mut self, ms: u64);
    fn stall_us(&mut self, us: u64);
    /// Monotonic time in nanoseconds.
    fn now_ns(&mut self) -> u64;
    fn log(&mut self, msg: &str);
    /// `Notify (device, value)`: the firmware tells the OS something
    /// about a device (0x80: status changed; a button was pressed).
    fn notify(&mut self, path: &str, value: u64) {
        self.log(&alloc::format!("Notify ({}, {:#x})", path, value));
    }
}

const MAX_CALL_DEPTH: usize = 32;
const MAX_EXPR_DEPTH: usize = 128;
const MAX_STEPS: u64 = 2_000_000;
const MAX_TIME_NS: u64 = 2_000_000_000;
const MAX_SLEEP_MS: u64 = 2000;
const MAX_LEN: usize = 1 << 20;

struct Frame {
    scope: String,
    table: usize,
    args: [Value; 7],
    locals: [Value; 8],
    /// Objects this call created (removed when it returns).
    created: Vec<String>,
}

enum Flow {
    Next,
    Return(Value),
    Break,
    Continue,
}

struct Ctx<'a> {
    ns: &'a mut Namespace,
    host: &'a mut dyn Host,
    frames: Vec<Frame>,
    steps: u64,
    start_ns: u64,
    depth: usize,
}

impl Namespace {
    /// Evaluate the object at `path` (absolute): run a method with `args`,
    /// or read a field or data object.
    pub fn evaluate(&mut self, path: &str, args: Vec<Value>, host: &mut dyn Host) -> Result<Value> {
        let start_ns = host.now_ns();
        let mut c = Ctx {
            ns: self,
            host,
            frames: Vec::new(),
            steps: 0,
            start_ns,
            depth: 0,
        };
        let v = c.read_named(path, args)?;
        c.deref(v)
    }

    /// Run module-level code, then `_STA` / `_INI` of every device, in the
    /// order the specification gives (parents first; a device that is
    /// neither present nor functioning is skipped with its children).
    /// Returns the errors met (one method failing does not stop the rest).
    pub fn initialize(&mut self, host: &mut dyn Host) -> Vec<(String, Error)> {
        let mut errors = Vec::new();
        for code in self.module_code.clone() {
            let start_ns = host.now_ns();
            let mut c = Ctx {
                ns: self,
                host,
                frames: Vec::new(),
                steps: 0,
                start_ns,
                depth: 0,
            };
            if let Err(e) = c.run_code_block(&code) {
                errors.push((code.scope.clone(), e));
            }
        }
        if self.objects.contains_key("\\_SB_._INI")
            && let Err(e) = self.evaluate("\\_SB_._INI", Vec::new(), host)
        {
            errors.push(("\\_SB_._INI".into(), e));
        }
        let devices: Vec<String> = self
            .objects
            .iter()
            .filter(|(_, o)| matches!(o, Object::Device | Object::Processor { .. }))
            .map(|(p, _)| p.clone())
            .collect();
        // BTreeMap order puts a parent before its children.
        let mut skipped: Vec<String> = Vec::new();
        for d in devices {
            if skipped.iter().any(|s| d.starts_with(s.as_str())) {
                continue;
            }
            let sta = alloc::format!("{}._STA", d);
            let status = if self.objects.contains_key(&sta) {
                match self.evaluate(&sta, Vec::new(), host) {
                    Ok(Value::Integer(v)) => v,
                    Ok(_) => 0x0f,
                    Err(e) => {
                        errors.push((sta, e));
                        0x0f
                    }
                }
            } else {
                0x0f
            };
            if status & 1 == 0 {
                if status & 8 == 0 {
                    skipped.push(alloc::format!("{}.", d));
                }
                continue;
            }
            let ini = alloc::format!("{}._INI", d);
            if self.objects.contains_key(&ini)
                && let Err(e) = self.evaluate(&ini, Vec::new(), host)
            {
                errors.push((ini, e));
            }
        }
        errors
    }
}

fn ones(narrow: bool) -> u64 {
    if narrow { 0xffff_ffff } else { u64::MAX }
}

#[allow(clippy::wrong_self_convention)]
impl Ctx<'_> {
    fn narrow(&self) -> bool {
        let t = self.frames.last().map_or(0, |f| f.table);
        self.ns.narrow(t)
    }

    fn int(&self, v: u64) -> Value {
        Value::Integer(if self.narrow() { v & 0xffff_ffff } else { v })
    }

    fn tick(&mut self) -> Result<()> {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return Err(Error::Timeout);
        }
        if self.steps % 4096 == 0 && self.host.now_ns().saturating_sub(self.start_ns) > MAX_TIME_NS
        {
            return Err(Error::Timeout);
        }
        Ok(())
    }

    fn frame(&mut self) -> Result<&mut Frame> {
        self.frames.last_mut().ok_or(Error::BadType)
    }

    fn scope(&self) -> String {
        self.frames
            .last()
            .map_or_else(|| "\\".into(), |f| f.scope.clone())
    }

    fn data(&self, table: usize) -> Result<Arc<[u8]>> {
        self.ns
            .tables
            .get(table)
            .map(|t| t.data.clone())
            .ok_or(Error::BadTable)
    }

    // ---------------------------------------------------------- calls

    /// Read or run the named object at `path`.
    fn read_named(&mut self, path: &str, args: Vec<Value>) -> Result<Value> {
        let obj = self
            .ns
            .objects
            .get(path)
            .cloned()
            .ok_or_else(|| Error::NotFound(path.into()))?;
        match obj {
            Object::Method { code, args: n, .. } => self.call(path, &code, n, args),
            Object::Builtin(Builtin::Osi) => {
                let s = match args.into_iter().next() {
                    Some(v) => self.to_string_value(v)?,
                    None => String::new(),
                };
                Ok(self.int(if osi(&s) { ones(true) } else { 0 }))
            }
            Object::Data(v) => Ok(v),
            Object::Field { .. } => self.read_field(path),
            Object::BufferField {
                source,
                bit_offset,
                bit_len,
            } => {
                let buf = {
                    let v = self.read_ref(&source)?;
                    self.to_buffer(v)?
                };
                Ok(self.bits_value(&get_bits(&buf, bit_offset, bit_len)?, bit_len))
            }
            Object::Alias(target) => self.read_named(&target, args),
            Object::External { .. } => Err(Error::NotFound(path.into())),
            // A device or other object as a value: a reference to it.
            _ => Ok(Value::Ref(Box::new(Ref::Named(path.into())))),
        }
    }

    fn call(&mut self, path: &str, code: &Code, n: u8, mut args: Vec<Value>) -> Result<Value> {
        if self.frames.len() >= MAX_CALL_DEPTH {
            return Err(Error::TooDeep);
        }
        args.resize(n as usize, Value::Uninitialized);
        let mut a: [Value; 7] = Default::default();
        for (i, v) in args.into_iter().take(7).enumerate() {
            a[i] = v;
        }
        self.frames.push(Frame {
            scope: path.into(),
            table: code.table,
            args: a,
            locals: Default::default(),
            created: Vec::new(),
        });
        let r = self.run(code.table, code.start, code.end);
        let f = self.frames.pop();
        if let Some(f) = f {
            for p in f.created {
                self.ns.objects.remove(&p);
                self.ns.regions.remove(&p);
            }
        }
        match r? {
            Flow::Return(v) => Ok(v),
            _ => Ok(Value::Integer(0)),
        }
    }

    /// Module-level code: run once, in its scope, as if in a method.
    fn run_code_block(&mut self, code: &Code) -> Result<()> {
        self.frames.push(Frame {
            scope: code.scope.clone(),
            table: code.table,
            args: Default::default(),
            locals: Default::default(),
            created: Vec::new(),
        });
        let r = self.run(code.table, code.start, code.end);
        self.frames.pop();
        r.map(|_| ())
    }

    /// Evaluate a TermArg kept as code (a region's offset, a bank value).
    fn eval_code(&mut self, code: &Code) -> Result<Value> {
        let data = self.data(code.table)?;
        self.frames.push(Frame {
            scope: code.scope.clone(),
            table: code.table,
            args: Default::default(),
            locals: Default::default(),
            created: Vec::new(),
        });
        let mut r = Reader::new(data.get(..code.end).ok_or(Error::Eof)?, code.start);
        let v = self.term(&mut r);
        self.frames.pop();
        let v = v?;
        self.deref(v)
    }

    // ---------------------------------------------------------- statements

    fn run(&mut self, table: usize, start: usize, end: usize) -> Result<Flow> {
        let data = self.data(table)?;
        let d = data.get(..end).ok_or(Error::Eof)?;
        let mut r = Reader::new(d, start);
        self.list(&mut r, end)
    }

    fn list(&mut self, r: &mut Reader, end: usize) -> Result<Flow> {
        while r.pos < end {
            match self.statement(r)? {
                Flow::Next => {}
                other => return Ok(other),
            }
        }
        Ok(Flow::Next)
    }

    fn statement(&mut self, r: &mut Reader) -> Result<Flow> {
        self.tick()?;
        let at = r.pos;
        let b = r.peek()?;
        if is_name_lead(b) {
            self.term(r)?;
            return Ok(Flow::Next);
        }
        let op = read_op(r)?;
        match op {
            0xa0 => {
                let pend = r.pkg_length()?;
                let cond = self.term(r)?;
                let cond = self.to_int(cond)?;
                let flow = if cond != 0 {
                    let f = self.list(r, pend)?;
                    r.pos = pend;
                    self.skip_else(r)?;
                    f
                } else {
                    r.pos = pend;
                    if r.pos < r.d_len() && r.peek()? == 0xa1 {
                        r.pos += 1;
                        let eend = r.pkg_length()?;
                        let f = self.list(r, eend)?;
                        r.pos = eend;
                        f
                    } else {
                        Flow::Next
                    }
                };
                Ok(flow)
            }
            0xa1 => {
                // An Else whose If was true is skipped by skip_else; one
                // met on its own is skipped here.
                let pend = r.pkg_length()?;
                r.pos = pend;
                Ok(Flow::Next)
            }
            0xa2 => {
                let pend = r.pkg_length()?;
                let cond_at = r.pos;
                loop {
                    self.tick()?;
                    r.pos = cond_at;
                    let c = self.term(r)?;
                    if self.to_int(c)? == 0 {
                        break;
                    }
                    match self.list(r, pend)? {
                        Flow::Break => break,
                        Flow::Return(v) => {
                            r.pos = pend;
                            return Ok(Flow::Return(v));
                        }
                        Flow::Next | Flow::Continue => {}
                    }
                }
                r.pos = pend;
                Ok(Flow::Next)
            }
            0xa4 => {
                let v = self.term(r)?;
                let v = self.deref_named_value(v)?;
                Ok(Flow::Return(v))
            }
            0xa5 => Ok(Flow::Break),
            0x9f => Ok(Flow::Continue),
            0xa3 | 0xcc => Ok(Flow::Next),
            // Named objects made by a method: Name, OperationRegion, Field...
            0x08 => {
                let n = r.name_string()?;
                let path = n.in_scope(&self.scope()).ok_or(Error::BadName)?;
                let v = self.term(r)?;
                self.create(path, Object::Data(v))?;
                Ok(Flow::Next)
            }
            0x5b80 => {
                let n = r.name_string()?;
                let path = n.in_scope(&self.scope()).ok_or(Error::BadName)?;
                let space = r.byte()?;
                let off = self.term(r)?;
                let off = self.to_int(off)?;
                let len = self.term(r)?;
                let len = self.to_int(len)?;
                self.ns.regions.insert(path.clone(), (space, off, len));
                let empty = Code {
                    table: 0,
                    start: 0,
                    end: 0,
                    scope: String::new(),
                };
                self.create(
                    path,
                    Object::Region {
                        space,
                        offset: empty.clone(),
                        length: empty,
                    },
                )?;
                Ok(Flow::Next)
            }
            0x5b81 | 0x5b86 | 0x5b87 | 0x14 | 0x10 | 0x5b82 | 0x5b01 | 0x5b02 => {
                // Declarations inside a method: load them like a table's.
                r.pos = at;
                self.declare(r)?;
                Ok(Flow::Next)
            }
            _ => {
                r.pos = at;
                self.term(r)?;
                Ok(Flow::Next)
            }
        }
    }

    fn skip_else(&mut self, r: &mut Reader) -> Result<()> {
        if r.pos < r.d_len() && r.peek()? == 0xa1 {
            r.pos += 1;
            let pend = r.pkg_length()?;
            r.pos = pend;
        }
        Ok(())
    }

    /// Declarations met while running: loaded into the namespace with the
    /// loader, then removed when the method returns.
    fn declare(&mut self, r: &mut Reader) -> Result<()> {
        let table = self.frames.last().map_or(0, |f| f.table);
        let scope = self.scope();
        let start = r.pos;
        let data = self.data(table)?;
        let before: Vec<String> = self.ns.objects.keys().cloned().collect();
        let mut probe = Reader::new(&data, start);
        // Find the end of this one declaration.
        let mut l = crate::Loader {
            ns: self.ns,
            t: table,
            d: &data,
        };
        l.skip_term(&mut probe, &scope, 0)?;
        let end = probe.pos;
        l.terms(start, end, &scope, 0)?;
        r.pos = end;
        let new: Vec<String> = self
            .ns
            .objects
            .keys()
            .filter(|k| !before.contains(k))
            .cloned()
            .collect();
        self.frame()?.created.extend(new);
        Ok(())
    }

    fn create(&mut self, path: String, o: Object) -> Result<()> {
        if self.ns.objects.len() >= 100_000 {
            return Err(Error::TooMany);
        }
        self.ns.objects.insert(path.clone(), o);
        self.frame()?.created.push(path);
        Ok(())
    }

    // ---------------------------------------------------------- terms

    /// Evaluate one term to a value.
    fn term(&mut self, r: &mut Reader) -> Result<Value> {
        self.tick()?;
        self.depth += 1;
        if self.depth > MAX_EXPR_DEPTH {
            self.depth -= 1;
            return Err(Error::TooDeep);
        }
        let v = self.term_inner(r);
        self.depth -= 1;
        v
    }

    fn term_inner(&mut self, r: &mut Reader) -> Result<Value> {
        let b = r.peek()?;
        if is_name_lead(b) {
            let n = r.name_string()?;
            let path = self.resolve(&n)?;
            let argc = match self.ns.objects.get(&path) {
                Some(Object::Method { args, .. }) => *args as usize,
                Some(Object::Builtin(Builtin::Osi)) => 1,
                _ => 0,
            };
            let mut args = Vec::with_capacity(argc);
            for _ in 0..argc {
                let v = self.term(r)?;
                args.push(self.deref_named_value(v)?);
            }
            return self.read_named(&path, args);
        }
        let at = r.pos;
        let op = read_op(r)?;
        let narrow = self.narrow();
        match op {
            0x00 => Ok(Value::Integer(0)),
            0x01 => Ok(Value::Integer(1)),
            0xff => Ok(Value::Integer(ones(narrow))),
            0x0a => Ok(self.int(r.uint(1)?)),
            0x0b => Ok(self.int(r.uint(2)?)),
            0x0c => Ok(self.int(r.uint(4)?)),
            0x0e => Ok(self.int(r.uint(8)?)),
            0x0d => {
                let mut s = String::new();
                loop {
                    match r.byte()? {
                        0 => break,
                        c => s.push(if c < 0x80 { c as char } else { '?' }),
                    }
                }
                Ok(Value::String(s))
            }
            0x5b30 => Ok(Value::Integer(2)),
            0x5b33 => {
                let t = self.host.now_ns() / 100;
                Ok(self.int(t))
            }
            0x5b31 => Ok(Value::Ref(Box::new(Ref::Debug))),
            0x60..=0x67 => {
                let i = (op - 0x60) as usize;
                Ok(self.frame()?.locals[i].clone())
            }
            0x68..=0x6e => {
                let i = (op - 0x68) as usize;
                Ok(self.frame()?.args[i].clone())
            }
            0x11 => {
                let pend = r.pkg_length()?;
                let size = self.term(r)?;
                let size = self.to_int(size)? as usize;
                if size > MAX_LEN || r.pos > pend {
                    return Err(Error::TooMany);
                }
                let mut b: Vec<u8> = r.slice(r.pos, pend)?.into();
                b.resize(size.max(b.len()), 0);
                r.pos = pend;
                Ok(Value::Buffer(b))
            }
            0x12 | 0x13 => {
                let pend = r.pkg_length()?;
                let n = if op == 0x12 {
                    r.byte()? as usize
                } else {
                    let v = self.term(r)?;
                    self.to_int(v)? as usize
                };
                if n > 4096 {
                    return Err(Error::TooMany);
                }
                let mut items = Vec::new();
                while r.pos < pend {
                    if is_name_lead(r.peek()?) {
                        let name = r.name_string()?;
                        items.push(Value::Reference(self.scope(), crate::name_to_text(&name)));
                    } else {
                        items.push(self.term(r)?);
                    }
                    if items.len() > 4096 {
                        return Err(Error::TooMany);
                    }
                }
                items.resize(n.max(items.len()), Value::Uninitialized);
                r.pos = pend;
                Ok(Value::Package(items))
            }
            // Store (TermArg, SuperName)
            0x70 => {
                let v = self.term(r)?;
                let v = self.deref_named_value(v)?;
                let t = self.supername(r)?;
                self.store(&t, v.clone())?;
                Ok(v)
            }
            // CopyObject (TermArg, SimpleName)
            0x9d => {
                let v = self.term(r)?;
                let v = self.deref_named_value(v)?;
                let t = self.supername(r)?;
                self.copy_to(&t, v.clone())?;
                Ok(v)
            }
            0x71 => {
                let t = self.supername(r)?;
                Ok(Value::Ref(Box::new(t)))
            }
            0x5b12 => {
                // CondRefOf (SimpleName, Target)
                let exists = if is_name_lead(r.peek()?) {
                    let n = r.name_string()?;
                    self.resolve(&n).ok().map(Ref::Named)
                } else {
                    Some(self.supername(r)?)
                };
                let t = self.target(r)?;
                match exists {
                    Some(rf) => {
                        if let Some(t) = t {
                            self.store(&t, Value::Ref(Box::new(rf)))?;
                        }
                        Ok(Value::Integer(ones(narrow)))
                    }
                    None => Ok(Value::Integer(0)),
                }
            }
            0x75 | 0x76 => {
                let t = self.supername(r)?;
                let v = self.read_ref(&t)?;
                let v = self.to_int(v)?;
                let n = if op == 0x75 {
                    v.wrapping_add(1)
                } else {
                    v.wrapping_sub(1)
                };
                let n = self.int(n);
                self.store(&t, n.clone())?;
                Ok(n)
            }
            0x72 | 0x74 | 0x77 | 0x79 | 0x7a | 0x7b | 0x7c | 0x7d | 0x7e | 0x7f | 0x85 => {
                let a = self.term(r)?;
                let a = self.to_int(a)?;
                let b = self.term(r)?;
                let b = self.to_int(b)?;
                let v = match op {
                    0x72 => a.wrapping_add(b),
                    0x74 => a.wrapping_sub(b),
                    0x77 => a.wrapping_mul(b),
                    0x79 => {
                        if b >= 64 {
                            0
                        } else {
                            a << b
                        }
                    }
                    0x7a => {
                        if b >= 64 {
                            0
                        } else {
                            a >> b
                        }
                    }
                    0x7b => a & b,
                    0x7c => !(a & b),
                    0x7d => a | b,
                    0x7e => !(a | b),
                    0x7f => a ^ b,
                    _ => {
                        if b == 0 {
                            return Err(Error::DivideByZero);
                        }
                        a % b
                    }
                };
                let v = self.int(v);
                if let Some(t) = self.target(r)? {
                    self.store(&t, v.clone())?;
                }
                Ok(v)
            }
            0x78 => {
                let a = self.term(r)?;
                let a = self.to_int(a)?;
                let b = self.term(r)?;
                let b = self.to_int(b)?;
                if b == 0 {
                    return Err(Error::DivideByZero);
                }
                let rem = self.int(a % b);
                let quo = self.int(a / b);
                if let Some(t) = self.target(r)? {
                    self.store(&t, rem)?;
                }
                if let Some(t) = self.target(r)? {
                    self.store(&t, quo.clone())?;
                }
                Ok(quo)
            }
            0x80..=0x82 => {
                let a = self.term(r)?;
                let a = self.to_int(a)?;
                let v = match op {
                    0x80 => !a,
                    // FindSetLeftBit / FindSetRightBit: 1-based, 0 if none.
                    0x81 if a != 0 => 64 - a.leading_zeros() as u64,
                    0x82 if a != 0 => a.trailing_zeros() as u64 + 1,
                    _ => 0,
                };
                let v = self.int(v);
                if let Some(t) = self.target(r)? {
                    self.store(&t, v.clone())?;
                }
                Ok(v)
            }
            0x83 => {
                // DerefOf: a reference, or a string naming an object.
                let v = self.term(r)?;
                match v {
                    Value::Ref(rf) => self.read_ref(&rf),
                    Value::String(s) => {
                        let n = parse_name_text(&s).ok_or(Error::BadName)?;
                        let p = self.resolve(&n)?;
                        self.read_named(&p, Vec::new())
                    }
                    Value::Reference(scope, name) => self.reference_value(&scope, &name),
                    other => Ok(other),
                }
            }
            0x73 => {
                let a = self.term(r)?;
                let a = self.deref_named_value(a)?;
                let b = self.term(r)?;
                let b = self.deref_named_value(b)?;
                let v = self.concat(a, b)?;
                if let Some(t) = self.target(r)? {
                    self.store(&t, v.clone())?;
                }
                Ok(v)
            }
            0x84 => {
                // ConcatenateResTemplate: join two resource templates,
                // dropping the first one's end tag.
                let a = self.term(r)?;
                let a = self.to_buffer(a)?;
                let b = self.term(r)?;
                let b = self.to_buffer(b)?;
                let mut out = a;
                if out.len() >= 2 && out[out.len() - 2] == 0x79 {
                    out.truncate(out.len() - 2);
                }
                out.extend_from_slice(&b);
                let v = Value::Buffer(out);
                if let Some(t) = self.target(r)? {
                    self.store(&t, v.clone())?;
                }
                Ok(v)
            }
            0x86 => {
                let t = self.supername(r)?;
                let v = self.term(r)?;
                let v = self.to_int(v)?;
                if let Ref::Named(p) = &t {
                    self.host.notify(p, v);
                }
                Ok(Value::Integer(0))
            }
            0x87 => {
                let t = self.supername(r)?;
                let v = self.read_ref(&t)?;
                let n = match self.deref(v)? {
                    Value::Buffer(b) => b.len(),
                    Value::String(s) => s.len(),
                    Value::Package(p) => p.len(),
                    _ => return Err(Error::BadType),
                };
                Ok(Value::Integer(n as u64))
            }
            0x88 => {
                // Index (Source, Index, Target): a reference to an element.
                let src = self.source_ref(r)?;
                let i = self.term(r)?;
                let i = self.to_int(i)? as usize;
                let rf = Ref::Elem(Box::new(src), i);
                // Check it exists now.
                self.read_ref(&rf)?;
                let v = Value::Ref(Box::new(rf));
                if let Some(t) = self.target(r)? {
                    self.store(&t, v.clone())?;
                }
                Ok(v)
            }
            0x89 => {
                // Match (Package, Op1, Obj1, Op2, Obj2, Start)
                let p = self.term(r)?;
                let p = match self.deref(p)? {
                    Value::Package(p) => p,
                    _ => return Err(Error::BadType),
                };
                let op1 = r.byte()?;
                let v1 = self.term(r)?;
                let v1 = self.to_int(v1)?;
                let op2 = r.byte()?;
                let v2 = self.term(r)?;
                let v2 = self.to_int(v2)?;
                let start = self.term(r)?;
                let start = self.to_int(start)? as usize;
                for (i, e) in p.iter().enumerate().skip(start) {
                    let Ok(x) = self.to_int(e.clone()) else {
                        continue;
                    };
                    if matches(op1, x, v1) && matches(op2, x, v2) {
                        return Ok(Value::Integer(i as u64));
                    }
                }
                Ok(Value::Integer(ones(narrow)))
            }
            0x8a | 0x8b | 0x8c | 0x8d | 0x8f | 0x5b13 => {
                let src = self.source_ref(r)?;
                let i = self.term(r)?;
                let i = self.to_int(i)?;
                let (bit_offset, bit_len) = match op {
                    0x8a => (i * 8, 32),
                    0x8b => (i * 8, 16),
                    0x8c => (i * 8, 8),
                    0x8d => (i, 1),
                    0x8f => (i * 8, 64),
                    _ => {
                        let n = self.term(r)?;
                        (i, self.to_int(n)?)
                    }
                };
                let n = r.name_string()?;
                let path = n.in_scope(&self.scope()).ok_or(Error::BadName)?;
                self.create(
                    path,
                    Object::BufferField {
                        source: src,
                        bit_offset,
                        bit_len,
                    },
                )?;
                Ok(Value::Integer(0))
            }
            0x8e => {
                let t = self.supername(r)?;
                let kind = match &t {
                    Ref::Named(p) => match self.ns.objects.get(p) {
                        Some(Object::Data(v)) => value_type(v),
                        Some(Object::Field { .. }) => 5,
                        Some(Object::Device) => 6,
                        Some(Object::Event) => 7,
                        Some(Object::Method { .. }) | Some(Object::Builtin(_)) => 8,
                        Some(Object::Mutex { .. }) => 9,
                        Some(Object::Region { .. }) => 10,
                        Some(Object::PowerResource { .. }) => 11,
                        Some(Object::Processor { .. }) => 12,
                        Some(Object::ThermalZone) => 13,
                        Some(Object::BufferField { .. }) => 14,
                        _ => 0,
                    },
                    other => {
                        let v = self.read_ref(other)?;
                        value_type(&v)
                    }
                };
                Ok(Value::Integer(kind))
            }
            0x90 | 0x91 => {
                let a = self.term(r)?;
                let a = self.to_int(a)? != 0;
                let b = self.term(r)?;
                let b = self.to_int(b)? != 0;
                let v = if op == 0x90 { a && b } else { a || b };
                Ok(Value::Integer(if v { ones(narrow) } else { 0 }))
            }
            0x92 => {
                let a = self.term(r)?;
                let a = self.to_int(a)?;
                Ok(Value::Integer(if a == 0 { ones(narrow) } else { 0 }))
            }
            0x93..=0x95 => {
                let a = self.term(r)?;
                let a = self.deref_named_value(a)?;
                let b = self.term(r)?;
                let b = self.deref_named_value(b)?;
                let ord = self.compare(a, b)?;
                let v = match op {
                    0x93 => ord == core::cmp::Ordering::Equal,
                    0x94 => ord == core::cmp::Ordering::Greater,
                    _ => ord == core::cmp::Ordering::Less,
                };
                Ok(Value::Integer(if v { ones(narrow) } else { 0 }))
            }
            0x96..=0x99 => {
                let a = self.term(r)?;
                let a = self.deref_named_value(a)?;
                let v = match op {
                    0x96 => Value::Buffer(self.to_buffer(a)?),
                    0x99 => {
                        let v = match a {
                            Value::String(s) => parse_int_str(&s),
                            other => self.to_int(other)?,
                        };
                        self.int(v)
                    }
                    0x97 => Value::String(match a {
                        Value::Buffer(b) => b
                            .iter()
                            .map(|x| x.to_string())
                            .collect::<Vec<_>>()
                            .join(","),
                        other => self.to_int(other)?.to_string(),
                    }),
                    _ => Value::String(match a {
                        Value::Buffer(b) => b
                            .iter()
                            .map(|x| alloc::format!("0x{:02X}", x))
                            .collect::<Vec<_>>()
                            .join(","),
                        Value::String(s) => s,
                        other => alloc::format!("{:X}", self.to_int(other)?),
                    }),
                };
                if let Some(t) = self.target(r)? {
                    self.store(&t, v.clone())?;
                }
                Ok(v)
            }
            0x9c => {
                // ToString (Buffer, Length, Target)
                let a = self.term(r)?;
                let a = self.to_buffer(a)?;
                let n = self.term(r)?;
                let n = self.to_int(n)? as usize;
                let s: String = a
                    .iter()
                    .take(n)
                    .take_while(|&&c| c != 0)
                    .map(|&c| if c < 0x80 { c as char } else { '?' })
                    .collect();
                let v = Value::String(s);
                if let Some(t) = self.target(r)? {
                    self.store(&t, v.clone())?;
                }
                Ok(v)
            }
            0x9e => {
                let a = self.term(r)?;
                let a = self.deref_named_value(a)?;
                let i = self.term(r)?;
                let i = self.to_int(i)? as usize;
                let n = self.term(r)?;
                let n = self.to_int(n)? as usize;
                let v = match a {
                    Value::String(s) => Value::String(s.chars().skip(i).take(n).collect()),
                    other => {
                        let b = self.to_buffer(other)?;
                        let end = i.saturating_add(n).min(b.len());
                        Value::Buffer(b.get(i.min(end)..end).unwrap_or(&[]).into())
                    }
                };
                if let Some(t) = self.target(r)? {
                    self.store(&t, v.clone())?;
                }
                Ok(v)
            }
            0x5b21 => {
                let us = self.term(r)?;
                let us = self.to_int(us)?.min(100);
                self.host.stall_us(us);
                Ok(Value::Integer(0))
            }
            0x5b22 => {
                let ms = self.term(r)?;
                let ms = self.to_int(ms)?.min(MAX_SLEEP_MS);
                self.host.sleep_ms(ms);
                Ok(Value::Integer(0))
            }
            0x5b23 => {
                // Acquire (Mutex, Timeout): one interpreter, so always got.
                self.supername(r)?;
                r.uint(2)?;
                Ok(Value::Integer(0))
            }
            0x5b24 | 0x5b26 | 0x5b27 => {
                self.supername(r)?;
                Ok(Value::Integer(0))
            }
            0x5b25 => {
                self.supername(r)?;
                self.term(r)?;
                Ok(Value::Integer(0))
            }
            0x5b28 | 0x5b29 => {
                let a = self.term(r)?;
                let a = self.to_int(a)?;
                let v = if op == 0x5b28 { from_bcd(a) } else { to_bcd(a) };
                let v = self.int(v);
                if let Some(t) = self.target(r)? {
                    self.store(&t, v.clone())?;
                }
                Ok(v)
            }
            0x5b32 => {
                r.byte()?;
                r.uint(4)?;
                self.term(r)?;
                Err(Error::Fatal)
            }
            _ => {
                let name = opcodes::lookup(op).map_or("unknown", |o| o.name);
                if opcodes::lookup(op).is_none() {
                    return Err(Error::UnknownOpcode(op, at));
                }
                Err(Error::Unsupported(name))
            }
        }
    }

    /// Resolve a name used in the current scope.
    fn resolve(&self, n: &NameStr) -> Result<String> {
        let scope = self.scope();
        self.ns
            .resolve(&scope, n)
            .ok_or_else(|| Error::NotFound(crate::name_to_text(n)))
    }

    /// A package element that is a name: the named object's value.
    fn reference_value(&mut self, scope: &str, name: &str) -> Result<Value> {
        let n = parse_name_text(name).ok_or(Error::BadName)?;
        let p = self
            .ns
            .resolve(scope, &n)
            .ok_or_else(|| Error::NotFound(name.into()))?;
        self.read_named(&p, Vec::new())
    }

    /// A SuperName (or SimpleName): where to store or what to refer to.
    fn supername(&mut self, r: &mut Reader) -> Result<Ref> {
        let b = r.peek()?;
        if is_name_lead(b) {
            let n = r.name_string()?;
            return Ok(Ref::Named(self.resolve(&n)?));
        }
        let depth = self.frames.len().saturating_sub(1);
        match b {
            0x60..=0x67 => {
                r.pos += 1;
                Ok(Ref::Local(depth, b - 0x60))
            }
            0x68..=0x6e => {
                r.pos += 1;
                // An argument holding a reference stands for its target.
                if let Value::Ref(rf) = &self.frame()?.args[(b - 0x68) as usize] {
                    return Ok((**rf).clone());
                }
                Ok(Ref::Arg(depth, b - 0x68))
            }
            0x5b if r.slice(r.pos, r.pos + 2)? == [0x5b, 0x31] => {
                r.pos += 2;
                Ok(Ref::Debug)
            }
            _ => match self.term(r)? {
                Value::Ref(rf) => Ok(*rf),
                _ => Err(Error::BadType),
            },
        }
    }

    /// A Target: a SuperName or NullName (nothing).
    fn target(&mut self, r: &mut Reader) -> Result<Option<Ref>> {
        if r.peek()? == 0 {
            r.pos += 1;
            return Ok(None);
        }
        self.supername(r).map(Some)
    }

    /// The source of Index / CreateField: a reference when it names
    /// something, else a temporary.
    fn source_ref(&mut self, r: &mut Reader) -> Result<Ref> {
        let b = r.peek()?;
        if is_name_lead(b) {
            let save = r.pos;
            let n = r.name_string()?;
            let p = self.resolve(&n)?;
            if matches!(
                self.ns.objects.get(&p),
                Some(Object::Data(_)) | Some(Object::BufferField { .. })
            ) {
                return Ok(Ref::Named(p));
            }
            r.pos = save;
        } else if (0x60..=0x6e).contains(&b) {
            return self.supername(r);
        }
        let v = self.term(r)?;
        match v {
            Value::Ref(rf) => Ok(*rf),
            other => Ok(Ref::TempElem(Box::new(other), usize::MAX)),
        }
    }

    // ---------------------------------------------------------- references

    fn read_ref(&mut self, rf: &Ref) -> Result<Value> {
        match rf {
            Ref::Named(p) => self.read_named(p, Vec::new()),
            Ref::Local(d, i) => self
                .frames
                .get(*d)
                .map(|f| f.locals[*i as usize].clone())
                .ok_or(Error::BadType),
            Ref::Arg(d, i) => self
                .frames
                .get(*d)
                .map(|f| f.args[*i as usize].clone())
                .ok_or(Error::BadType),
            Ref::TempElem(v, usize::MAX) => Ok((**v).clone()),
            Ref::TempElem(v, i) => elem(v, *i),
            Ref::Elem(base, i) => {
                let v = self.read_ref(base)?;
                let v = self.deref(v)?;
                match elem(&v, *i)? {
                    Value::Reference(scope, name) => self.reference_value(&scope, &name),
                    other => Ok(other),
                }
            }
            Ref::Debug => Ok(Value::Uninitialized),
        }
    }

    /// Store with the implicit conversions of `Store`.
    fn store(&mut self, t: &Ref, v: Value) -> Result<()> {
        let v = self.deref_named_value(v)?;
        match t {
            Ref::Debug => {
                self.host.log(&alloc::format!("Debug: {:?}", v));
                Ok(())
            }
            Ref::Named(p) => match self.ns.objects.get(p).cloned() {
                Some(Object::Data(old)) => {
                    let new = self.convert_like(&old, v)?;
                    self.ns.objects.insert(p.clone(), Object::Data(new));
                    Ok(())
                }
                Some(Object::Field { .. }) => self.write_field(p, v),
                Some(Object::BufferField {
                    source,
                    bit_offset,
                    bit_len,
                }) => {
                    let mut buf = {
                        let v = self.read_ref(&source)?;
                        self.to_buffer(v)?
                    };
                    let bits = self.to_buffer(v)?;
                    set_bits(&mut buf, bit_offset, bit_len, &bits)?;
                    self.store_raw(&source, Value::Buffer(buf))
                }
                Some(Object::Alias(target)) => self.store(&Ref::Named(target), v),
                _ => Err(Error::BadType),
            },
            Ref::Arg(d, i) => {
                if let Some(Value::Ref(rf)) =
                    self.frames.get(*d).map(|f| f.args[*i as usize].clone())
                {
                    return self.store(&rf, v);
                }
                self.store_raw(t, v)
            }
            _ => self.store_raw(t, v),
        }
    }

    /// CopyObject: replace, no conversion.
    fn copy_to(&mut self, t: &Ref, v: Value) -> Result<()> {
        match t {
            Ref::Named(p) => {
                self.ns.objects.insert(p.clone(), Object::Data(v));
                Ok(())
            }
            _ => self.store_raw(t, v),
        }
    }

    /// Put a value where a reference points, as it is.
    fn store_raw(&mut self, t: &Ref, v: Value) -> Result<()> {
        match t {
            Ref::Named(p) => match self.ns.objects.get(p) {
                Some(Object::Data(_)) | None => {
                    self.ns.objects.insert(p.clone(), Object::Data(v));
                    Ok(())
                }
                _ => self.store(t, v),
            },
            Ref::Local(d, i) => {
                let f = self.frames.get_mut(*d).ok_or(Error::BadType)?;
                f.locals[*i as usize] = v;
                Ok(())
            }
            Ref::Arg(d, i) => {
                let f = self.frames.get_mut(*d).ok_or(Error::BadType)?;
                f.args[*i as usize] = v;
                Ok(())
            }
            Ref::Elem(base, i) => {
                let cur = self.read_ref(base)?;
                let mut cur = self.deref(cur)?;
                match &mut cur {
                    Value::Package(p) => {
                        let slot = p.get_mut(*i).ok_or(Error::BadType)?;
                        *slot = v;
                    }
                    Value::Buffer(b) => {
                        let x = self.to_int(v)? as u8;
                        *b.get_mut(*i).ok_or(Error::BadType)? = x;
                    }
                    _ => return Err(Error::BadType),
                }
                self.store_raw(base, cur)
            }
            Ref::TempElem(..) => Ok(()), // a temporary: nothing to keep
            Ref::Debug => self.store(t, v),
        }
    }

    /// A value stored into an object of `old`'s type takes that type.
    fn convert_like(&mut self, old: &Value, v: Value) -> Result<Value> {
        Ok(match (old, &v) {
            (Value::Integer(_), Value::Buffer(_) | Value::String(_)) => {
                let x = self.to_int(v)?;
                self.int(x)
            }
            (Value::Buffer(ob), Value::Integer(_) | Value::String(_)) => {
                let mut b = self.to_buffer(v)?;
                b.resize(ob.len(), 0);
                Value::Buffer(b)
            }
            (Value::String(_), Value::Integer(_) | Value::Buffer(_)) => {
                Value::String(self.to_string_value(v)?)
            }
            _ => v,
        })
    }

    // ---------------------------------------------------------- conversions

    /// Follow references (and names in packages) to a plain value.
    fn deref(&mut self, v: Value) -> Result<Value> {
        let mut v = v;
        for _ in 0..8 {
            v = match v {
                Value::Ref(rf) => match *rf {
                    Ref::Named(ref p)
                        if !matches!(
                            self.ns.objects.get(p),
                            Some(Object::Data(_))
                                | Some(Object::Field { .. })
                                | Some(Object::BufferField { .. })
                        ) =>
                    {
                        return Ok(Value::Ref(rf));
                    }
                    other => self.read_ref(&other)?,
                },
                Value::Reference(scope, name) => self.reference_value(&scope, &name)?,
                other => return Ok(other),
            };
        }
        Err(Error::TooDeep)
    }

    /// Values used as operands: references are read.
    fn deref_named_value(&mut self, v: Value) -> Result<Value> {
        match v {
            Value::Ref(_) | Value::Reference(..) => self.deref(v),
            other => Ok(other),
        }
    }

    fn to_int(&mut self, v: Value) -> Result<u64> {
        let narrow = self.narrow();
        let v = self.deref(v)?;
        let x = match v {
            Value::Integer(x) => x,
            Value::Buffer(b) => b
                .iter()
                .take(if narrow { 4 } else { 8 })
                .rev()
                .fold(0u64, |a, &c| (a << 8) | c as u64),
            Value::String(s) => parse_hex(&s),
            Value::Uninitialized => return Err(Error::BadType),
            _ => return Err(Error::BadType),
        };
        Ok(if narrow { x & 0xffff_ffff } else { x })
    }

    fn to_buffer(&mut self, v: Value) -> Result<Vec<u8>> {
        let narrow = self.narrow();
        Ok(match self.deref(v)? {
            Value::Buffer(b) => b,
            Value::Integer(x) => x.to_le_bytes()[..if narrow { 4 } else { 8 }].into(),
            Value::String(s) => {
                let mut b: Vec<u8> = s.into_bytes();
                if !b.is_empty() {
                    b.push(0);
                }
                b
            }
            _ => return Err(Error::BadType),
        })
    }

    fn to_string_value(&mut self, v: Value) -> Result<String> {
        Ok(match self.deref(v)? {
            Value::String(s) => s,
            Value::Integer(x) => alloc::format!("{:X}", x),
            Value::Buffer(b) => b
                .iter()
                .map(|x| alloc::format!("{:02X}", x))
                .collect::<Vec<_>>()
                .join(" "),
            _ => return Err(Error::BadType),
        })
    }

    fn concat(&mut self, a: Value, b: Value) -> Result<Value> {
        Ok(match a {
            Value::Integer(x) => {
                let narrow = self.narrow();
                let mut out: Vec<u8> = x.to_le_bytes()[..if narrow { 4 } else { 8 }].into();
                let y = self.to_int(b)?;
                out.extend_from_slice(&y.to_le_bytes()[..if narrow { 4 } else { 8 }]);
                Value::Buffer(out)
            }
            Value::String(s) => {
                let mut s = s;
                s.push_str(&self.to_string_value(b)?);
                Value::String(s)
            }
            Value::Buffer(mut x) => {
                x.extend_from_slice(&self.to_buffer(b)?);
                Value::Buffer(x)
            }
            _ => return Err(Error::BadType),
        })
    }

    fn compare(&mut self, a: Value, b: Value) -> Result<core::cmp::Ordering> {
        Ok(match a {
            Value::Integer(x) => x.cmp(&self.to_int(b)?),
            Value::String(s) => {
                let t = self.to_string_value(b)?;
                s.as_bytes().cmp(t.as_bytes())
            }
            Value::Buffer(x) => {
                let y = self.to_buffer(b)?;
                x.cmp(&y)
            }
            _ => return Err(Error::BadType),
        })
    }

    /// Bits read from a field: an integer if they fit, else a buffer.
    fn bits_value(&self, bytes: &[u8], bit_len: u64) -> Value {
        let width = if self.narrow() { 32 } else { 64 };
        if bit_len <= width {
            Value::Integer(
                bytes
                    .iter()
                    .take(8)
                    .rev()
                    .fold(0u64, |a, &c| (a << 8) | c as u64),
            )
        } else {
            Value::Buffer(bytes.into())
        }
    }

    // ---------------------------------------------------------- fields

    /// Address space, base address and length of a region.
    fn region(&mut self, path: &str) -> Result<(u8, u64, u64)> {
        if let Some(r) = self.ns.regions.get(path) {
            return Ok(*r);
        }
        let Some(Object::Region {
            space,
            offset,
            length,
        }) = self.ns.objects.get(path).cloned()
        else {
            return Err(Error::NotFound(path.into()));
        };
        let off = self.eval_code(&offset)?;
        let off = self.to_int(off)?;
        let len = self.eval_code(&length)?;
        let len = self.to_int(len)?;
        self.ns.regions.insert(path.into(), (space, off, len));
        Ok((space, off, len))
    }

    /// PCI segment, bus, device, function of the device a region is in.
    fn pci_of(&mut self, region: &str) -> Result<(u16, u8, u8, u8)> {
        let dev = crate::parent(region).ok_or(Error::BadName)?;
        let adr = self
            .optional_int(&alloc::format!("{}._ADR", dev))?
            .unwrap_or(0);
        // The bus and segment of the nearest root bridge above.
        let mut at = Some(dev.clone());
        let (mut bus, mut seg) = (0, 0);
        while let Some(p) = at {
            if let Some(b) = self.optional_int(&alloc::format!("{}._BBN", p))? {
                bus = b;
                seg = self
                    .optional_int(&alloc::format!("{}._SEG", p))?
                    .unwrap_or(0);
                break;
            }
            at = crate::parent(&p).filter(|x| x != "\\");
        }
        Ok((
            seg as u16,
            bus as u8,
            (adr >> 16) as u8,
            (adr & 0xffff) as u8,
        ))
    }

    fn optional_int(&mut self, path: &str) -> Result<Option<u64>> {
        if !self.ns.objects.contains_key(path) {
            return Ok(None);
        }
        let v = self.read_named(path, Vec::new())?;
        Ok(Some(self.to_int(v)?))
    }

    fn unit_read(&mut self, region: &str, byte_off: u64, w: u8) -> Result<u64> {
        let (space, base, len) = self.region(region)?;
        if byte_off.saturating_add(w as u64) > len {
            return Err(Error::BadType);
        }
        let addr = base.wrapping_add(byte_off);
        Ok(match space {
            0 => self.host.read_mem(addr, w),
            1 => self.host.read_io(addr as u16, w),
            2 => {
                let (s, b, d, f) = self.pci_of(region)?;
                self.host.read_pci(s, b, d, f, addr as u16, w)
            }
            3 => {
                let mut v = 0u64;
                for i in 0..w as u64 {
                    let x = self
                        .host
                        .read_ec((addr + i) as u8)
                        .ok_or(Error::Unsupported("embedded controller"))?;
                    v |= (x as u64) << (8 * i);
                }
                v
            }
            _ => return Err(Error::Unsupported("operation region space")),
        })
    }

    fn unit_write(&mut self, region: &str, byte_off: u64, w: u8, v: u64) -> Result<()> {
        let (space, base, len) = self.region(region)?;
        if byte_off.saturating_add(w as u64) > len {
            return Err(Error::BadType);
        }
        let addr = base.wrapping_add(byte_off);
        match space {
            0 => self.host.write_mem(addr, w, v),
            1 => self.host.write_io(addr as u16, w, v),
            2 => {
                let (s, b, d, f) = self.pci_of(region)?;
                self.host.write_pci(s, b, d, f, addr as u16, w, v);
            }
            3 => {
                for i in 0..w as u64 {
                    self.host
                        .write_ec((addr + i) as u8, (v >> (8 * i)) as u8)
                        .ok_or(Error::Unsupported("embedded controller"))?;
                }
            }
            _ => return Err(Error::Unsupported("operation region space")),
        }
        Ok(())
    }

    fn field_info(&self, path: &str) -> Result<(FieldKind, u64, u64, u8, u8)> {
        match self.ns.objects.get(path) {
            Some(Object::Field {
                kind,
                bit_offset,
                bit_len,
                access,
                update,
                ..
            }) => Ok((kind.clone(), *bit_offset, *bit_len, *access, *update)),
            _ => Err(Error::NotFound(path.into())),
        }
    }

    /// Read units of `w` bytes covering the field, through `get`.
    fn read_field(&mut self, path: &str) -> Result<Value> {
        let (kind, off, len, access, _) = self.field_info(path)?;
        if len == 0 || len > (MAX_LEN as u64) * 8 {
            return Err(Error::BadType);
        }
        let w = width(access);
        let unit = w as u64 * 8;
        let first = off / unit;
        let last = (off + len - 1) / unit;
        let mut raw = Vec::new();
        for u in first..=last {
            self.tick()?;
            let v = self.unit_get(&kind, u * w as u64, w)?;
            raw.extend_from_slice(&v.to_le_bytes()[..w as usize]);
        }
        let bits = get_bits(&raw, off - first * unit, len)?;
        Ok(self.bits_value(&bits, len))
    }

    fn write_field(&mut self, path: &str, v: Value) -> Result<()> {
        let (kind, off, len, access, update) = self.field_info(path)?;
        if len == 0 || len > (MAX_LEN as u64) * 8 {
            return Err(Error::BadType);
        }
        let data = self.to_buffer(v)?;
        let w = width(access);
        let unit = w as u64 * 8;
        let first = off / unit;
        let last = (off + len - 1) / unit;
        let mut written = 0u64;
        for u in first..=last {
            self.tick()?;
            let lo = (u * unit).max(off);
            let hi = ((u + 1) * unit).min(off + len);
            let n = hi - lo;
            let bits =
                get_bits(&data, written, n).unwrap_or_else(|_| vec![0; n.div_ceil(8) as usize]);
            let mut chunk = 0u64;
            for (i, b) in bits.iter().enumerate().take(8) {
                chunk |= (*b as u64) << (8 * i);
            }
            let shift = lo - u * unit;
            let mask = if n >= 64 {
                u64::MAX
            } else {
                ((1u64 << n) - 1) << shift
            };
            let full = if unit >= 64 {
                u64::MAX
            } else {
                (1u64 << unit) - 1
            };
            let base = if mask == full {
                0
            } else {
                match update {
                    1 => full,
                    2 => 0,
                    _ => self.unit_get(&kind, u * w as u64, w)?,
                }
            };
            let value = (base & !mask) | ((chunk << shift) & mask);
            self.unit_put(&kind, u * w as u64, w, value)?;
            written += n;
        }
        Ok(())
    }

    fn unit_get(&mut self, kind: &FieldKind, byte_off: u64, w: u8) -> Result<u64> {
        match kind {
            FieldKind::Region { region } => self.unit_read(region, byte_off, w),
            FieldKind::Bank {
                region,
                bank,
                value,
            } => {
                let v = self.eval_code(value)?;
                self.store(&Ref::Named(bank.clone()), v)?;
                self.unit_read(region, byte_off, w)
            }
            FieldKind::Index { index, data } => {
                self.store(&Ref::Named(index.clone()), Value::Integer(byte_off))?;
                let v = self.read_field(data)?;
                self.to_int(v)
            }
        }
    }

    fn unit_put(&mut self, kind: &FieldKind, byte_off: u64, w: u8, v: u64) -> Result<()> {
        match kind {
            FieldKind::Region { region } => self.unit_write(region, byte_off, w, v),
            FieldKind::Bank {
                region,
                bank,
                value,
            } => {
                let b = self.eval_code(value)?;
                self.store(&Ref::Named(bank.clone()), b)?;
                self.unit_write(region, byte_off, w, v)
            }
            FieldKind::Index { index, data } => {
                self.store(&Ref::Named(index.clone()), Value::Integer(byte_off))?;
                self.write_field(data, Value::Integer(v))
            }
        }
    }
}

fn width(access: u8) -> u8 {
    match access {
        2 => 2,
        3 => 4,
        4 => 8,
        _ => 1,
    }
}

/// `len` bits of `data` from bit `off`, as bytes (little-endian).
pub fn get_bits(data: &[u8], off: u64, len: u64) -> Result<Vec<u8>> {
    let mut out = vec![0u8; len.div_ceil(8) as usize];
    for i in 0..len {
        let src = off + i;
        let byte = *data.get((src / 8) as usize).ok_or(Error::BadType)?;
        if byte >> (src % 8) & 1 != 0 {
            out[(i / 8) as usize] |= 1 << (i % 8);
        }
    }
    Ok(out)
}

fn set_bits(data: &mut [u8], off: u64, len: u64, bits: &[u8]) -> Result<()> {
    for i in 0..len {
        let bit = bits
            .get((i / 8) as usize)
            .is_some_and(|b| b >> (i % 8) & 1 != 0);
        let dst = off + i;
        let byte = data.get_mut((dst / 8) as usize).ok_or(Error::BadType)?;
        if bit {
            *byte |= 1 << (dst % 8);
        } else {
            *byte &= !(1 << (dst % 8));
        }
    }
    Ok(())
}

fn elem(v: &Value, i: usize) -> Result<Value> {
    match v {
        Value::Package(p) => p.get(i).cloned().ok_or(Error::BadType),
        Value::Buffer(b) => b
            .get(i)
            .map(|&x| Value::Integer(x as u64))
            .ok_or(Error::BadType),
        Value::String(s) => s
            .as_bytes()
            .get(i)
            .map(|&x| Value::Integer(x as u64))
            .ok_or(Error::BadType),
        _ => Err(Error::BadType),
    }
}

fn value_type(v: &Value) -> u64 {
    match v {
        Value::Uninitialized => 0,
        Value::Integer(_) => 1,
        Value::String(_) => 2,
        Value::Buffer(_) => 3,
        Value::Package(_) => 4,
        _ => 0,
    }
}

fn matches(op: u8, x: u64, v: u64) -> bool {
    match op {
        0 => true,
        1 => x == v,
        2 => x <= v,
        3 => x < v,
        4 => x >= v,
        5 => x > v,
        _ => false,
    }
}

fn from_bcd(mut v: u64) -> u64 {
    let (mut out, mut mul) = (0u64, 1u64);
    while v != 0 {
        out = out.wrapping_add((v & 0xf) * mul);
        mul = mul.wrapping_mul(10);
        v >>= 4;
    }
    out
}

fn to_bcd(mut v: u64) -> u64 {
    let (mut out, mut shift) = (0u64, 0u32);
    while v != 0 && shift < 64 {
        out |= (v % 10) << shift;
        v /= 10;
        shift += 4;
    }
    out
}

/// Implicit string to integer: hexadecimal digits (ACPI's rule).
fn parse_hex(s: &str) -> u64 {
    let s = s.trim().trim_start_matches("0x").trim_start_matches("0X");
    let mut v = 0u64;
    for c in s.chars() {
        match c.to_digit(16) {
            Some(d) => v = v.wrapping_mul(16).wrapping_add(d as u64),
            None => break,
        }
    }
    v
}

/// ToInteger on a string: decimal, or hexadecimal with 0x.
fn parse_int_str(s: &str) -> u64 {
    let t = s.trim();
    if t.starts_with("0x") || t.starts_with("0X") {
        return parse_hex(t);
    }
    let mut v = 0u64;
    for c in t.chars() {
        match c.to_digit(10) {
            Some(d) => v = v.wrapping_mul(10).wrapping_add(d as u64),
            None => break,
        }
    }
    v
}

/// A name in ASL notation back into a NameStr.
fn parse_name_text(s: &str) -> Option<NameStr> {
    let mut n = NameStr::default();
    let mut rest = s;
    if let Some(x) = rest.strip_prefix('\\') {
        n.root = true;
        rest = x;
    }
    while let Some(x) = rest.strip_prefix('^') {
        n.up += 1;
        rest = x;
    }
    for seg in rest.split('.').filter(|x| !x.is_empty()) {
        let b = seg.as_bytes();
        if b.is_empty() || b.len() > 4 {
            return None;
        }
        let mut s4 = [b'_'; 4];
        s4[..b.len()].copy_from_slice(b);
        n.segs.push(s4);
    }
    Some(n)
}

/// What `_OSI` answers: the same as Linux (Windows versions and a few
/// features yes; "Linux" and anything else no).
pub fn osi(s: &str) -> bool {
    s.starts_with("Windows 20")
        || s == "Windows 2001 SP1"
        || s == "Windows 2001 SP2"
        || s == "Windows 2001.1"
        || s == "Windows 2001.1 SP1"
        || s == "Windows 2006 SP1"
        || s == "Windows 2006 SP2"
        || matches!(
            s,
            "Module Device"
                | "Processor Device"
                | "3.0 _SCP Extensions"
                | "Processor Aggregator Device"
                | "Extended Address Space Descriptor"
        )
}

impl Reader<'_> {
    fn d_len(&self) -> usize {
        self.data_len()
    }
}
