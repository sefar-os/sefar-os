// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Host tests: `cargo test` in crates/aml.

use super::*;
use alloc::vec;

const QEMU_DSDT: &[u8] = include_bytes!("../tests/fixtures/qemu-q35-dsdt.aml");

/// A table around `body`, revision `rev`.
fn table(sig: &[u8; 4], rev: u8, body: &[u8]) -> Vec<u8> {
    let mut t = Vec::new();
    t.extend_from_slice(sig);
    t.extend_from_slice(&((36 + body.len()) as u32).to_le_bytes());
    t.push(rev);
    t.resize(36, 0);
    t.extend_from_slice(body);
    t
}

/// PkgLength encoding for a package whose contents (after the PkgLength)
/// are `n` bytes long.
fn pkg(n: usize) -> Vec<u8> {
    if n + 1 < 0x40 {
        vec![(n + 1) as u8]
    } else {
        let total = n + 2;
        assert!(total < 0x1000);
        vec![0x40 | (total & 0x0f) as u8, (total >> 4) as u8]
    }
}

#[test]
fn pkg_length_forms() {
    // One byte: the length is bits 5-0.
    let mut r = Reader::new(&[0x05], 0);
    assert_eq!(r.pkg_length_raw(), Ok(5));
    // Two bytes: low nibble, then the next byte shifted by 4.
    let mut r = Reader::new(&[0x4a, 0x12], 0);
    assert_eq!(r.pkg_length_raw(), Ok(0x12a));
    // Four bytes.
    let mut r = Reader::new(&[0xc1, 0x02, 0x03, 0x04], 0);
    assert_eq!(r.pkg_length_raw(), Ok(0x0403021));
    // Bits 5-4 set with following bytes: invalid.
    let mut r = Reader::new(&[0x70, 0x00], 0);
    assert_eq!(r.pkg_length_raw(), Err(Error::BadPkgLength));
    // Past the end of the data.
    let mut r = Reader::new(&[0x3f], 0);
    assert_eq!(r.pkg_length(), Err(Error::BadPkgLength));
}

#[test]
fn name_strings() {
    let mut r = Reader::new(b"\\_SB_", 0);
    let n = r.name_string().unwrap();
    assert_eq!(n.in_scope("\\FOO_").unwrap(), "\\_SB_");
    let mut r = Reader::new(b"\x2ePCI0LPCB", 0);
    assert_eq!(
        r.name_string().unwrap().in_scope("\\_SB_").unwrap(),
        "\\_SB_.PCI0.LPCB"
    );
    let mut r = Reader::new(b"^^\x2f\x03AAAABBBBCCCC", 0);
    assert_eq!(
        r.name_string()
            .unwrap()
            .in_scope("\\X___.Y___.Z___")
            .unwrap(),
        "\\X___.AAAA.BBBB.CCCC"
    );
    // Too many parents.
    let mut r = Reader::new(b"^^ABCD", 0);
    assert_eq!(r.name_string().unwrap().in_scope("\\X___"), None);
    // A segment must start with a letter or `_`.
    let mut r = Reader::new(b"1ABC", 0);
    assert_eq!(r.name_string(), Err(Error::BadName));
}

#[test]
fn search_rule_only_for_single_plain_segments() {
    let mut ns = Namespace::new();
    ns.objects
        .insert("\\FOO_".into(), Object::Data(Value::Integer(1)));
    ns.objects.insert("\\_SB_.DEV_".into(), Object::Device);
    let plain = NameStr {
        segs: vec![*b"FOO_"],
        ..Default::default()
    };
    // Found by going up from \_SB_.DEV_.
    assert_eq!(ns.resolve("\\_SB_.DEV_", &plain).as_deref(), Some("\\FOO_"));
    // A two-segment name is not searched.
    let two = NameStr {
        segs: vec![*b"DEV_", *b"FOO_"],
        ..Default::default()
    };
    assert_eq!(ns.resolve("\\_SB_", &two), None);
    // A parent prefix is not searched either.
    let up = NameStr {
        up: 1,
        segs: vec![*b"FOO_"],
        ..Default::default()
    };
    assert_eq!(ns.resolve("\\_SB_.DEV_", &up), None);
}

#[test]
fn integers_are_32_bits_in_old_tables() {
    // Name (ONES, Ones); Name (BIG_, 0x1122334455667788)
    let body = [
        &[0x08][..],
        b"ONES",
        &[0xff],
        &[0x08],
        b"BIG_",
        &[0x0e, 0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11],
    ]
    .concat();
    let mut old = Namespace::new();
    old.load_table(&table(b"DSDT", 1, &body)).unwrap();
    assert_eq!(
        old.get("\\ONES"),
        Some(&Object::Data(Value::Integer(0xffff_ffff)))
    );
    assert_eq!(
        old.get("\\BIG_"),
        Some(&Object::Data(Value::Integer(0x5566_7788)))
    );
    let mut new = Namespace::new();
    new.load_table(&table(b"DSDT", 2, &body)).unwrap();
    assert_eq!(
        new.get("\\ONES"),
        Some(&Object::Data(Value::Integer(u64::MAX)))
    );
}

#[test]
fn methods_are_kept_as_byte_ranges_and_calls_use_their_arity() {
    // Method (M2__, 2) { Return (Arg0) }
    let body_m = [&[0x14][..], &pkg(4 + 1 + 2), b"M2__", &[0x02, 0xa4, 0x68]].concat();
    // At module level: If (M2__ (One, Zero)) { } — the call takes 2 args.
    let iff = [&[0xa0][..], &pkg(4 + 2), b"M2__", &[0x01, 0x00]].concat();
    let mut ns = Namespace::new();
    ns.load_table(&table(b"SSDT", 2, &[body_m, iff].concat()))
        .unwrap();
    match ns.get("\\M2__") {
        Some(Object::Method { args, code, .. }) => {
            assert_eq!(*args, 2);
            assert_eq!(code.end - code.start, 2);
        }
        o => panic!("{:?}", o),
    }
    assert_eq!(ns.module_code.len(), 1);
}

#[test]
fn fields_get_their_bit_offsets() {
    // OperationRegion (REG_, SystemIO, 0x60, 4)
    // Field (REG_, ByteAcc, NoLock, Preserve) { A___, 8, Offset (2), B___, 4 }
    let region = [&[0x5b, 0x80][..], b"REG_", &[0x01, 0x0a, 0x60, 0x0a, 0x04]].concat();
    let list = [&b"A___"[..], &[0x08], &[0x00, 0x08], b"B___", &[0x04]].concat();
    let field = [
        &[0x5b, 0x81][..],
        &pkg(4 + 1 + list.len()),
        b"REG_",
        &[0x01],
        &list,
    ]
    .concat();
    let mut ns = Namespace::new();
    ns.load_table(&table(b"DSDT", 2, &[region, field].concat()))
        .unwrap();
    match ns.get("\\B___") {
        Some(Object::Field {
            bit_offset,
            bit_len,
            access,
            kind: FieldKind::Region { region },
            ..
        }) => {
            assert_eq!((*bit_offset, *bit_len, *access), (16, 4, 1));
            assert_eq!(region, "\\REG_");
        }
        o => panic!("{:?}", o),
    }
}

// ---------------------------------------------------- QEMU's own tables

fn qemu() -> Namespace {
    let mut ns = Namespace::new();
    ns.load_table(QEMU_DSDT).expect("QEMU's DSDT loads");
    ns
}

#[test]
fn qemu_dsdt_is_revision_1() {
    assert!(qemu().narrow(0));
}

#[test]
fn qemu_pci_root_is_pnp0a08() {
    let ns = qemu();
    assert_eq!(ns.get("\\_SB_.PCI0"), Some(&Object::Device));
    // EisaId ("PNP0A08") and EisaId ("PNP0A03"), as the PCI Express root
    // bridge of a q35 machine is described.
    assert_eq!(
        ns.get("\\_SB_.PCI0._HID"),
        Some(&Object::Data(Value::Integer(0x080a_d041)))
    );
    assert_eq!(
        ns.get("\\_SB_.PCI0._CID"),
        Some(&Object::Data(Value::Integer(0x030a_d041)))
    );
}

#[test]
fn qemu_has_the_lpc_bridge_at_1f_0() {
    let ns = qemu();
    let lpc = ns
        .objects
        .iter()
        .any(|(p, o)| p.ends_with("._ADR") && *o == Object::Data(Value::Integer(0x001f_0000)));
    assert!(lpc, "a device at PCI 00:1f.0");
}

#[test]
fn qemu_s5_matches_the_byte_scan() {
    let ns = qemu();
    let Some(Object::Data(Value::Package(p))) = ns.get("\\_S5_") else {
        panic!("no \\_S5_ package");
    };
    // The kernel's byte scan (acpi::find_s5) read (0, 0) from this table.
    assert_eq!(p.first(), Some(&Value::Integer(0)));
    assert_eq!(p.get(1), Some(&Value::Integer(0)));
}

#[test]
fn qemu_methods_end_inside_the_table() {
    let ns = qemu();
    let mut n = 0;
    for o in ns.objects.values() {
        if let Object::Method { code, .. } = o {
            assert!(code.start <= code.end && code.end <= QEMU_DSDT.len());
            n += 1;
        }
    }
    assert!(n > 20, "{} methods", n);
}

/// Damaged tables never panic and never loop: random byte changes, cuts.
#[test]
fn mutated_tables_do_not_panic() {
    let mut seed = 0x1234_5678_9abc_def0u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..3000 {
        let mut t = QEMU_DSDT.to_vec();
        for _ in 0..(1 + next() % 8) {
            let i = 36 + (next() as usize) % (t.len() - 36);
            t[i] = next() as u8;
        }
        if next() % 4 == 0 {
            let cut = 36 + (next() as usize) % (t.len() - 36);
            t.truncate(cut);
            let len = (t.len() as u32).to_le_bytes();
            t[4..8].copy_from_slice(&len);
        }
        let mut ns = Namespace::new();
        let _ = ns.load_table(&t);
    }
}

// ---------------------------------------------------- running methods

/// A pretend machine: memory and ports in maps, a clock that moves.
#[derive(Default)]
struct Mock {
    io: alloc::collections::BTreeMap<u16, u64>,
    mem: alloc::collections::BTreeMap<u64, u64>,
    pci: alloc::collections::BTreeMap<(u8, u8, u8, u16), u64>,
    t: u64,
    log: Vec<String>,
}

impl Host for Mock {
    fn read_io(&mut self, port: u16, _: u8) -> u64 {
        *self.io.get(&port).unwrap_or(&0)
    }
    fn write_io(&mut self, port: u16, _: u8, v: u64) {
        self.io.insert(port, v);
    }
    fn read_mem(&mut self, a: u64, _: u8) -> u64 {
        *self.mem.get(&a).unwrap_or(&0)
    }
    fn write_mem(&mut self, a: u64, _: u8, v: u64) {
        self.mem.insert(a, v);
    }
    fn read_pci(&mut self, _: u16, b: u8, d: u8, f: u8, o: u16, _: u8) -> u64 {
        *self.pci.get(&(b, d, f, o)).unwrap_or(&0xffff_ffff)
    }
    fn write_pci(&mut self, _: u16, b: u8, d: u8, f: u8, o: u16, _: u8, v: u64) {
        self.pci.insert((b, d, f, o), v);
    }
    fn sleep_ms(&mut self, ms: u64) {
        self.t += ms * 1_000_000;
    }
    fn stall_us(&mut self, us: u64) {
        self.t += us * 1000;
    }
    fn now_ns(&mut self) -> u64 {
        self.t += 1000;
        self.t
    }
    fn log(&mut self, m: &str) {
        self.log.push(m.into());
    }
}

fn method(name: &[u8; 4], args: u8, body: &[u8]) -> Vec<u8> {
    [&[0x14][..], &pkg(4 + 1 + body.len()), name, &[args], body].concat()
}

fn run(body: &[u8], name: &str, args: Vec<Value>) -> Result<Value> {
    let mut ns = Namespace::new();
    ns.load_table(&table(b"DSDT", 2, body)).unwrap();
    ns.evaluate(name, args, &mut Mock::default())
}

#[test]
fn arithmetic_locals_and_while() {
    // Method (SUM_, 1) { Local0 = 0; Local1 = 0
    //   While (Local1 < Arg0) { Local1++; Local0 += Local1 } Return (Local0) }
    let cond = [0x95, 0x61, 0x68];
    let inner = [&[0x75, 0x61][..], &[0x72, 0x60, 0x61, 0x60]].concat();
    let wh = [&[0xa2][..], &pkg(cond.len() + inner.len()), &cond, &inner].concat();
    let body = [
        &[0x70, 0x00, 0x60, 0x70, 0x00, 0x61][..],
        &wh,
        &[0xa4, 0x60],
    ]
    .concat();
    let t = method(b"SUM_", 1, &body);
    assert_eq!(
        run(&t, "\\SUM_", vec![Value::Integer(10)]),
        Ok(Value::Integer(55))
    );
}

#[test]
fn if_else_and_divide_by_zero() {
    // Method (PICK, 1) { If (Arg0) { Return (1) } Else { Return (2) } }
    let t = [&[0xa4][..], &[0x01]].concat();
    let e = [&[0xa4][..], &[0x0a, 0x02]].concat();
    let body = [
        &[0xa0][..],
        &pkg(1 + t.len()),
        &[0x68],
        &t,
        &[0xa1],
        &pkg(e.len()),
        &e,
    ]
    .concat();
    let m = method(b"PICK", 1, &body);
    assert_eq!(
        run(&m, "\\PICK", vec![Value::Integer(1)]),
        Ok(Value::Integer(1))
    );
    assert_eq!(
        run(&m, "\\PICK", vec![Value::Integer(0)]),
        Ok(Value::Integer(2))
    );
    // Method (DIV0, 0) { Return (Divide (1, Zero)) }  (Divide 1 0 -> target none none)
    let d = method(b"DIV0", 0, &[0xa4, 0x78, 0x01, 0x00, 0x00, 0x00]);
    assert_eq!(run(&d, "\\DIV0", vec![]), Err(Error::DivideByZero));
}

#[test]
fn endless_loops_time_out() {
    // Method (LOOP) { While (One) { } }
    let m = method(b"LOOP", 0, &[0xa2, 0x02, 0x01]);
    assert_eq!(run(&m, "\\LOOP", vec![]), Err(Error::Timeout));
}

#[test]
fn endless_recursion_stops() {
    // Method (RECU) { RECU () }
    let m = method(b"RECU", 0, b"RECU");
    assert_eq!(run(&m, "\\RECU", vec![]), Err(Error::TooDeep));
}

#[test]
fn osi_answers_like_linux() {
    // Method (OSI_, 0) { Return (\_OSI ("Windows 2015")) }
    let mut body = vec![0xa4];
    body.extend_from_slice(b"\\_OSI\x0dWindows 2015\x00");
    let m = method(b"TOSI", 0, &body);
    assert_eq!(run(&m, "\\TOSI", vec![]), Ok(Value::Integer(0xffff_ffff)));
    let mut body = vec![0xa4];
    body.extend_from_slice(b"\\_OSI\x0dLinux\x00");
    let m = method(b"TOSI", 0, &body);
    assert_eq!(run(&m, "\\TOSI", vec![]), Ok(Value::Integer(0)));
}

#[test]
fn fields_read_and_write_through_the_host() {
    // OperationRegion (REG_, SystemIO, 0x60, 4)
    // Field (REG_, ByteAcc, NoLock, Preserve) { A___, 8, Offset (2), B___, 4 }
    let region = [&[0x5b, 0x80][..], b"REG_", &[0x01, 0x0a, 0x60, 0x0a, 0x04]].concat();
    let list = [&b"A___"[..], &[0x08], &[0x00, 0x08], b"B___", &[0x04]].concat();
    let field = [
        &[0x5b, 0x81][..],
        &pkg(4 + 1 + list.len()),
        b"REG_",
        &[0x01],
        &list,
    ]
    .concat();
    // Method (SETB, 1) { B___ = Arg0; Return (A___) }
    let m = method(
        b"SETB",
        1,
        &[&[0x70, 0x68][..], b"B___", &[0xa4], b"A___"].concat(),
    );
    let mut ns = Namespace::new();
    ns.load_table(&table(b"DSDT", 2, &[region, field, m].concat()))
        .unwrap();
    let mut h = Mock::default();
    h.io.insert(0x60, 0x42);
    h.io.insert(0x62, 0xf0);
    let v = ns.evaluate("\\SETB", vec![Value::Integer(0x5)], &mut h);
    assert_eq!(v, Ok(Value::Integer(0x42)));
    // Preserve: the high nibble at 0x62 is kept.
    assert_eq!(h.io.get(&0x62), Some(&0xf5));
}

#[test]
fn packages_index_and_sizeof() {
    // Method (PKG_) { Name (P___, Package () {1, 2, 3}); Return (DerefOf (Index (P___, 2)) + SizeOf (P___)) }
    let p = [
        &[0x12][..],
        &pkg(1 + 3),
        &[0x03, 0x01, 0x0a, 0x02, 0x0a, 0x03],
    ]
    .concat();
    let p = [&[0x12][..], &pkg(1 + 5), &p[p.len() - 6..]].concat();
    let body = [
        &[0x08][..],
        b"P___",
        &p,
        &[0xa4, 0x72, 0x83, 0x88],
        b"P___",
        &[0x0a, 0x02, 0x00, 0x87],
        b"P___",
        &[0x00],
    ]
    .concat();
    let m = method(b"PKG_", 0, &body);
    assert_eq!(run(&m, "\\PKG_", vec![]), Ok(Value::Integer(6)));
}

#[test]
fn qemu_initializes_and_every_plain_method_runs() {
    let mut ns = qemu();
    let mut h = Mock::default();
    let errs = ns.initialize(&mut h);
    assert!(errs.is_empty(), "{:?}", errs);
    let methods: Vec<String> = ns
        .objects
        .iter()
        .filter(|(_, o)| matches!(o, Object::Method { args: 0, .. }))
        .map(|(p, _)| p.clone())
        .collect();
    let mut failed = Vec::new();
    for m in &methods {
        if let Err(e) = ns.evaluate(m, vec![], &mut h) {
            failed.push((m.clone(), e));
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {}: {:?}",
        failed.len(),
        methods.len(),
        failed
    );
}

#[test]
fn qemu_prt_is_a_package_of_four_element_packages() {
    let mut ns = qemu();
    let mut h = Mock::default();
    let v = ns.evaluate("\\_SB_.PCI0._PRT", vec![], &mut h).unwrap();
    let Value::Package(p) = v else {
        panic!("{:?}", v)
    };
    assert!(p.len() >= 4);
    for e in &p {
        match e {
            Value::Package(x) => assert_eq!(x.len(), 4, "{:?}", x),
            o => panic!("{:?}", o),
        }
    }
}

/// Damaged tables never panic when their methods run either.
#[test]
fn mutated_methods_do_not_panic() {
    let mut seed = 0x0fed_cba9_8765_4321u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..300 {
        let mut t = QEMU_DSDT.to_vec();
        for _ in 0..(1 + next() % 8) {
            let i = 36 + (next() as usize) % (t.len() - 36);
            t[i] = next() as u8;
        }
        let mut ns = Namespace::new();
        if ns.load_table(&t).is_err() {
            continue;
        }
        let mut h = Mock::default();
        let _ = ns.initialize(&mut h);
        let ms: Vec<String> = ns
            .objects
            .iter()
            .filter(|(_, o)| matches!(o, Object::Method { .. }))
            .map(|(p, _)| p.clone())
            .collect();
        for m in ms {
            let _ = ns.evaluate(&m, vec![Value::Integer(1); 2], &mut h);
        }
    }
}

/// The SSDT that scripts/make-battery-ssdt.py gives QEMU (a battery at
/// 75% and an AC adapter), loaded on top of QEMU's DSDT.
#[test]
fn battery_ssdt_evaluates() {
    let ssdt = include_bytes!("../tests/fixtures/battery-ssdt.aml");
    assert_eq!(
        ssdt.iter().fold(0u8, |a, &b| a.wrapping_add(b)),
        0,
        "checksum"
    );
    let mut ns = qemu();
    ns.load_table(ssdt).unwrap();
    let mut h = Mock::default();
    assert!(ns.initialize(&mut h).is_empty());
    assert_eq!(
        ns.get("\\_SB_.BAT0._HID"),
        Some(&Object::Data(Value::Integer(0x0a0c_d041)))
    );
    let bif = ns.evaluate("\\_SB_.BAT0._BIF", vec![], &mut h).unwrap();
    let Value::Package(bif) = bif else { panic!() };
    assert_eq!(bif.len(), 13);
    assert_eq!(bif[2], Value::Integer(4800));
    assert_eq!(bif[12], Value::String("OPEN OS".into()));
    let bst = ns.evaluate("\\_SB_.BAT0._BST", vec![], &mut h).unwrap();
    assert_eq!(
        bst,
        Value::Package(vec![
            Value::Integer(1),
            Value::Integer(1200),
            Value::Integer(3600),
            Value::Integer(11100)
        ])
    );
    assert_eq!(
        ns.evaluate("\\_SB_.ADP0._PSR", vec![], &mut h),
        Ok(Value::Integer(0))
    );
}

#[test]
fn notify_reaches_the_host() {
    // Device (PWRB) {}  Method (PRES) { Notify (PWRB, 0x80) }
    let dev = [&[0x5b, 0x82][..], &pkg(4), b"PWRB"].concat();
    let m = method(b"PRES", 0, &[&[0x86][..], b"PWRB", &[0x0a, 0x80]].concat());
    let mut ns = Namespace::new();
    ns.load_table(&table(b"DSDT", 2, &[dev, m].concat()))
        .unwrap();
    let mut h = Mock::default();
    ns.evaluate("\\PRES", vec![], &mut h).unwrap();
    assert!(
        h.log.iter().any(|l| l == "Notify (\\PWRB, 0x80)"),
        "{:?}",
        h.log
    );
}

#[test]
fn eisa_ids_as_text() {
    assert_eq!(power::eisa_text(0x080a_d041), "PNP0A08");
    assert_eq!(power::eisa_text(0x0a0c_d041), "PNP0C0A");
}

#[test]
fn battery_and_ac_are_found_and_read() {
    let mut ns = qemu();
    ns.load_table(include_bytes!("../tests/fixtures/battery-ssdt.aml"))
        .unwrap();
    let mut h = Mock::default();
    let bats = ns.devices_with_id("PNP0C0A", &mut h);
    assert_eq!(bats, vec![String::from("\\_SB_.BAT0")]);
    assert_eq!(
        ns.battery(&bats[0], &mut h),
        Some(power::Battery {
            percent: 75,
            charging: false,
            discharging: true,
            critical: false
        })
    );
    assert_eq!(ns.ac_online(&mut h), Some(false));
    // QEMU alone: no battery, no adapter.
    let mut bare = qemu();
    assert!(bare.devices_with_id("PNP0C0A", &mut h).is_empty());
    assert_eq!(bare.ac_online(&mut h), None);
}

#[test]
fn ec_ports_from_a_resource_template() {
    // IO (Decode16, 0x62, 0x62, 0, 1), IO (Decode16, 0x66, 0x66, 0, 1), EndTag
    let crs = [
        0x47, 0x01, 0x62, 0x00, 0x62, 0x00, 0x00, 0x01, 0x47, 0x01, 0x66, 0x00, 0x66, 0x00, 0x00,
        0x01, 0x79, 0x00,
    ];
    assert_eq!(power::io_ports(&crs), vec![0x62, 0x66]);
    assert!(power::io_ports(&[0x47, 0x01]).is_empty());
}

#[test]
fn i2c_connection_and_memory_from_a_resource_template() {
    // I2cSerialBusV2 (0x2C, ControllerInitiated, 400000, AddressingMode7Bit,
    // "\_SB.PCI0.I2C1"), Memory32Fixed (ReadWrite, 0xFE028000, 0x1000).
    let name = b"\\_SB.PCI0.I2C1\0";
    let mut body = vec![0x02, 0x00, 0x01, 0x02, 0x00, 0x00, 0x01, 0x06, 0x00];
    body.extend_from_slice(&400_000u32.to_le_bytes());
    body.extend_from_slice(&0x2Cu16.to_le_bytes());
    body.extend_from_slice(name);
    let mut crs = vec![0x8E];
    crs.extend_from_slice(&(body.len() as u16).to_le_bytes());
    crs.extend_from_slice(&body);
    crs.extend_from_slice(&[0x86, 0x09, 0x00, 0x01]);
    crs.extend_from_slice(&0xFE02_8000u32.to_le_bytes());
    crs.extend_from_slice(&0x1000u32.to_le_bytes());
    crs.extend_from_slice(&[0x79, 0x00]);
    assert_eq!(
        power::i2c_connection(&crs),
        Some(power::I2cConnection {
            address: 0x2C,
            ten_bit: false,
            speed: 400_000,
            controller: "\\_SB.PCI0.I2C1".into()
        })
    );
    assert_eq!(power::memory_ranges(&crs), vec![(0xFE02_8000, 0x1000)]);
    // Cut anywhere: no panic, and no half-read answer.
    for n in 0..crs.len() {
        let _ = power::i2c_connection(&crs[..n]);
        let _ = power::memory_ranges(&crs[..n]);
    }
}

/// The touchpad of the test SSDT: found by its _CID, its I2C connection
/// read from _CRS, its _DSM called with four arguments.
#[test]
fn test_touchpad_is_described() {
    let mut ns = qemu();
    ns.load_table(include_bytes!("../tests/fixtures/battery-ssdt.aml"))
        .unwrap();
    let mut h = Mock::default();
    assert_eq!(
        ns.devices_with_id("PNP0C50", &mut h),
        vec![String::from("\\_SB_.TPD0")]
    );
    let Ok(Value::Buffer(crs)) = ns.evaluate("\\_SB_.TPD0._CRS", vec![], &mut h) else {
        panic!()
    };
    let c = power::i2c_connection(&crs).unwrap();
    assert_eq!(
        (c.address, c.speed, c.controller.as_str()),
        (0x2C, 400_000, "\\_SB.I2C9")
    );
    let args = vec![
        Value::Buffer(vec![0; 16]),
        Value::Integer(1),
        Value::Integer(1),
        Value::Package(vec![]),
    ];
    assert_eq!(
        ns.evaluate("\\_SB_.TPD0._DSM", args, &mut h),
        Ok(Value::Integer(0x20))
    );
    let Ok(Value::Buffer(m)) = ns.evaluate("\\_SB_.I2C9._CRS", vec![], &mut h) else {
        panic!()
    };
    assert_eq!(power::memory_ranges(&m), vec![(0xFEB0_0000, 0x1000)]);
}
