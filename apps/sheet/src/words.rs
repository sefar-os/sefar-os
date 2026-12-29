// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What a file holds that is not shown, in words.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use sheet_core::book::Book;
use sheet_core::kept::What;

/// One, two, three to ten, more; then one and many in English.
type Names = [&'static str; 6];

fn names(w: &What) -> Names {
    match w {
        What::Chart => [
            "رسم بياني",
            "رسمان بيانيان",
            "رسوم بيانية",
            "رسما بيانيا",
            "chart",
            "charts",
        ],
        What::Picture => ["صورة", "صورتان", "صور", "صورة", "picture", "pictures"],
        What::Shape => ["شكل", "شكلان", "أشكال", "شكلا", "shape", "shapes"],
        What::Note => ["تعليق", "تعليقان", "تعليقات", "تعليقا", "note", "notes"],
        What::Rule => [
            "قاعدة تلوين",
            "قاعدتا تلوين",
            "قواعد تلوين",
            "قاعدة تلوين",
            "colour rule",
            "colour rules",
        ],
        What::Check => [
            "شرط إدخال",
            "شرطا إدخال",
            "شروط إدخال",
            "شرط إدخال",
            "input rule",
            "input rules",
        ],
        What::Table => [
            "جدول منسق",
            "جدولان منسقان",
            "جداول منسقة",
            "جدولا منسقا",
            "styled table",
            "styled tables",
        ],
        What::Pivot => [
            "جدول محوري",
            "جدولان محوريان",
            "جداول محورية",
            "جدولا محوريا",
            "pivot table",
            "pivot tables",
        ],
        What::Sparkline => [
            "رسم داخل خلية",
            "رسمان داخل الخلايا",
            "رسوم داخل الخلايا",
            "رسما داخل الخلايا",
            "chart in a cell",
            "charts in cells",
        ],
        What::Filter => ["تصفية", "تصفيتان", "تصفيات", "تصفية", "filter", "filters"],
        What::Link => ["رابط", "رابطان", "روابط", "رابطا", "link", "links"],
        What::Control => [
            "عنصر تحكم",
            "عنصرا تحكم",
            "عناصر تحكم",
            "عنصر تحكم",
            "button or box",
            "buttons and boxes",
        ],
        What::Written => [
            "نص بأكثر من خط",
            "نصان بأكثر من خط",
            "نصوص بأكثر من خط",
            "نصا بأكثر من خط",
            "text in several fonts",
            "texts in several fonts",
        ],
        What::Array => [
            "معادلة صفيف",
            "معادلتا صفيف",
            "معادلات صفيف",
            "معادلة صفيف",
            "array formula",
            "array formulas",
        ],
        What::Function => [
            "دالة لا نعرفها",
            "دالتان لا نعرفهما",
            "دوال لا نعرفها",
            "دالة لا نعرفها",
            "function we do not have",
            "functions we do not have",
        ],
        What::Closed => [
            "ورقة محمية",
            "ورقتان محميتان",
            "أوراق محمية",
            "ورقة محمية",
            "protected sheet",
            "protected sheets",
        ],
        What::Macro => [
            "ماكرو",
            "برنامجا ماكرو",
            "برامج ماكرو",
            "برنامج ماكرو",
            "macro",
            "macros",
        ],
        What::Outside => [
            "ارتباط بملف آخر",
            "ارتباطان بملفين آخرين",
            "ارتباطات بملفات أخرى",
            "ارتباطا بملفات أخرى",
            "link to another file",
            "links to other files",
        ],
        What::ChartSheet => [
            "ورقة رسم بياني",
            "ورقتا رسم بياني",
            "أوراق رسم بياني",
            "ورقة رسم بياني",
            "chart sheet",
            "chart sheets",
        ],
        What::Other(_) => [
            "شيء آخر",
            "شيئان آخران",
            "أشياء أخرى",
            "شيئا آخر",
            "other thing",
            "other things",
        ],
    }
}

/// `3 charts`, `رسمان بيانيان`.
fn counted(names: &Names, n: u32, arabic: bool) -> String {
    match (arabic, n) {
        (true, 1) => names[0].into(),
        (true, 2) => names[1].into(),
        (true, n) if (3..=10).contains(&(n % 100)) => format!("{n} {}", names[2]),
        (true, n) => format!("{n} {}", names[3]),
        (false, 1) => format!("1 {}", names[4]),
        (false, n) => format!("{n} {}", names[5]),
    }
}

/// What is not shown of a book: each kind once, how many, and where.
#[derive(Default)]
pub struct Unseen(Vec<(What, u32, Vec<u16>)>);

impl Unseen {
    pub fn of(b: &Book) -> Unseen {
        let mut all: Vec<(What, u32, Vec<u16>)> = Vec::new();
        for f in b.not_shown() {
            // Things we have no name for are one kind.
            let same = |w: &What| *w == f.what || names(w) == names(&f.what);
            match all.iter_mut().find(|a| same(&a.0)) {
                Some(a) => {
                    a.1 = a.1.saturating_add(f.count);
                    if !a.2.contains(&f.sheet) {
                        a.2.push(f.sheet);
                    }
                }
                None => all.push((f.what, f.count, Vec::from([f.sheet]))),
            }
        }
        // What a person looks for first comes first.
        all.sort_by(|a, b| a.0.cmp(&b.0));
        Unseen(all)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// One line: how many, and the first kinds unless it is to be `short`.
    pub fn line(&self, arabic: bool, short: bool) -> String {
        let n = self.0.iter().fold(0u32, |n, a| n.saturating_add(a.1));
        let what = ["شيء", "شيئان", "أشياء", "شيئا", "thing", "things"];
        let what = counted(&what, n, arabic);
        if arabic {
            let not = match n {
                2 => "لا نعرضهما",
                3..=10 => "لا نعرضها",
                _ => "لا نعرضه",
            };
            let mut out = format!("في هذا الملف {what} {not}");
            if !short {
                let kinds: Vec<String> = self
                    .0
                    .iter()
                    .take(3)
                    .map(|a| counted(&names(&a.0), a.1, true))
                    .collect();
                out = format!("{out}: {}", kinds.join(" و"));
                if self.0.len() > 3 {
                    out += " وغيرها";
                }
                out += ". وستبقى فيه عند الحفظ.";
            }
            return out;
        }
        let mut out = format!("This file holds {what} we do not show");
        if !short {
            let kinds: Vec<String> = self
                .0
                .iter()
                .take(3)
                .map(|a| counted(&names(&a.0), a.1, false))
                .collect();
            out = format!("{out}: {}", kinds.join(", "));
            if self.0.len() > 3 {
                out += " and more";
            }
            out += if n == 1 {
                ". It stays in the file when you save."
            } else {
                ". They stay in the file when you save."
            };
        }
        out
    }

    /// A line for each kind, with the sheets' names; at most `most`.
    pub fn list(&self, b: &Book, arabic: bool, most: usize) -> String {
        let mut out: Vec<String> = Vec::new();
        for (what, n, sheets) in &self.0 {
            let mut line = counted(&names(what), *n, arabic);
            let at: Vec<&str> = sheets
                .iter()
                .filter_map(|s| Some(b.sheets[b.place(*s)?].name.as_str()))
                .collect();
            if let Some(first) = at.first() {
                line = format!("{line} — {first}");
                if at.len() > 1 {
                    line = format!("{line} +{}", at.len() - 1);
                }
            }
            out.push(line);
        }
        if out.len() > most {
            let left = out.len() + 1 - most.max(1);
            out.truncate(most.max(1) - 1);
            out.push(if arabic {
                format!("وأنواع أخرى: {left}")
            } else {
                format!("Other kinds: {left}")
            });
        }
        out.join("\n")
    }
}
