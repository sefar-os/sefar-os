// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! ssdk: the Sefar OS SDK's tool, run on the developer's computer (macOS or
//! Linux, with Rust from rustup).
//!
//!   ssdk new NAME [--id ID]      a ready app in the folder NAME
//!   ssdk build [DIR] [--offline] build the app in DIR (here by default)
//!   ssdk package [DIR] [--offline] [--key FILE]
//!                                build, then pack and sign out/NAME.sr
//!   ssdk version                 the SDK's version
//!
//! ssdk lives in the SDK folder, as `bin/ssdk` next to the SDK's crates
//! (`sdk/`, `libsefar/`, `gui/`, `manifest/`); `make sdk` assembles that
//! folder from the Sefar OS sources (build/sefar-sdk). An app reaches the
//! crates through the link `.sefar-sdk` in its folder, which ssdk points at
//! its own SDK folder: no file of the app names a path on the developer's
//! computer, and the app builds outside the system's source tree.

mod elf;
mod png;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// The SDK's version (that of its crates).
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Sefar OS programs are built for this target...
const TARGET: &str = "x86_64-unknown-none";
/// ... with these flags, as the system's own (userspace/.cargo/config.toml):
/// at a fixed address, by the link script `user.ld` that libsefar carries.
const RUSTFLAGS: [&str; 6] = [
    "-C",
    "relocation-model=static",
    "-C",
    "link-arg=-Tuser.ld",
    "-C",
    "link-arg=-no-pie",
];
/// The link in an app's folder to the SDK folder.
const LINK: &str = ".sefar-sdk";
/// Names a program cannot take: they would clash with Rust's own crates or
/// the SDK's.
const TAKEN: [&str; 9] = [
    "core",
    "alloc",
    "std",
    "test",
    "proc_macro",
    "libsefar",
    "gui",
    "sefar-sdk",
    "sefar-manifest",
];

const HELP: &str = "\
ssdk (Sefar SDK): make and build apps for Sefar OS.

  ssdk new NAME [--id ID]       make an app in the folder NAME; ID is unique
                                to the app, like org.example.NAME (the default)
  ssdk build [DIR] [--offline]  build the app in DIR (this folder by default)
                                into DIR/out/; --offline: download nothing
  ssdk package [DIR] [--offline] [--key FILE]
                                build, then make out/NAME.sr: one file
                                with the program, sefar.toml and icon.png,
                                signed with your developer key (made on first
                                use in ~/.sefar/developer.key; keep it safe:
                                updates of your apps must be signed with it)
  ssdk version                  show the SDK's version

An app is a Rust program (no_std) on the sefar-sdk crate, described by its
sefar.toml. Rust comes from rustup (https://rustup.rs); the first build
installs the toolchain the app's rust-toolchain.toml names.
";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        Some("new") => new(&args[1..]),
        Some("build") => build(&args[1..]).map(|_| ()),
        Some("package") => package(&args[1..]),
        // For building Sefar OS itself, not in the help: sign a display
        // driver with the system's key, and write that key's public half
        // (built into the kernel). docs/display-step-b-plan.md.
        Some("system-sign") => system_sign(&args[1..]),
        Some("public-key") => public_key(&args[1..]),
        Some("system-update") => system_update(&args[1..]),
        Some("version" | "--version" | "-V") => {
            println!(
                "ssdk {VERSION} (Sefar OS SDK; programs of ABI {})",
                elf::ABI
            );
            Ok(())
        }
        Some("help" | "--help" | "-h") | None => {
            print!("{HELP}");
            Ok(())
        }
        Some(other) => Err(format!("unknown command \"{other}\" (see ssdk help)")),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ssdk: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `ssdk new NAME [--id ID]`.
fn new(args: &[String]) -> Result<(), String> {
    let (mut name, mut id) = (None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--id" => id = Some(it.next().ok_or("--id needs a value")?.clone()),
            s if s.starts_with('-') => return Err(format!("unknown option \"{s}\"")),
            s if name.is_none() => name = Some(s.to_string()),
            s => {
                return Err(format!(
                    "unexpected \"{s}\" (usage: ssdk new NAME [--id ID])"
                ));
            }
        }
    }
    let name = name.ok_or("usage: ssdk new NAME [--id ID]")?;
    if !valid_name(&name) {
        return Err(format!(
            "\"{name}\" cannot name a program: use up to 40 lower-case letters, digits, - and _, \
             starting with a letter (and not {})",
            TAKEN.join(", ")
        ));
    }
    let id = id.unwrap_or_else(|| format!("org.example.{name}"));
    if !sefar_manifest::valid_id(&id) {
        return Err(format!(
            "id \"{id}\" should be like org.example.{name}: at least two parts separated by \
             dots, each starting with a letter, in lower-case letters, digits, _ and -"
        ));
    }
    let sdk = sdk_root()?;
    let dir = PathBuf::from(&name);
    if fs::symlink_metadata(&dir).is_ok() {
        return Err(format!("{name} already exists"));
    }
    let toolchain = fs::read_to_string(sdk.join("rust-toolchain.toml"))
        .map_err(|e| format!("the SDK's rust-toolchain.toml: {e}"))?;
    let title = title_of(&name);
    let fill = |t: &str| {
        t.replace("@NAME@", &name)
            .replace("@ID@", &id)
            .replace("@TITLE@", &title)
    };
    let files = [
        ("Cargo.toml", fill(include_str!("../templates/Cargo.toml"))),
        ("sefar.toml", fill(include_str!("../templates/sefar.toml"))),
        ("src/main.rs", fill(include_str!("../templates/main.rs"))),
        (
            ".cargo/config.toml",
            include_str!("../templates/config.toml").into(),
        ),
        (".gitignore", include_str!("../templates/gitignore").into()),
        ("rust-toolchain.toml", toolchain),
    ];
    // What ssdk writes must be what ssdk accepts.
    sefar_manifest::parse(&files[1].1).map_err(|e| format!("ssdk's own sefar.toml: {e}"))?;
    for (path, text) in &files {
        let p = dir.join(path);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let icon = dir.join("icon.png");
    fs::write(&icon, png::default_icon()).map_err(|e| format!("{}: {e}", icon.display()))?;
    link(&dir.canonicalize().map_err(|e| e.to_string())?, &sdk)?;
    println!("Made {name}/: \"{title}\" ({id}). Build it with:");
    println!("  cd {name}");
    println!("  ssdk build");
    Ok(())
}

/// `ssdk build [DIR] [--offline]`.
fn build(args: &[String]) -> Result<(PathBuf, String), String> {
    let (mut dir, mut offline) = (None, false);
    for a in args {
        match a.as_str() {
            "--offline" => offline = true,
            s if s.starts_with('-') => return Err(format!("unknown option \"{s}\"")),
            s if dir.is_none() => dir = Some(PathBuf::from(s)),
            s => {
                return Err(format!(
                    "unexpected \"{s}\" (usage: ssdk build [DIR] [--offline])"
                ));
            }
        }
    }
    let dir = dir.unwrap_or_else(|| PathBuf::from("."));
    let dir = dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let text = manifest_text(&dir).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!(
                "no sefar.toml in {}: is it an app's folder? (ssdk new makes one)",
                dir.display()
            )
        } else {
            format!("{}: {e}", dir.display())
        }
    })?;
    let m = sefar_manifest::parse(&text).map_err(|e| format!("sefar.toml: {e}"))?;
    let cargo = fs::read_to_string(dir.join("Cargo.toml"))
        .map_err(|e| format!("{}: {e}", dir.join("Cargo.toml").display()))?;
    let bin = program_name(&cargo)?;
    let sdk = sdk_root()?;
    link(&dir, &sdk)?;
    check_toolchain(&dir, &sdk);

    let mut flags: Vec<String> = RUSTFLAGS.iter().map(|s| s.to_string()).collect();
    // Rust writes the paths of source files into a program (for panic
    // messages): those of this computer are replaced, so that the program
    // does not carry the developer's folder names. The last rule that
    // matches is the one used.
    let mut remaps = Vec::new();
    if let Some(home) = env::var_os("HOME").filter(|h| h.len() > 1) {
        remaps.push((PathBuf::from(home), "~".to_string()));
    }
    remaps.push((sdk.clone(), "sefar-sdk".into()));
    remaps.push((dir.clone(), bin.clone()));
    for (from, to) in &remaps {
        flags.push(format!("--remap-path-prefix={}={to}", from.display()));
    }
    let target_dir = dir.join("target");
    let mut cmd = Command::new("cargo");
    cmd.current_dir(&dir)
        .args(["build", "--release", "--target", TARGET, "--target-dir"])
        .arg(&target_dir)
        // Above RUSTFLAGS and every config file: these flags, whatever else
        // the computer has set.
        .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"));
    if offline {
        cmd.arg("--offline");
    }
    let status = cmd
        .status()
        .map_err(|e| format!("cannot run cargo ({e}): install Rust from https://rustup.rs"))?;
    if !status.success() {
        return Err("cargo could not build the app (see above)".into());
    }

    let built = target_dir.join(TARGET).join("release").join(&bin);
    let data = fs::read(&built).map_err(|e| format!("{}: {e}", built.display()))?;
    let info = elf::check(&data)
        .map_err(|e| format!("{} is not a Sefar OS program: {e}", built.display()))?;
    if !contains(&data, m.id.as_bytes()) {
        eprintln!(
            "ssdk: warning: the program does not hold its id \"{}\" from sefar.toml: does it \
             start with sefar_sdk::main!((width, height), app)?",
            m.id
        );
    }
    for (from, _) in &remaps {
        if contains(&data, from.to_string_lossy().as_bytes()) {
            eprintln!(
                "ssdk: warning: the program still holds the path {}",
                from.display()
            );
        }
    }
    let out_dir = dir.join("out");
    fs::create_dir_all(&out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
    let out = out_dir.join(&bin);
    fs::write(&out, &data).map_err(|e| format!("{}: {e}", out.display()))?;
    executable(&out)?;
    println!(
        "Built out/{bin}: {} {} ({}), {} KiB, program ABI {}.",
        m.name,
        m.version,
        m.id,
        data.len().div_ceil(1024),
        info.abi
    );
    println!(
        "To try it: copy out/{bin} to the SEFAR partition of a Sefar OS drive (/disk there) \
         and type /disk/{bin} in the Terminal."
    );
    Ok((dir, bin))
}

/// `ssdk package [DIR] [--offline] [--key FILE]`.
fn package(args: &[String]) -> Result<(), String> {
    let mut rest = Vec::new();
    let mut key_file = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--key" {
            key_file = Some(PathBuf::from(it.next().ok_or("--key needs a file")?));
        } else {
            rest.push(a.clone());
        }
    }
    let key_file = match key_file {
        Some(k) => k,
        None => {
            let home = PathBuf::from(env::var_os("HOME").ok_or("no HOME for the developer key")?);
            let new = home.join(".sefar").join("developer.key");
            // Keys made before 0.80 live in ~/.miux (old name): keep using one.
            let old = home.join(".miux").join("developer.key"); // old name
            if !new.exists() && old.exists() {
                old
            } else {
                new
            }
        }
    };
    let seed = developer_key(&key_file)?;
    let (dir, bin) = build(&rest)?;
    let text = manifest_text(&dir).map_err(|e| format!("sefar.toml: {e}"))?;
    let program = fs::read(dir.join("out").join(&bin)).map_err(|e| format!("out/{bin}: {e}"))?;
    let icon = fs::read(dir.join("icon.png")).map_err(|_| {
        "no icon.png in the app's folder: the system shows it on install".to_string()
    })?;
    if !icon.starts_with(b"\x89PNG") {
        return Err("icon.png is not a PNG file".into());
    }
    let file = sefar_package::pack(&text, &program, &icon, &seed);
    // Check what was written, as the system will.
    sefar_package::open(&file).map_err(|e| format!("the packed file does not check: {e:?}"))?;
    let out = dir.join("out").join(format!("{bin}.sr"));
    fs::write(&out, &file).map_err(|e| format!("{}: {e}", out.display()))?;
    let key = sefar_package::open(&file).unwrap().key;
    println!(
        "Packed out/{bin}.sr, {} KiB, signed by the key {}.",
        file.len().div_ceil(1024),
        sefar_package::fingerprint(&key)
    );
    println!("To install it: copy it to a Sefar OS drive and open it in Files.");
    Ok(())
}

/// `system-sign MANIFEST PROGRAM ICON KEY OUT`: pack a driver signed with
/// KEY, the Sefar OS key or a build's own one (ICON `-`: the default).
fn system_sign(args: &[String]) -> Result<(), String> {
    let [manifest, program, icon, key, out] = args else {
        return Err("usage: ssdk system-sign MANIFEST PROGRAM ICON KEY OUT".into());
    };
    let text = fs::read_to_string(manifest).map_err(|e| format!("{manifest}: {e}"))?;
    let m = sefar_manifest::parse(&text).map_err(|e| format!("{manifest}: {e}"))?;
    let program = fs::read(program).map_err(|e| format!("{program}: {e}"))?;
    // "-": the SDK's own icon (a driver shows none of its own).
    let icon = if icon == "-" {
        png::default_icon()
    } else {
        fs::read(icon).map_err(|e| format!("{icon}: {e}"))?
    };
    let seed = developer_key(Path::new(key))?;
    let file = sefar_package::pack(&text, &program, &icon, &seed);
    sefar_package::open(&file).map_err(|e| format!("the packed file does not check: {e:?}"))?;
    fs::write(out, &file).map_err(|e| format!("{out}: {e}"))?;
    println!(
        "Signed {} ({}) into {out} with the key {}.",
        m.name,
        m.id,
        sefar_package::fingerprint(&sefar_package::open(&file).unwrap().key)
    );
    Ok(())
}

/// `system-update VERSION LOADER MENU KERNEL INITRD KEY OUT`: the `.update`
/// file of a version of the system (docs/system-update-plan.md), signed
/// with KEY. LOADER: `boot_info::VERSION`.
fn system_update(args: &[String]) -> Result<(), String> {
    use sefar_system_update as update;
    let [version, loader, menu, kernel, initrd, key, out] = args else {
        return Err("usage: ssdk system-update VERSION LOADER MENU KERNEL INITRD KEY OUT".into());
    };
    let v = update::Version::parse(version).ok_or("the version is not like 1.2.3")?;
    let loader = loader.parse().map_err(|_| "LOADER is not a number")?;
    let mut files = Vec::new();
    for p in [menu, kernel, initrd] {
        files.push(fs::read(p).map_err(|e| format!("{p}: {e}"))?);
    }
    let sums = [0, 1, 2].map(|i| (files[i].len() as u64, update::sha256(&files[i])));
    let seed = developer_key(Path::new(key))?;
    let mut file = update::pack(v, loader, sums, &seed);
    files.iter().for_each(|f| file.extend_from_slice(f));
    let public = tls::ed25519::public_key(&seed);
    let m = update::open(&file, &public).map_err(|e| format!("it does not check: {e:?}"))?;
    if m.total() != file.len() as u64 {
        return Err("it does not check: its length".into());
    }
    fs::write(out, &file).map_err(|e| format!("{out}: {e}"))?;
    let print = sefar_package::fingerprint(&public);
    println!(
        "Sefar OS {v}: {out} ({} bytes), signed with the key {print}.",
        file.len()
    );
    Ok(())
}

/// `public-key KEY OUT`: the 32 bytes of KEY's public half (made if KEY is
/// missing).
fn public_key(args: &[String]) -> Result<(), String> {
    let [key, out] = args else {
        return Err("usage: ssdk public-key KEY OUT".into());
    };
    let seed = developer_key(Path::new(key))?;
    let public = tls::ed25519::public_key(&seed);
    // Rewritten only when it changed: the kernel is built again only then.
    if fs::read(out).ok().as_deref() != Some(&public[..]) {
        fs::write(out, public).map_err(|e| format!("{out}: {e}"))?;
    }
    println!("{key}: key {}", sefar_package::fingerprint(&public));
    Ok(())
}

/// The developer's secret key: read from `path`, or made there (from the
/// system's random source) on first use, readable by its owner only.
fn developer_key(path: &Path) -> Result<[u8; 32], String> {
    if let Ok(text) = fs::read_to_string(path) {
        let t = text.trim();
        let bytes: Option<Vec<u8>> = (0..t.len())
            .step_by(2)
            .map(|i| t.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok()))
            .collect();
        return bytes
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| format!("{} is not a developer key (64 hex digits)", path.display()));
    }
    let mut seed = [0u8; 32];
    use std::io::Read;
    fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut seed))
        .map_err(|e| format!("no random source for a new key: {e}"))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let hex: String = seed.iter().map(|b| format!("{b:02x}")).collect();
    write_private(path, &(hex + "\n"))?;
    println!(
        "Made your developer key in {} (keep it safe and private: updates of \
         your apps must be signed with it).",
        path.display()
    );
    Ok(seed)
}

#[cfg(unix)]
fn write_private(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(not(unix))]
fn write_private(_path: &Path, _text: &str) -> Result<(), String> {
    Err("ssdk makes keys on macOS and Linux only".into())
}

/// The SDK folder: the one this ssdk sits in (as `bin/ssdk`).
fn sdk_root() -> Result<PathBuf, String> {
    let exe = env::current_exe()
        .and_then(|e| e.canonicalize())
        .map_err(|e| format!("where is ssdk? {e}"))?;
    match exe.parent().and_then(Path::parent) {
        Some(root)
            if root.join("sdk/Cargo.toml").is_file()
                && root.join("libsefar/user.ld").is_file()
                && root.join("rust-toolchain.toml").is_file() =>
        {
            Ok(root.to_path_buf())
        }
        _ => Err(format!(
            "{} is not in an SDK folder (bin/ssdk next to sdk/, libsefar/ and gui/): use the \
             ssdk of the SDK folder (make sdk assembles it in build/sefar-sdk)",
            exe.display()
        )),
    }
}

/// The app's description, `sefar.toml`. An app made before the system was
/// called Sefar OS has `sefar.toml`: the SDK builds the file's name into the
/// program, so it is asked to rename it.
fn manifest_text(dir: &Path) -> std::io::Result<String> {
    if !dir.join("sefar.toml").exists() && dir.join("sefar.toml").exists() {
        return Err(std::io::Error::other(
            "this app has miux.toml (its name before Sefar OS): rename it to sefar.toml",
        ));
    }
    fs::read_to_string(dir.join("sefar.toml"))
}

/// Point `dir/.sefar-sdk` at `sdk`.
#[cfg(unix)]
fn link(dir: &Path, sdk: &Path) -> Result<(), String> {
    let l = dir.join(LINK);
    match fs::symlink_metadata(&l) {
        Ok(md) if md.file_type().is_symlink() => {
            if fs::read_link(&l).is_ok_and(|to| to == sdk) {
                return Ok(());
            }
            fs::remove_file(&l).map_err(|e| format!("{}: {e}", l.display()))?;
        }
        Ok(_) => {
            return Err(format!(
                "{} is not a link: move it away (ssdk links it to the SDK)",
                l.display()
            ));
        }
        Err(_) => {}
    }
    std::os::unix::fs::symlink(sdk, &l).map_err(|e| format!("{}: {e}", l.display()))
}

#[cfg(not(unix))]
fn link(_dir: &Path, _sdk: &Path) -> Result<(), String> {
    Err("ssdk runs on macOS and Linux for now".into())
}

#[cfg(unix)]
fn executable(p: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(p, fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("{}: {e}", p.display()))
}

#[cfg(not(unix))]
fn executable(_p: &Path) -> Result<(), String> {
    Ok(())
}

/// Warn when the app does not use the Rust the SDK was made with.
fn check_toolchain(dir: &Path, sdk: &Path) {
    let channel = |p: &Path| {
        let text = fs::read_to_string(p.join("rust-toolchain.toml")).ok()?;
        text.lines().find_map(|l| {
            l.trim()
                .strip_prefix("channel")
                .map(|v| v.trim_start_matches([' ', '=']).trim().to_string())
        })
    };
    let want = channel(sdk);
    match channel(dir) {
        Some(have) if Some(&have) == want.as_ref() => {}
        have => eprintln!(
            "ssdk: warning: the app's rust-toolchain.toml names {}; the SDK was made with {} \
             (copy the SDK's rust-toolchain.toml to be sure)",
            have.as_deref().unwrap_or("no toolchain"),
            want.as_deref().unwrap_or("?")
        ),
    }
}

/// The program's name, from Cargo.toml: its one `[[bin]]`, or the package.
fn program_name(cargo: &str) -> Result<String, String> {
    let (mut table, mut package, mut bins) = (String::new(), None, Vec::new());
    for line in cargo.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            table = line.to_string();
            continue;
        }
        let Some(value) = line
            .strip_prefix("name")
            .map(str::trim_start)
            .and_then(|v| v.strip_prefix('='))
        else {
            continue;
        };
        let value = value.trim().trim_matches('"').to_string();
        match table.as_str() {
            "[package]" => package = Some(value),
            "[[bin]]" => bins.push(value),
            _ => {}
        }
    }
    match bins.len() {
        0 => package.ok_or_else(|| "Cargo.toml names no package".to_string()),
        1 => Ok(bins.remove(0)),
        _ => Err("Cargo.toml has several programs ([[bin]]): an app is one program".into()),
    }
}

/// Can `name` name a program (and its package)?
fn valid_name(name: &str) -> bool {
    let mut b = name.bytes();
    b.next().is_some_and(|c| c.is_ascii_lowercase())
        && b.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'_')
        && name.len() <= 40
        && !TAKEN.contains(&name)
}

/// "my-app" is shown as "My app".
fn title_of(name: &str) -> String {
    let words = name.replace(['-', '_'], " ");
    let mut c = words.chars();
    c.next()
        .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
        .unwrap_or_default()
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for good in ["hello", "my-app", "calc2", "a_b"] {
            assert!(valid_name(good), "{good}");
        }
        for bad in [
            "",
            "Hello",
            "2calc",
            "-x",
            "my app",
            "core",
            "gui",
            "sefar-sdk",
            "a/b",
            &"a".repeat(41),
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
        assert_eq!(title_of("my-app"), "My app");
        assert_eq!(title_of("calculator"), "Calculator");
    }

    #[test]
    fn program_names() {
        let t = "[package]\nname = \"calc\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"calculator\"\npath = \"src/main.rs\"\n\n[dependencies]\nname = \"x\"\n";
        assert_eq!(program_name(t).unwrap(), "calculator");
        assert_eq!(program_name("[package]\nname=\"calc\"\n").unwrap(), "calc");
        assert!(program_name("[[bin]]\nname = \"a\"\n[[bin]]\nname = \"b\"\n").is_err());
        assert!(program_name("[dependencies]\n").is_err());
    }

    #[test]
    fn the_templates_make_a_good_manifest() {
        let text = include_str!("../templates/sefar.toml")
            .replace("@NAME@", "hello")
            .replace("@ID@", "org.example.hello")
            .replace("@TITLE@", "Hello");
        let m = sefar_manifest::parse(&text).unwrap();
        assert_eq!(
            (m.id, m.name, m.name_ar),
            ("org.example.hello", "Hello", "Hello")
        );
    }
}
