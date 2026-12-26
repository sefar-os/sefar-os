// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Sefar OS shell.
//!
//! Supports builtins, running programs from /bin, `|` pipelines, command
//! lists with `;`, `&&` and `||`, `<`, `>` and `>>` redirection, "double"
//! and 'single' quotes, shell variables (`NAME=value`, `$NAME`, `${NAME}`,
//! `$?`; kept in the shell, not passed to programs), `*` and `?` patterns
//! in file names, and a working directory.
//! `sh -s` reads commands without prompt or echo (used by tests and scripts).
#![no_std]
#![no_main]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::{format, vec};
use core::fmt::Write;
use libsefar::{self as os, Fd, INHERIT, entry, o};

entry!(main);

const HELP: &str = "\
Builtins:
  help                 this text
  echo TEXT...         print text
  ls [-l] [PATH]       list a directory (-l: permissions, owner, size)
  cat [FILE...]        print files (or stdin)
  cd [PATH] / pwd      change / show directory
  mkdir PATH, rm PATH  create directory / remove file or empty directory
  ps                   list threads
  mem, uptime          memory and uptime
  sleep MS             pause
  kill PID             stop a process (Ctrl+C stops the running command)
  shutdown, reboot     power off / restart the machine
  date                 current date and time
  id                   who am I (passwd: set passwords, root only)
  perm PATH            owner and permissions (rwx for the owner, rwx for others)
  chmod MODE PATH      change permissions, MODE in octal (e.g. 600, 644)
  chown USER PATH      give a file to a user (root only)
  clear                clear the screen
  true, false          do nothing, with status 0 / 1
  exit [CODE]          leave the shell
  NAME=value, set, unset NAME   shell variables ($NAME, ${NAME}, $? = last status)
Programs in /bin run by name, e.g. `hello a b`, `hello | upper`, `edit FILE` (text editor).
Keys: Up/Down history, Tab completes, Left/Right/Home/End move, Ctrl+U/K cut.
Lists: `a ; b` (both), `a && b` (b if a succeeded), `a || b` (b if a failed).
Patterns: `ls /bin/l*`, `cat /tmp/?.txt`. 'single quotes' keep $ and * as they are.
Redirection: `cmd > file`, `cmd >> file`, `cmd < file`. Files under /tmp (and, for users, their home) are writable.
";

struct Shell {
    cwd: String,
    last: i64,
    interactive: bool,
    /// "user@host" and the user's home folder, for the prompt.
    me: String,
    home: String,
    /// Line input: an editor with history and Tab completion when
    /// interactive, plain reading for scripts.
    editor: os::line::Editor,
    vars: BTreeMap<String, String>,
}

/// What separates two commands of a line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Seq,
    And,
    Or,
}

/// A piece of a command line after quoting and `$` expansion.
enum Tok {
    /// A word, and whether it had an unquoted `*` or `?` (a pattern).
    Word(String, bool),
    Pipe,
}

const BUILTINS: &[&str] = &[
    "cat", "cd", "chmod", "chown", "clear", "date", "echo", "exit", "false", "help", "id", "kill",
    "ls", "mem", "mkdir", "perm", "ps", "pwd", "reboot", "rm", "shutdown", "sleep", "true",
    "uptime", "whoami",
];

fn main(args: &[&str]) -> i32 {
    let interactive = args.get(1) != Some(&"-s");
    let (me, home) = if interactive {
        who_am_i()
    } else {
        (String::new(), String::new())
    };
    let mut sh = Shell {
        cwd: "/".into(),
        last: 0,
        interactive,
        me,
        home,
        editor: os::line::Editor::new(),
        vars: BTreeMap::new(),
    };
    if sh.interactive {
        os::set_console_leader(); // Ctrl+C kills what this shell runs
        os::println!("Type `help` for commands.");
    }
    loop {
        let Some(line) = sh.read_line() else {
            return sh.last as i32;
        };
        if let Some(code) = sh.run_line(line.trim()) {
            return code;
        }
    }
}

impl Shell {
    /// Read one line: with the line editor (history, cursor keys, Tab)
    /// when interactive, plainly for scripts. `None` at end of input.
    fn read_line(&mut self) -> Option<String> {
        if !self.interactive {
            return self.editor.read("", os::line::Echo::Silent, None);
        }
        // The home folder shows as ~, as in other shells (but not "/").
        let shown = match self.cwd.strip_prefix(self.home.as_str()) {
            Some(rest) if self.home.len() > 1 && (rest.is_empty() || rest.starts_with('/')) => {
                alloc::format!("~{}", rest)
            }
            _ => self.cwd.clone(),
        };
        let prompt = alloc::format!("{}:{}$ ", self.me, shown);
        let cwd = self.cwd.clone();
        let complete = move |word: &str| complete(&cwd, word);
        self.editor
            .read(&prompt, os::line::Echo::Full, Some(&complete))
    }

    fn abs(&self, p: &str) -> String {
        let joined = if p.starts_with('/') {
            p.to_string()
        } else {
            format!("{}/{}", self.cwd, p)
        };
        let mut parts: Vec<&str> = Vec::new();
        for c in joined.split('/') {
            match c {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                c => parts.push(c),
            }
        }
        format!("/{}", parts.join("/"))
    }

    /// Run one command line. Returns `Some(code)` when the shell should exit.
    /// Each item of a list (`a; b && c`) is expanded only when its turn
    /// comes, so `X=1; echo $X` sees the new value.
    fn run_line(&mut self, line: &str) -> Option<i32> {
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        for (op, item) in split_list(line) {
            let run = match op {
                Op::Seq => true,
                Op::And => self.last == 0,
                Op::Or => self.last != 0,
            };
            if !run {
                continue;
            }
            let toks = match self.lex(&item) {
                Ok(t) => t,
                Err(e) => {
                    os::eprintln!("sh: {}", e);
                    self.last = 2;
                    return None;
                }
            };
            let mut stages: Vec<Vec<String>> = vec![Vec::new()];
            for t in toks {
                match t {
                    Tok::Word(w, pattern) => {
                        let last = stages.last_mut().unwrap();
                        if pattern {
                            last.extend(self.glob(&w));
                        } else {
                            last.push(w);
                        }
                    }
                    Tok::Pipe => stages.push(Vec::new()),
                }
            }
            if stages.len() == 1 && stages[0].is_empty() {
                continue;
            }
            if let Some(code) = self.run_command(stages) {
                return Some(code);
            }
        }
        None
    }

    /// Run one pipeline (or a builtin that changes the shell). `Some` to
    /// leave the shell with that code.
    fn run_command(&mut self, stages: Vec<Vec<String>>) -> Option<i32> {
        if stages.iter().any(|s| s.is_empty()) {
            os::eprintln!("sh: syntax error near `|`");
            self.last = 2;
            return None;
        }
        let words = &stages[0];
        if stages.len() == 1 {
            match words[0].as_str() {
                "exit" => {
                    return Some(
                        words
                            .get(1)
                            .and_then(|c| c.parse().ok())
                            .unwrap_or(self.last as i32),
                    );
                }
                "unset" => {
                    for n in &words[1..] {
                        self.vars.remove(n);
                    }
                    self.last = 0;
                    return None;
                }
                "set" if words.len() == 1 => {
                    for (k, v) in &self.vars {
                        os::println!("{}={}", k, v);
                    }
                    self.last = 0;
                    return None;
                }
                _ => {}
            }
            // NAME=value ... on its own sets shell variables.
            if words.iter().all(|w| assignment(w).is_some()) {
                for w in words {
                    let (k, v) = assignment(w).unwrap();
                    self.vars.insert(k.into(), v.into());
                }
                self.last = 0;
                return None;
            }
        }
        self.last = self.run_pipeline(stages);
        None
    }

    fn var(&self, name: &str) -> String {
        match name {
            "?" => alloc::format!("{}", self.last),
            "PWD" => self.cwd.clone(),
            _ => self.vars.get(name).cloned().unwrap_or_default(),
        }
    }

    /// Split a line into words and operators: quotes, `$` expansion, and
    /// which words are file-name patterns.
    fn lex(&self, line: &str) -> Result<Vec<Tok>, &'static str> {
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut has = false;
        let mut pattern = false;
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        let mut quote: Option<char> = None;
        let flush = |out: &mut Vec<Tok>, cur: &mut String, has: &mut bool, pattern: &mut bool| {
            if *has {
                out.push(Tok::Word(core::mem::take(cur), *pattern));
            }
            *has = false;
            *pattern = false;
        };
        while i < chars.len() {
            let c = chars[i];
            match (quote, c) {
                (Some('\''), '\'') | (Some('"'), '"') => quote = None,
                (Some('\''), c) => cur.push(c),
                (None, '\'') | (None, '"') => {
                    quote = Some(c);
                    has = true;
                }
                (q, '$') if q != Some('\'') => {
                    // $NAME, ${NAME}, $?
                    let (name, used) = if chars.get(i + 1) == Some(&'?') {
                        (String::from("?"), 1)
                    } else if chars.get(i + 1) == Some(&'{') {
                        let end = chars[i + 2..]
                            .iter()
                            .position(|&c| c == '}')
                            .ok_or("missing `}`")?;
                        (chars[i + 2..i + 2 + end].iter().collect(), end + 2)
                    } else {
                        let n: String = chars[i + 1..]
                            .iter()
                            .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
                            .collect();
                        let len = n.chars().count();
                        (n, len)
                    };
                    if name.is_empty() {
                        cur.push('$');
                    } else {
                        cur.push_str(&self.var(&name));
                        i += used;
                    }
                    has = true;
                }
                (Some(_), c) => cur.push(c),
                (None, c) if c.is_whitespace() => flush(&mut out, &mut cur, &mut has, &mut pattern),
                (None, '|') => {
                    flush(&mut out, &mut cur, &mut has, &mut pattern);
                    out.push(Tok::Pipe);
                }
                (None, c) => {
                    if c == '*' || c == '?' {
                        pattern = true;
                    }
                    cur.push(c);
                    has = true;
                }
            }
            i += 1;
        }
        if quote.is_some() {
            return Err("missing closing quote");
        }
        flush(&mut out, &mut cur, &mut has, &mut pattern);
        Ok(out)
    }

    /// File names matching `word` (`*` and `?` in its last part), sorted;
    /// the word itself when nothing matches.
    fn glob(&self, word: &str) -> Vec<String> {
        let (dir, pat) = match word.rfind('/') {
            Some(i) => (&word[..=i], &word[i + 1..]),
            None => ("", word),
        };
        let abs = if dir.is_empty() {
            self.cwd.clone()
        } else {
            self.abs(dir)
        };
        let mut out: Vec<String> = os::readdir(&abs)
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, n)| (pat.starts_with('.') || !n.starts_with('.')) && matches(pat, n))
            .map(|(_, n)| alloc::format!("{}{}", dir, n))
            .collect();
        out.sort();
        if out.is_empty() {
            out.push(word.into());
        }
        out
    }

    fn run_pipeline(&mut self, stages: Vec<Vec<String>>) -> i64 {
        let n = stages.len();
        let mut prev_read: Option<u64> = None;
        let mut pids: Vec<u64> = Vec::new();
        let mut last_code = 0;
        for (i, stage) in stages.into_iter().enumerate() {
            let (argv, redir_in, redir_out) = match split_redirects(stage) {
                Ok(x) => x,
                Err(e) => {
                    os::eprintln!("sh: {}", e);
                    return 2;
                }
            };
            // stdin
            let mut close_after: Vec<u64> = Vec::new();
            let stdin = if let Some(p) = redir_in {
                match os::open(&self.abs(&p), o::READ) {
                    Ok(fd) => {
                        close_after.push(fd);
                        fd
                    }
                    Err(e) => {
                        os::eprintln!("sh: {}: {}", p, e);
                        return 1;
                    }
                }
            } else if let Some(fd) = prev_read.take() {
                close_after.push(fd);
                fd
            } else {
                INHERIT
            };
            // stdout
            let stdout = if let Some((p, append)) = redir_out {
                let flags = o::WRITE | o::CREATE | if append { o::APPEND } else { o::TRUNCATE };
                match os::open(&self.abs(&p), flags) {
                    Ok(fd) => {
                        close_after.push(fd);
                        fd
                    }
                    Err(e) => {
                        os::eprintln!("sh: {}: {}", p, e);
                        return 1;
                    }
                }
            } else if i + 1 < n {
                match os::pipe() {
                    Ok((r, w)) => {
                        prev_read = Some(r);
                        close_after.push(w);
                        w
                    }
                    Err(e) => {
                        os::eprintln!("sh: pipe: {}", e);
                        return 1;
                    }
                }
            } else {
                INHERIT
            };

            let args: Vec<&str> = argv.iter().map(|s| s.as_str()).collect();
            match self.builtin(&args, stdin, stdout) {
                Some(code) => last_code = code,
                None => {
                    let path = if args[0].contains('/') {
                        self.abs(args[0])
                    } else {
                        format!("/bin/{}", args[0])
                    };
                    match os::spawn(&path, &args, stdin, stdout) {
                        Ok(pid) => pids.push(pid),
                        Err(e) => {
                            os::eprintln!("sh: {}: {}", args[0], e);
                            last_code = 127;
                        }
                    }
                }
            }
            for fd in close_after {
                let _ = os::close(fd);
            }
        }
        if let Some(fd) = prev_read {
            let _ = os::close(fd);
        }
        let last_pid = pids.last().copied();
        for pid in pids {
            let code = os::wait(pid).unwrap_or(-1);
            if Some(pid) == last_pid {
                last_code = code;
                if code == os::KILLED {
                    os::eprintln!("^C (process {} stopped)", pid);
                } else if code <= -1000 {
                    os::eprintln!(
                        "sh: process {} killed by CPU exception {}",
                        pid,
                        -1000 - code
                    );
                }
            }
        }
        last_code
    }

    /// Run a builtin. `None` if `args[0]` is not one.
    fn builtin(&mut self, args: &[&str], stdin: u64, stdout: u64) -> Option<i64> {
        let mut out = Fd(if stdout == INHERIT { 1 } else { stdout });
        let input = if stdin == INHERIT { 0 } else { stdin };
        macro_rules! fail {
            ($($a:tt)*) => {{ os::eprintln!($($a)*); return Some(1); }};
        }
        match args[0] {
            "help" => {
                let _ = out.write_str(HELP);
            }
            "echo" => {
                let _ = writeln!(out, "{}", args[1..].join(" "));
            }
            "true" => {}
            "false" => return Some(1),
            "pwd" => {
                let _ = writeln!(out, "{}", self.cwd);
            }
            "cd" => {
                let p = self.abs(args.get(1).copied().unwrap_or("/"));
                match os::stat(&p) {
                    Ok(s) if s.kind == 2 => self.cwd = p,
                    Ok(_) => fail!("cd: {}: not a directory", p),
                    Err(e) => fail!("cd: {}: {}", p, e),
                }
            }
            "ls" => {
                let long = args.iter().skip(1).any(|a| *a == "-l");
                let path = args
                    .iter()
                    .skip(1)
                    .find(|a| !a.starts_with('-'))
                    .copied()
                    .unwrap_or(".");
                let p = self.abs(path);
                let users = if long { os::users::users() } else { Vec::new() };
                match os::readdir(&p) {
                    Ok(entries) => {
                        for (kind, name) in entries {
                            let full = self.abs(&format!("{}/{}", p, name));
                            let size = os::stat(&full).map(|s| s.size).unwrap_or(0);
                            if long {
                                // Type, rwx for the owner, rwx for others.
                                let (uid, mode) = os::perm(&full).unwrap_or((0, 0o644));
                                let bits = |m: u16| {
                                    let mut t = String::new();
                                    t.push(if m & 4 != 0 { 'r' } else { '-' });
                                    t.push(if m & 2 != 0 { 'w' } else { '-' });
                                    t.push(if m & 1 != 0 { 'x' } else { '-' });
                                    t
                                };
                                let owner = users
                                    .iter()
                                    .find(|u| u.uid == uid)
                                    .map_or(alloc::format!("{}", uid), |u| u.name.clone());
                                let t = match kind {
                                    'd' => 'd',
                                    'c' => 'c',
                                    _ => '-',
                                };
                                let shown = if kind == 'd' {
                                    format!("{}/", name)
                                } else {
                                    name
                                };
                                let _ = writeln!(
                                    out,
                                    "{}{}{}  {:<8} {:>9}  {}",
                                    t,
                                    bits(mode >> 6),
                                    bits(mode),
                                    owner,
                                    size,
                                    shown
                                );
                                continue;
                            }
                            match kind {
                                'd' => {
                                    let _ = writeln!(out, "  {}/", name);
                                }
                                'c' => {
                                    let _ = writeln!(out, "  {} (device)", name);
                                }
                                _ => {
                                    let _ = writeln!(out, "  {:<20} {:>8} bytes", name, size);
                                }
                            }
                        }
                    }
                    Err(e) => fail!("ls: {}: {}", p, e),
                }
            }
            "cat" => {
                // Bytes as they are: the file need not be text.
                let mut buf = vec![0u8; 64 << 10];
                let mut copy = |fd: u64, out: &mut Fd| -> Result<(), os::Errno> {
                    loop {
                        let n = os::read(fd, &mut buf)?;
                        if n == 0 {
                            return Ok(());
                        }
                        let mut rest = &buf[..n];
                        while !rest.is_empty() {
                            let done = os::write(out.0, rest)?;
                            rest = &rest[done..];
                        }
                    }
                };
                if args.len() == 1
                    && let Err(e) = copy(input, &mut out)
                {
                    fail!("cat: {}", e);
                }
                for f in &args[1..] {
                    let p = self.abs(f);
                    match os::open(&p, o::READ) {
                        Ok(fd) => {
                            let r = copy(fd, &mut out);
                            let _ = os::close(fd);
                            if let Err(e) = r {
                                fail!("cat: {}: {}", f, e);
                            }
                        }
                        Err(e) => fail!("cat: {}: {}", f, e),
                    }
                }
            }
            "mkdir" => {
                let Some(p) = args.get(1) else {
                    fail!("usage: mkdir PATH")
                };
                if let Err(e) = os::mkdir(&self.abs(p)) {
                    fail!("mkdir: {}: {}", p, e);
                }
            }
            "perm" => {
                let Some(p) = args.get(1) else {
                    fail!("usage: perm PATH")
                };
                match os::perm(&self.abs(p)) {
                    Ok((uid, mode)) => {
                        let owner = os::users::users()
                            .into_iter()
                            .find(|u| u.uid == uid)
                            .map_or_else(|| uid.to_string(), |u| u.name);
                        let _ = writeln!(out, "{} {:o} {} {}", os::mode_text(mode), mode, owner, p);
                    }
                    Err(e) => fail!("perm: {}: {}", p, e),
                }
            }
            "chmod" => {
                let (Some(m), Some(p)) = (args.get(1), args.get(2)) else {
                    fail!("usage: chmod MODE PATH")
                };
                let Ok(mode) = u16::from_str_radix(m, 8) else {
                    fail!("chmod: {}: mode is octal, like 600 or 644", m)
                };
                if let Err(e) = os::chmod(&self.abs(p), mode) {
                    fail!("chmod: {}: {}", p, e);
                }
            }
            "chown" => {
                let (Some(who), Some(p)) = (args.get(1), args.get(2)) else {
                    fail!("usage: chown USER PATH")
                };
                let uid = match who.parse::<u32>() {
                    Ok(n) => n,
                    Err(_) => match os::users::users().into_iter().find(|u| u.name == *who) {
                        Some(u) => u.uid,
                        None => fail!("chown: no user {}", who),
                    },
                };
                if let Err(e) = os::chown(&self.abs(p), uid) {
                    fail!("chown: {}: {}", p, e);
                }
            }
            "rm" => {
                let Some(p) = args.get(1) else {
                    fail!("usage: rm PATH")
                };
                if let Err(e) = os::unlink(&self.abs(p)) {
                    fail!("rm: {}: {}", p, e);
                }
            }
            "ps" => match os::ps() {
                Ok(t) => {
                    let _ = out.write_str(&t);
                }
                Err(e) => fail!("ps: {}", e),
            },
            "mem" => {
                let s = os::sysinfo();
                let _ = writeln!(
                    out,
                    "physical: {} KiB total, {} KiB free ({} KiB used)\nkernel heap: {} bytes in use",
                    s.mem_total_kib,
                    s.mem_free_kib,
                    s.mem_total_kib - s.mem_free_kib,
                    s.heap_used_bytes
                );
            }
            "uptime" => {
                let s = os::sysinfo();
                let _ = writeln!(
                    out,
                    "up {}.{:03} s, {} CPU(s), {} threads, {} processes",
                    s.uptime_ms / 1000,
                    s.uptime_ms % 1000,
                    s.cpus,
                    s.threads,
                    s.processes
                );
            }
            "sleep" => os::sleep_ms(args.get(1).and_then(|a| a.parse().ok()).unwrap_or(1000)),
            "date" => {
                let (y, mo, d, h, mi, s) = os::local_time();
                let tz = os::clock().2;
                let _ = writeln!(
                    out,
                    "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {}{:02}:{:02}",
                    y,
                    mo,
                    d,
                    h,
                    mi,
                    s,
                    if tz < 0 { '-' } else { '+' },
                    tz.abs() / 3600,
                    tz.abs() / 60 % 60
                );
            }
            "id" | "whoami" => {
                let uid = os::getuid();
                let name = os::users::users()
                    .into_iter()
                    .find(|u| u.uid == uid)
                    .map_or_else(|| format!("{}", uid), |u| u.name);
                let _ = writeln!(out, "uid={}({})", uid, name);
            }
            "shutdown" => {
                let _ = writeln!(out, "Powering off...");
                if let Err(e) = os::shutdown() {
                    fail!("shutdown: {}", e);
                }
            }
            "reboot" => {
                let _ = writeln!(out, "Restarting...");
                if let Err(e) = os::reboot() {
                    fail!("reboot: {}", e);
                }
            }
            "kill" => {
                let Some(pid) = args.get(1).and_then(|p| p.parse().ok()) else {
                    fail!("usage: kill PID")
                };
                if let Err(e) = os::kill(pid) {
                    fail!("kill: {}: {}", pid, e);
                }
            }
            "clear" => {
                let _ = out.write_str("\x0c");
            }
            _ => return None,
        }
        Some(0)
    }
}

/// Split a line at `;`, `&&` and `||` outside quotes: each item with the
/// operator before it (`Seq` for the first).
fn split_list(line: &str) -> Vec<(Op, String)> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut op = Op::Seq;
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match (quote, c) {
            (Some(q), c) if c == q => {
                quote = None;
                cur.push(c);
            }
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                cur.push(c);
            }
            (None, ';') => {
                out.push((op, core::mem::take(&mut cur)));
                op = Op::Seq;
            }
            (None, '&') if next == Some('&') => {
                out.push((op, core::mem::take(&mut cur)));
                op = Op::And;
                i += 1;
            }
            (None, '|') if next == Some('|') => {
                out.push((op, core::mem::take(&mut cur)));
                op = Op::Or;
                i += 1;
            }
            _ => cur.push(c),
        }
        i += 1;
    }
    out.push((op, cur));
    out
}

/// Split on whitespace, keeping "double quoted" words together.
/// `NAME=value` -> (NAME, value) when NAME is a valid variable name.
fn assignment(w: &str) -> Option<(&str, &str)> {
    let (k, v) = w.split_once('=')?;
    let ok = !k.is_empty()
        && !k.starts_with(|c: char| c.is_ascii_digit())
        && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    ok.then_some((k, v))
}

/// Does `name` match `pat` (`*` any run of characters, `?` one)?
fn matches(pat: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pat.chars().collect(), name.chars().collect());
    // Iterative wildcard match with backtracking to the last `*`.
    let (mut i, mut j) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while j < n.len() {
        if i < p.len() && (p[i] == '?' || p[i] == n[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(s) = star {
            i = s + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    while i < p.len() && p[i] == '*' {
        i += 1;
    }
    i == p.len()
}

type Redirects = (Vec<String>, Option<String>, Option<(String, bool)>);

fn split_redirects(words: Vec<String>) -> Result<Redirects, &'static str> {
    let mut argv = Vec::new();
    let (mut rin, mut rout) = (None, None);
    let mut it = words.into_iter();
    while let Some(w) = it.next() {
        match w.as_str() {
            "<" => rin = Some(it.next().ok_or("missing file after `<`")?),
            ">" => rout = Some((it.next().ok_or("missing file after `>`")?, false)),
            ">>" => rout = Some((it.next().ok_or("missing file after `>>`")?, true)),
            _ => argv.push(w),
        }
    }
    if argv.is_empty() {
        return Err("missing command");
    }
    Ok((argv, rin, rout))
}

/// "user@host" and the user's home folder, for the prompt.
fn who_am_i() -> (String, String) {
    let uid = os::getuid();
    let user = os::users::users().into_iter().find(|u| u.uid == uid);
    let name = user
        .as_ref()
        .map_or_else(|| format!("{}", uid), |u| u.name.clone());
    let home = user.map_or_else(String::new, |u| u.home);
    (format!("{}@{}", name, os::users::hostname()), home)
}

/// Tab completion for `word`: a command name (built-ins and /bin) when it
/// has no `/`, otherwise a path (directories end with `/`).
fn complete(cwd: &str, word: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let (dir, prefix, shown) = match word.rfind('/') {
        Some(i) => (
            word[..=i].to_string(),
            &word[i + 1..],
            word[..=i].to_string(),
        ),
        None => {
            for b in BUILTINS {
                if b.starts_with(word) {
                    out.push((*b).into());
                }
            }
            (String::from("/bin/"), word, String::new())
        }
    };
    let abs = if dir.starts_with('/') {
        dir.clone()
    } else if cwd == "/" {
        alloc::format!("/{}", dir)
    } else {
        alloc::format!("{}/{}", cwd, dir)
    };
    for (kind, name) in os::readdir(&abs).unwrap_or_default() {
        if name.starts_with(prefix) && !name.starts_with('.') {
            let slash = if kind == 'd' { "/" } else { "" };
            out.push(alloc::format!("{}{}{}", shown, name, slash));
        }
    }
    out.sort();
    out.dedup();
    out
}
