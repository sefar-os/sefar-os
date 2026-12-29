// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

use super::*;
use std::string::ToString;

const GOOD: &str = "# The calculator.\n\
[app]\n\
id = \"org.sefar.calculator\"   # unique\n\
name = \"Calculator\"\n\
name_ar = \"الحاسبة\"\n\
version = \"1.0.0\"\n\
developer = \"Sefar OS #1\"\n\
permissions = []\n";

fn problem(text: &str) -> (usize, Problem) {
    let e = parse(text).unwrap_err();
    (e.line, e.problem)
}

#[test]
fn reads_a_good_file() {
    let m = parse(GOOD).unwrap();
    assert_eq!(m.id, "org.sefar.calculator");
    assert_eq!(m.name, "Calculator");
    assert_eq!(m.name_ar, "الحاسبة");
    assert_eq!(m.version, "1.0.0");
    // A `#` inside a text is part of it.
    assert_eq!(m.developer, "Sefar OS #1");
}

#[test]
fn windows_line_ends_and_a_byte_order_mark() {
    let crlf = GOOD.replace('\n', "\r\n");
    assert_eq!(parse(&crlf).unwrap(), parse(GOOD).unwrap());
    let bom = std::format!("\u{feff}{GOOD}");
    assert_eq!(parse(&bom).unwrap(), parse(GOOD).unwrap());
}

#[test]
fn the_arabic_name_defaults_to_the_name_and_permissions_may_be_left_out() {
    let m = parse("[app]\nid = \"org.example.hello\"\nname = \"Hello\"\nversion = \"0.1.0\"\ndeveloper = \"Me\"\n").unwrap();
    assert_eq!(m.name_ar, "Hello");
}

#[test]
fn every_key_is_needed() {
    for key in ["id", "name", "version", "developer"] {
        let text: std::string::String = GOOD
            .lines()
            .filter(|l| !l.starts_with(key))
            .map(|l| l.to_string() + "\n")
            .collect();
        let e = parse(&text).unwrap_err();
        assert_eq!(
            (e.line, e.problem, e.text),
            (0, Problem::Missing, key),
            "{key}"
        );
    }
    assert_eq!(problem(""), (0, Problem::NoApp));
    assert_eq!(problem("# nothing\n\n"), (0, Problem::NoApp));
}

#[test]
fn unknown_or_repeated_keys_and_tables_are_refused() {
    assert_eq!(
        problem(&GOOD.replace("name_ar", "nme_ar")),
        (5, Problem::UnknownKey)
    );
    assert_eq!(
        problem(&(GOOD.to_string() + "name = \"Again\"\n")),
        (9, Problem::Repeated)
    );
    assert_eq!(
        problem(&(GOOD.to_string() + "[app]\n")),
        (9, Problem::Repeated)
    );
    assert_eq!(
        problem(&(GOOD.to_string() + "[build]\n")),
        (9, Problem::UnknownTable)
    );
    assert_eq!(
        problem("id = \"org.a.b\"\n[app]\n"),
        (1, Problem::OutsideApp)
    );
    assert_eq!(problem("[app]\njust words\n"), (2, Problem::NotKeyValue));
    assert_eq!(problem("[app\n"), (1, Problem::NotKeyValue));
    assert_eq!(problem("[app]\n = \"x\"\n"), (2, Problem::NotKeyValue));
}

#[test]
fn values_must_be_plain_texts() {
    for bad in [
        "org.a.b",
        "'org.a.b'",
        "\"org.a.b",
        "\"org.\\a.b\"",
        "\"a\"b\"",
        "1",
    ] {
        let text = GOOD.replace("\"org.sefar.calculator\"", bad);
        assert_eq!(problem(&text), (3, Problem::NotText), "{bad}");
    }
}

#[test]
fn ids() {
    for good in [
        "org.example",
        "org.example.hello",
        "com.my-company.app_2",
        "a.b",
    ] {
        assert!(valid_id(good), "{good}");
    }
    let long = "a.".repeat(60) + "b";
    for bad in [
        "",
        "hello",
        "Org.example.app",
        "org..app",
        ".org.app",
        "org.app.",
        "org.2app",
        "org.example.app/x",
        "org.ex ample",
        "org.مثال",
        long.as_str(),
    ] {
        assert!(!valid_id(bad), "{bad}");
    }
    let text = GOOD.replace("org.sefar.calculator", "org.sefar/../x");
    assert_eq!(problem(&text), (3, Problem::BadId));
    let text = GOOD.replace("org.sefar.calculator", &long);
    assert_eq!(problem(&text), (3, Problem::TooLong));
}

#[test]
fn versions() {
    for good in ["0.1.0", "1.0.0", "10.20.300"] {
        assert!(valid_version(good), "{good}");
    }
    for bad in [
        "",
        "1",
        "1.0",
        "1.0.0.0",
        "1.0.0-beta",
        "v1.0.0",
        "1..0",
        "1.0.x",
        "1234567890.0.0",
    ] {
        assert!(!valid_version(bad), "{bad}");
    }
    assert_eq!(
        problem(&GOOD.replace("1.0.0", "1.0")),
        (6, Problem::BadVersion)
    );
}

#[test]
fn names() {
    assert_eq!(
        problem(&GOOD.replace("\"Calculator\"", "\"  \"")),
        (4, Problem::BadName)
    );
    assert_eq!(
        problem(&GOOD.replace("\"Calculator\"", "\"a\tb\"")),
        (4, Problem::BadName)
    );
    let long = std::format!("\"{}\"", "ح".repeat(65));
    assert_eq!(
        problem(&GOOD.replace("\"الحاسبة\"", &long)),
        (5, Problem::TooLong)
    );
    let fits = std::format!("\"{}\"", "ح".repeat(64));
    assert!(parse(&GOOD.replace("\"الحاسبة\"", &fits)).is_ok());
}

#[test]
fn permissions() {
    for ok in ["[]", "[ ]", "[,]"] {
        assert!(parse(&GOOD.replace("[]", ok)).is_ok(), "{ok}");
    }
    let text = GOOD.replace("[]", "[\"network\"]");
    let e = parse(&text).unwrap_err();
    assert_eq!(
        (e.line, e.problem, e.text),
        (8, Problem::UnknownPermission, "network")
    );
    for bad in ["\"network\"", "[network]", "[\"a\"", "none"] {
        assert_eq!(
            problem(&GOOD.replace("[]", bad)),
            (8, Problem::NotList),
            "{bad}"
        );
    }
}

#[test]
fn messages_name_the_line_and_the_key() {
    let text = GOOD.replace("name_ar", "nme_ar");
    let e = parse(&text).unwrap_err();
    assert!(
        e.to_string().starts_with("line 5: unknown key \"nme_ar\""),
        "{e}"
    );
    let e = parse("[app]\n").unwrap_err();
    assert_eq!(e.to_string(), "\"id\" is missing");
}

#[test]
fn never_panics_on_odd_input() {
    let samples = [
        "[",
        "]",
        "=",
        "[app]\n=",
        "[app]\nid=",
        "[app]\nid=\"",
        "\"",
        "[app]\npermissions = [",
        "[app]\npermissions = [\"",
        "\u{feff}",
        "[app]\nid = \"ا.ب\"",
    ];
    for s in samples {
        let _ = parse(s);
    }
    // Every prefix of a good file.
    for (i, _) in GOOD.char_indices() {
        let _ = parse(&GOOD[..i]);
    }
}

#[test]
fn display_driver_kind_and_devices() {
    let base = "[app]\nid = \"org.sefar.bochs\"\nname = \"Bochs\"\nversion = \"1.0.0\"\ndeveloper = \"Sefar OS\"\n";
    let t =
        std::format!("{base}kind = \"display-driver\"\ndevices = [\"1234:1111\", \"8086:3E92\"]\n");
    let m = parse(&t).unwrap();
    assert_eq!(m.kind, Kind::DisplayDriver);
    assert_eq!(m.devices(), &[(0x1234, 0x1111), (0x8086, 0x3e92)]);
    assert_eq!(parse(base).unwrap().kind, Kind::App);
    let e = |t: &str| {
        parse(&std::format!("{base}{t}"))
            .map(|_| ())
            .unwrap_err()
            .problem
    };
    assert_eq!(e("kind = \"display-driver\"\n"), Problem::DevicesKind);
    assert_eq!(e("devices = [\"1234:1111\"]\n"), Problem::DevicesKind);
    assert_eq!(e("kind = \"driver\"\n"), Problem::BadKind);
    assert_eq!(
        e("kind = \"display-driver\"\ndevices = [\"1234-1111\"]\n"),
        Problem::BadDevice
    );
    assert_eq!(
        e("kind = \"display-driver\"\ndevices = [\"12345:1111\"]\n"),
        Problem::BadDevice
    );
}

#[test]
fn the_files_an_app_opens() {
    assert!(parse(GOOD).unwrap().opens().is_empty());
    let with = |v: &str| std::format!("{GOOD}opens = {v}\n");
    let two = with("[\"xlsx\", \"csv\",]");
    assert_eq!(parse(&two).unwrap().opens(), ["xlsx", "csv"]);
    for bad in [
        "",
        "XLSX",
        ".csv",
        "a b",
        "ninechars",
        "sr",
        "miux",
        "update",
    ] {
        let t = with(&std::format!("[\"{bad}\"]"));
        assert_eq!(problem(&t), (9, Problem::BadExtension), "{bad}");
    }
    let nine = "\"a\",".repeat(MAX_OPENS + 1);
    assert_eq!(
        problem(&with(&std::format!("[{nine}]"))),
        (9, Problem::BadExtension)
    );
    assert_eq!(problem(&with("\"csv\"")), (9, Problem::NotList));
    let driver = with("[\"csv\"]") + "kind = \"display-driver\"\ndevices = [\"1234:1111\"]\n";
    assert_eq!(problem(&driver), (9, Problem::OpensKind));
}
