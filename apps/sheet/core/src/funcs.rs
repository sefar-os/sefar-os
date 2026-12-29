// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The functions a formula can call: their names in English and French, how
//! many values they take, and what the person is told of them. What they do
//! is in `calc.rs`.

use alloc::string::String;
use alloc::vec::Vec;

/// How a function takes its values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    /// One value each: over an area it is worked out for each cell.
    Ones,
    /// Whole areas.
    Areas,
    /// It works out only what it needs (`IF`).
    Itself,
}

pub struct Func {
    pub id: F,
    pub en: &'static str,
    pub fr: &'static str,
    pub least: u8,
    /// 255: any number.
    pub most: u8,
    pub takes: Takes,
    /// Added to the format after 2007: its name in a file has a mark.
    pub newer: bool,
    /// The names of its values, English and Arabic.
    pub args: (&'static str, &'static str),
    pub what: (&'static str, &'static str),
}

macro_rules! funcs {
    ($($id:ident $en:literal $fr:literal $least:literal $most:literal $takes:ident $newer:literal
       $a:literal $b:literal $c:literal $d:literal)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u8)]
        pub enum F { $($id),* }

        pub static ALL: &[Func] = &[$(Func {
            id: F::$id, en: $en, fr: $fr, least: $least, most: $most, takes: Takes::$takes,
            newer: $newer == 1, args: ($a, $b), what: ($c, $d),
        }),*];
    };
}

#[rustfmt::skip]
funcs! {
    Sum "SUM" "SOMME" 1 255 Areas 0 "numbers…" "أرقام…" "adds up numbers" "مجموع الأرقام"
    Average "AVERAGE" "MOYENNE" 1 255 Areas 0 "numbers…" "أرقام…" "the average" "المتوسط"
    Min "MIN" "MIN" 1 255 Areas 0 "numbers…" "أرقام…" "the smallest number" "أصغر رقم"
    Max "MAX" "MAX" 1 255 Areas 0 "numbers…" "أرقام…" "the largest number" "أكبر رقم"
    Count "COUNT" "NB" 1 255 Areas 0 "cells…" "خلايا…" "how many numbers" "عدد الأرقام"
    CountA "COUNTA" "NBVAL" 1 255 Areas 0 "cells…" "خلايا…" "how many filled cells" "عدد الخلايا المملوءة"
    CountBlank "COUNTBLANK" "NB.VIDE" 1 1 Areas 0 "cells" "خلايا" "how many empty cells" "عدد الخلايا الفارغة"
    CountIf "COUNTIF" "NB.SI" 2 2 Areas 0 "cells;condition" "خلايا;شرط" "counts what meets a condition" "عدد ما يحقق شرطا"
    CountIfs "COUNTIFS" "NB.SI.ENS" 2 254 Areas 0 "cells;condition;…" "خلايا;شرط;…" "counts with several conditions" "عدد ما يحقق عدة شروط"
    SumIf "SUMIF" "SOMME.SI" 2 3 Areas 0 "cells;condition;numbers" "خلايا;شرط;أرقام" "adds what meets a condition" "مجموع ما يحقق شرطا"
    SumIfs "SUMIFS" "SOMME.SI.ENS" 3 255 Areas 0 "numbers;cells;condition;…" "أرقام;خلايا;شرط;…" "adds with several conditions" "مجموع بعدة شروط"
    AverageIf "AVERAGEIF" "MOYENNE.SI" 2 3 Areas 0 "cells;condition;numbers" "خلايا;شرط;أرقام" "the average of what meets a condition" "متوسط ما يحقق شرطا"
    AverageIfs "AVERAGEIFS" "MOYENNE.SI.ENS" 3 255 Areas 0 "numbers;cells;condition;…" "أرقام;خلايا;شرط;…" "the average with several conditions" "متوسط بعدة شروط"
    SumProduct "SUMPRODUCT" "SOMMEPROD" 1 255 Areas 0 "numbers;numbers;…" "أرقام;أرقام;…" "multiplies, then adds" "يضرب ثم يجمع"
    SumSq "SUMSQ" "SOMME.CARRES" 1 255 Areas 0 "numbers…" "أرقام…" "adds up squares" "مجموع المربعات"
    Product "PRODUCT" "PRODUIT" 1 255 Areas 0 "numbers…" "أرقام…" "multiplies numbers" "جداء الأرقام"
    Median "MEDIAN" "MEDIANE" 1 255 Areas 0 "numbers…" "أرقام…" "the number in the middle" "الرقم الأوسط"
    Mode "MODE" "MODE" 1 255 Areas 0 "numbers…" "أرقام…" "the most frequent number" "أكثر رقم تكرارا"
    Large "LARGE" "GRANDE.VALEUR" 2 2 Areas 0 "numbers;place" "أرقام;ترتيب" "the 2nd, 3rd… largest" "الأكبر حسب الترتيب"
    Small "SMALL" "PETITE.VALEUR" 2 2 Areas 0 "numbers;place" "أرقام;ترتيب" "the 2nd, 3rd… smallest" "الأصغر حسب الترتيب"
    Rank "RANK" "RANG" 2 3 Areas 0 "number;numbers;upward" "رقم;أرقام;تصاعدي" "a number's place in a list" "ترتيب رقم في قائمة"
    StDev "STDEV" "ECARTYPE" 1 255 Areas 0 "numbers…" "أرقام…" "the standard deviation of a sample" "الانحراف المعياري لعينة"
    StDevP "STDEVP" "ECARTYPEP" 1 255 Areas 0 "numbers…" "أرقام…" "the standard deviation of all" "الانحراف المعياري للكل"
    Var "VAR" "VAR" 1 255 Areas 0 "numbers…" "أرقام…" "the variance of a sample" "التباين لعينة"
    VarP "VARP" "VAR.P" 1 255 Areas 0 "numbers…" "أرقام…" "the variance of all" "التباين للكل"
    If "IF" "SI" 2 3 Itself 0 "condition;if true;if not" "شرط;إن تحقق;وإلا" "one value or another" "قيمة أو أخرى حسب شرط"
    IfError "IFERROR" "SIERREUR" 2 2 Itself 0 "value;if an error" "قيمة;عند الخطأ" "what to show for an error" "ما يظهر عند الخطأ"
    IfNa "IFNA" "SI.NON.DISP" 2 2 Itself 1 "value;if not found" "قيمة;إن لم توجد" "what to show for #N/A" "ما يظهر بدل #N/A"
    And "AND" "ET" 1 255 Areas 0 "conditions…" "شروط…" "whether all are true" "هل تحققت كلها"
    Or "OR" "OU" 1 255 Areas 0 "conditions…" "شروط…" "whether any is true" "هل تحقق أحدها"
    Xor "XOR" "OUX" 1 255 Areas 1 "conditions…" "شروط…" "whether an odd number are true" "هل تحقق عدد فردي منها"
    Not "NOT" "NON" 1 1 Ones 0 "condition" "شرط" "true for false" "عكس الشرط"
    True "TRUE" "VRAI" 0 0 Ones 0 "" "" "true" "صحيح"
    False "FALSE" "FAUX" 0 0 Ones 0 "" "" "false" "خطأ"
    Round "ROUND" "ARRONDI" 2 2 Ones 0 "number;digits" "رقم;أرقام بعد الفاصلة" "rounds to the nearest" "يقرّب إلى الأقرب"
    RoundUp "ROUNDUP" "ARRONDI.SUP" 2 2 Ones 0 "number;digits" "رقم;أرقام بعد الفاصلة" "rounds up" "يقرّب إلى الأعلى"
    RoundDown "ROUNDDOWN" "ARRONDI.INF" 2 2 Ones 0 "number;digits" "رقم;أرقام بعد الفاصلة" "rounds down" "يقرّب إلى الأسفل"
    Int "INT" "ENT" 1 1 Ones 0 "number" "رقم" "the whole number below" "العدد الصحيح الأدنى"
    Trunc "TRUNC" "TRONQUE" 1 2 Ones 0 "number;digits" "رقم;أرقام بعد الفاصلة" "cuts digits off" "يحذف ما بعد الفاصلة"
    Ceiling "CEILING" "PLAFOND" 2 2 Ones 0 "number;step" "رقم;مضاعف" "up to a multiple" "إلى المضاعف الأعلى"
    Floor "FLOOR" "PLANCHER" 2 2 Ones 0 "number;step" "رقم;مضاعف" "down to a multiple" "إلى المضاعف الأدنى"
    MRound "MROUND" "ARRONDI.AU.MULTIPLE" 2 2 Ones 0 "number;step" "رقم;مضاعف" "to the nearest multiple" "إلى أقرب مضاعف"
    Even "EVEN" "PAIR" 1 1 Ones 0 "number" "رقم" "up to an even number" "إلى عدد زوجي"
    Odd "ODD" "IMPAIR" 1 1 Ones 0 "number" "رقم" "up to an odd number" "إلى عدد فردي"
    Abs "ABS" "ABS" 1 1 Ones 0 "number" "رقم" "without its sign" "القيمة دون إشارة"
    Sign "SIGN" "SIGNE" 1 1 Ones 0 "number" "رقم" "1, 0 or -1" "إشارة الرقم"
    Mod "MOD" "MOD" 2 2 Ones 0 "number;by" "رقم;على" "the rest of a division" "باقي القسمة"
    Quotient "QUOTIENT" "QUOTIENT" 2 2 Ones 0 "number;by" "رقم;على" "a division without the rest" "حاصل القسمة الصحيح"
    Power "POWER" "PUISSANCE" 2 2 Ones 0 "number;power" "رقم;أس" "a number to a power" "رقم مرفوع إلى أس"
    Sqrt "SQRT" "RACINE" 1 1 Ones 0 "number" "رقم" "the square root" "الجذر التربيعي"
    Exp "EXP" "EXP" 1 1 Ones 0 "power" "أس" "e to a power" "العدد e مرفوعا إلى أس"
    Ln "LN" "LN" 1 1 Ones 0 "number" "رقم" "the natural logarithm" "اللوغاريتم الطبيعي"
    Log "LOG" "LOG" 1 2 Ones 0 "number;base" "رقم;أساس" "the logarithm" "اللوغاريتم"
    Log10 "LOG10" "LOG10" 1 1 Ones 0 "number" "رقم" "the logarithm to base 10" "اللوغاريتم العشري"
    Pi "PI" "PI" 0 0 Ones 0 "" "" "3.14159…" "العدد 3.14159…"
    Sin "SIN" "SIN" 1 1 Ones 0 "angle" "زاوية" "the sine" "الجيب"
    Cos "COS" "COS" 1 1 Ones 0 "angle" "زاوية" "the cosine" "جيب التمام"
    Tan "TAN" "TAN" 1 1 Ones 0 "angle" "زاوية" "the tangent" "الظل"
    Asin "ASIN" "ASIN" 1 1 Ones 0 "number" "رقم" "the angle of a sine" "زاوية الجيب"
    Acos "ACOS" "ACOS" 1 1 Ones 0 "number" "رقم" "the angle of a cosine" "زاوية جيب التمام"
    Atan "ATAN" "ATAN" 1 1 Ones 0 "number" "رقم" "the angle of a tangent" "زاوية الظل"
    Atan2 "ATAN2" "ATAN2" 2 2 Ones 0 "x;y" "x;y" "the angle of a point" "زاوية نقطة"
    Radians "RADIANS" "RADIANS" 1 1 Ones 0 "degrees" "درجات" "degrees to radians" "من الدرجات إلى الراديان"
    Degrees "DEGREES" "DEGRES" 1 1 Ones 0 "radians" "راديان" "radians to degrees" "من الراديان إلى الدرجات"
    Rand "RAND" "ALEA" 0 0 Ones 0 "" "" "a number by chance, 0 to 1" "رقم عشوائي بين 0 و1"
    RandBetween "RANDBETWEEN" "ALEA.ENTRE.BORNES" 2 2 Ones 0 "from;to" "من;إلى" "a whole number by chance" "عدد صحيح عشوائي"
    VLookup "VLOOKUP" "RECHERCHEV" 3 4 Areas 0 "value;table;column;nearest" "قيمة;جدول;عمود;أقرب" "finds a row by its first column" "يبحث في العمود الأول"
    HLookup "HLOOKUP" "RECHERCHEH" 3 4 Areas 0 "value;table;row;nearest" "قيمة;جدول;صف;أقرب" "finds a column by its first row" "يبحث في الصف الأول"
    Match "MATCH" "EQUIV" 2 3 Areas 0 "value;cells;how" "قيمة;خلايا;كيف" "a value's place in a list" "مكان قيمة في قائمة"
    Index "INDEX" "INDEX" 2 3 Areas 0 "table;row;column" "جدول;صف;عمود" "the cell at a place" "الخلية في مكان معيّن"
    Choose "CHOOSE" "CHOISIR" 2 255 Itself 0 "number;first;second;…" "رقم;الأول;الثاني;…" "one of several values" "واحدة من عدة قيم"
    Row "ROW" "LIGNE" 0 1 Areas 0 "cell" "خلية" "a cell's row" "رقم الصف"
    Column "COLUMN" "COLONNE" 0 1 Areas 0 "cell" "خلية" "a cell's column" "رقم العمود"
    Rows "ROWS" "LIGNES" 1 1 Areas 0 "cells" "خلايا" "how many rows" "عدد الصفوف"
    Columns "COLUMNS" "COLONNES" 1 1 Areas 0 "cells" "خلايا" "how many columns" "عدد الأعمدة"
    Left "LEFT" "GAUCHE" 1 2 Ones 0 "text;letters" "نص;حروف" "the first letters" "الحروف الأولى"
    Right "RIGHT" "DROITE" 1 2 Ones 0 "text;letters" "نص;حروف" "the last letters" "الحروف الأخيرة"
    Mid "MID" "STXT" 3 3 Ones 0 "text;from;letters" "نص;من;حروف" "letters from the middle" "حروف من الوسط"
    Len "LEN" "NBCAR" 1 1 Ones 0 "text" "نص" "how many letters" "عدد الحروف"
    Trim "TRIM" "SUPPRESPACE" 1 1 Ones 0 "text" "نص" "takes extra spaces out" "يحذف الفراغات الزائدة"
    Upper "UPPER" "MAJUSCULE" 1 1 Ones 0 "text" "نص" "in capital letters" "بحروف كبيرة"
    Lower "LOWER" "MINUSCULE" 1 1 Ones 0 "text" "نص" "in small letters" "بحروف صغيرة"
    Proper "PROPER" "NOMPROPRE" 1 1 Ones 0 "text" "نص" "a capital for each word" "حرف كبير لكل كلمة"
    Concatenate "CONCATENATE" "CONCATENER" 1 255 Ones 0 "texts…" "نصوص…" "joins texts" "يصل النصوص"
    Concat "CONCAT" "CONCAT" 1 255 Areas 1 "texts…" "نصوص…" "joins texts and areas" "يصل النصوص والنطاقات"
    TextJoin "TEXTJOIN" "JOINDRE.TEXTE" 3 255 Areas 1 "between;skip empty;texts…" "بينها;تجاوز الفارغ;نصوص…" "joins with something between" "يصل النصوص بفاصل"
    Substitute "SUBSTITUTE" "SUBSTITUE" 3 4 Ones 0 "text;old;new;which" "نص;قديم;جديد;أيها" "puts one text for another" "يبدّل نصا بآخر"
    Replace "REPLACE" "REMPLACER" 4 4 Ones 0 "text;from;letters;new" "نص;من;حروف;جديد" "replaces by place" "يبدّل حسب المكان"
    Find "FIND" "TROUVE" 2 3 Ones 0 "what;text;from" "ما;نص;من" "a text's place, exactly" "مكان نص بالحروف نفسها"
    Search "SEARCH" "CHERCHE" 2 3 Ones 0 "what;text;from" "ما;نص;من" "a text's place" "مكان نص داخل آخر"
    Rept "REPT" "REPT" 2 2 Ones 0 "text;times" "نص;مرات" "repeats a text" "يكرر نصا"
    Exact "EXACT" "EXACT" 2 2 Ones 0 "text;text" "نص;نص" "whether they are the same" "هل النصان متطابقان"
    Value "VALUE" "CNUM" 1 1 Ones 0 "text" "نص" "a text's number" "الرقم المكتوب نصا"
    Text "TEXT" "TEXTE" 2 2 Ones 0 "number;format" "رقم;تنسيق" "a number as text" "رقم في صورة نص"
    Char "CHAR" "CAR" 1 1 Ones 0 "number" "رقم" "the letter of a number" "الحرف حسب رقمه"
    Code "CODE" "CODE" 1 1 Ones 0 "text" "نص" "the number of a letter" "رقم الحرف"
    T "T" "T" 1 1 Ones 0 "value" "قيمة" "the value if it is text" "القيمة إن كانت نصا"
    N "N" "N" 1 1 Ones 0 "value" "قيمة" "the value as a number" "القيمة رقما"
    Date "DATE" "DATE" 3 3 Ones 0 "year;month;day" "سنة;شهر;يوم" "a date" "تاريخ"
    Time "TIME" "TEMPS" 3 3 Ones 0 "hour;minute;second" "ساعة;دقيقة;ثانية" "a time" "وقت"
    Year "YEAR" "ANNEE" 1 1 Ones 0 "date" "تاريخ" "a date's year" "السنة"
    Month "MONTH" "MOIS" 1 1 Ones 0 "date" "تاريخ" "a date's month" "الشهر"
    Day "DAY" "JOUR" 1 1 Ones 0 "date" "تاريخ" "a date's day" "اليوم"
    Hour "HOUR" "HEURE" 1 1 Ones 0 "time" "وقت" "a time's hour" "الساعة"
    Minute "MINUTE" "MINUTE" 1 1 Ones 0 "time" "وقت" "a time's minute" "الدقيقة"
    Second "SECOND" "SECONDE" 1 1 Ones 0 "time" "وقت" "a time's second" "الثانية"
    Today "TODAY" "AUJOURDHUI" 0 0 Ones 0 "" "" "today's date" "تاريخ اليوم"
    Now "NOW" "MAINTENANT" 0 0 Ones 0 "" "" "the date and time now" "التاريخ والوقت الآن"
    WeekDay "WEEKDAY" "JOURSEM" 1 2 Ones 0 "date;how" "تاريخ;كيف" "the day of the week" "رقم اليوم في الأسبوع"
    DateValue "DATEVALUE" "DATEVAL" 1 1 Ones 0 "text" "نص" "a text's date" "التاريخ المكتوب نصا"
    TimeValue "TIMEVALUE" "TEMPSVAL" 1 1 Ones 0 "text" "نص" "a text's time" "الوقت المكتوب نصا"
    EDate "EDATE" "MOIS.DECALER" 2 2 Ones 0 "date;months" "تاريخ;أشهر" "a date some months on" "تاريخ بعد أشهر"
    EoMonth "EOMONTH" "FIN.MOIS" 2 2 Ones 0 "date;months" "تاريخ;أشهر" "the end of a month" "آخر يوم في الشهر"
    Days "DAYS" "JOURS" 2 2 Ones 1 "end;start" "النهاية;البداية" "days between two dates" "الأيام بين تاريخين"
    DateDif "DATEDIF" "DATEDIF" 3 3 Ones 0 "start;end;unit" "البداية;النهاية;الوحدة" "years, months or days between" "السنوات أو الأشهر أو الأيام بينهما"
    IsBlank "ISBLANK" "ESTVIDE" 1 1 Ones 0 "cell" "خلية" "whether it is empty" "هل هي فارغة"
    IsNumber "ISNUMBER" "ESTNUM" 1 1 Ones 0 "value" "قيمة" "whether it is a number" "هل هي رقم"
    IsText "ISTEXT" "ESTTEXTE" 1 1 Ones 0 "value" "قيمة" "whether it is text" "هل هي نص"
    IsNonText "ISNONTEXT" "ESTNONTEXTE" 1 1 Ones 0 "value" "قيمة" "whether it is not text" "هل هي غير نص"
    IsLogical "ISLOGICAL" "ESTLOGIQUE" 1 1 Ones 0 "value" "قيمة" "whether it is true or false" "هل هي صحيح أو خطأ"
    IsError "ISERROR" "ESTERREUR" 1 1 Ones 0 "value" "قيمة" "whether it is an error" "هل هي خطأ"
    IsErr "ISERR" "ESTERR" 1 1 Ones 0 "value" "قيمة" "an error other than #N/A" "هل هي خطأ غير #N/A"
    IsNa "ISNA" "ESTNA" 1 1 Ones 0 "value" "قيمة" "whether it is #N/A" "هل هي #N/A"
    IsEven "ISEVEN" "EST.PAIR" 1 1 Ones 0 "number" "رقم" "whether it is even" "هل هو زوجي"
    IsOdd "ISODD" "EST.IMPAIR" 1 1 Ones 0 "number" "رقم" "whether it is odd" "هل هو فردي"
    Na "NA" "NA" 0 0 Ones 0 "" "" "the error #N/A" "الخطأ #N/A"
    XLookup "XLOOKUP" "RECHERCHEX" 3 6 Areas 1 "value;cells;answers;if not found;how;order" "قيمة;خلايا;أجوبة;إن لم توجد;كيف;الترتيب" "finds a value and gives what is beside it" "يبحث عن قيمة ويعطي ما يقابلها"
    XMatch "XMATCH" "EQUIVX" 2 4 Areas 1 "value;cells;how;order" "قيمة;خلايا;كيف;الترتيب" "a value's place, exactly" "مكان قيمة بالضبط"
    Lookup "LOOKUP" "RECHERCHE" 2 3 Areas 0 "value;cells;answers" "قيمة;خلايا;أجوبة" "finds in a list that goes up" "يبحث في قائمة تصاعدية"
    Offset "OFFSET" "DECALER" 3 5 Areas 0 "cell;down;across;rows;columns" "خلية;صفوف للأسفل;أعمدة جانبا;الصفوف;الأعمدة" "cells some way from others" "خلايا على بعد معيّن من خلية"
    Indirect "INDIRECT" "INDIRECT" 1 2 Areas 0 "text;as A1" "نص;بصيغة A1" "the cells a text names" "الخلايا التي يسمّيها نص"
    Address "ADDRESS" "ADRESSE" 2 5 Ones 0 "row;column;kind;as A1;sheet" "صف;عمود;النوع;بصيغة A1;ورقة" "a cell's name as text" "اسم خلية في صورة نص"
    Ifs "IFS" "SI.CONDITIONS" 2 254 Itself 1 "condition;value;…" "شرط;قيمة;…" "the value of the first condition met" "قيمة أول شرط يتحقق"
    Switch "SWITCH" "SI.MULTIPLE" 3 254 Itself 1 "value;case;result;…" "قيمة;حالة;نتيجة;…" "a result for each case" "نتيجة لكل حالة"
    NetworkDays "NETWORKDAYS" "NB.JOURS.OUVRES" 2 3 Areas 0 "start;end;holidays" "البداية;النهاية;العطل" "working days, Saturday and Sunday free" "أيام العمل، والعطلة السبت والأحد"
    NetworkDaysIntl "NETWORKDAYS.INTL" "NB.JOURS.OUVRES.INTL" 2 4 Areas 0 "start;end;weekend;holidays" "البداية;النهاية;عطلة الأسبوع;العطل" "working days; weekend 7: Friday and Saturday" "أيام العمل، والرقم 7 للجمعة والسبت"
    WorkDay "WORKDAY" "SERIE.JOUR.OUVRE" 2 3 Areas 0 "start;days;holidays" "البداية;الأيام;العطل" "a date some working days on" "تاريخ بعد أيام عمل"
    WorkDayIntl "WORKDAY.INTL" "SERIE.JOUR.OUVRE.INTL" 2 4 Areas 0 "start;days;weekend;holidays" "البداية;الأيام;عطلة الأسبوع;العطل" "the same; weekend 7: Friday and Saturday" "مثلها، والرقم 7 للجمعة والسبت"
    WeekNum "WEEKNUM" "NO.SEMAINE" 1 2 Ones 0 "date;how" "تاريخ;كيف" "the week of the year" "رقم الأسبوع في السنة"
    IsoWeekNum "ISOWEEKNUM" "NO.SEMAINE.ISO" 1 1 Ones 1 "date" "تاريخ" "the week, as ISO counts" "رقم الأسبوع حسب ISO"
    YearFrac "YEARFRAC" "FRACTION.ANNEE" 2 3 Ones 0 "start;end;how" "البداية;النهاية;كيف" "years between, with their part" "السنوات بينهما مع الكسر"
    Days360 "DAYS360" "JOURS360" 2 3 Ones 0 "start;end;European" "البداية;النهاية;أوروبي" "days between, months of 30" "الأيام بينهما، والشهر 30 يوما"
    Pmt "PMT" "VPM" 3 5 Ones 0 "rate;times;loan;left;at start" "النسبة;عدد الأقساط;القرض;الباقي;في البداية" "what a loan costs each time" "قسط القرض"
    IPmt "IPMT" "INTPER" 4 6 Ones 0 "rate;which;times;loan;left;at start" "النسبة;القسط;عددها;القرض;الباقي;في البداية" "the interest in one payment" "فائدة قسط معيّن"
    PPmt "PPMT" "PRINCPER" 4 6 Ones 0 "rate;which;times;loan;left;at start" "النسبة;القسط;عددها;القرض;الباقي;في البداية" "the loan paid back in one payment" "أصل الدين في قسط معيّن"
    CumIPmt "CUMIPMT" "CUMUL.INTER" 6 6 Ones 0 "rate;times;loan;from;to;at start" "النسبة;عدد الأقساط;القرض;من;إلى;في البداية" "interest over several payments" "مجموع الفائدة في عدة أقساط"
    CumPrinc "CUMPRINC" "CUMUL.PRINCPER" 6 6 Ones 0 "rate;times;loan;from;to;at start" "النسبة;عدد الأقساط;القرض;من;إلى;في البداية" "loan paid back over several payments" "مجموع أصل الدين في عدة أقساط"
    Pv "PV" "VA" 3 5 Ones 0 "rate;times;payment;left;at start" "النسبة;عدد الأقساط;القسط;الباقي;في البداية" "what payments are worth now" "القيمة الحالية لأقساط"
    Fv "FV" "VC" 3 5 Ones 0 "rate;times;payment;now;at start" "النسبة;عدد الأقساط;القسط;الآن;في البداية" "what savings come to" "ما يبلغه الادخار"
    NPer "NPER" "NPM" 3 5 Ones 0 "rate;payment;loan;left;at start" "النسبة;القسط;القرض;الباقي;في البداية" "how many payments" "عدد الأقساط"
    Rate "RATE" "TAUX" 3 6 Ones 0 "times;payment;loan;left;at start;guess" "عدد الأقساط;القسط;القرض;الباقي;في البداية;تخمين" "the rate of a loan" "نسبة الفائدة"
    Npv "NPV" "VAN" 2 255 Areas 0 "rate;numbers…" "النسبة;أرقام…" "what later amounts are worth now" "صافي القيمة الحالية"
    Irr "IRR" "TRI" 1 2 Areas 0 "numbers;guess" "أرقام;تخمين" "the rate a project earns" "معدل العائد الداخلي"
    Sln "SLN" "AMORLIN" 3 3 Ones 0 "cost;left;years" "الكلفة;الباقي;السنوات" "equal depreciation" "اهتلاك ثابت"
    Subtotal "SUBTOTAL" "SOUS.TOTAL" 2 255 Areas 0 "what;cells…" "العملية;خلايا…" "a total without the totals in it" "مجموع فرعي لا يحسب المجاميع داخله"
    MaxIfs "MAXIFS" "MAX.SI" 3 255 Areas 1 "numbers;cells;condition;…" "أرقام;خلايا;شرط;…" "the largest that meets conditions" "أكبر رقم يحقق شروطا"
    MinIfs "MINIFS" "MIN.SI" 3 255 Areas 1 "numbers;cells;condition;…" "أرقام;خلايا;شرط;…" "the smallest that meets conditions" "أصغر رقم يحقق شروطا"
    AverageA "AVERAGEA" "AVERAGEA" 1 255 Areas 0 "cells…" "خلايا…" "the average, a text as 0" "المتوسط، والنص يساوي 0"
    Percentile "PERCENTILE" "CENTILE" 2 2 Areas 0 "numbers;part" "أرقام;نسبة" "the number a part are below" "الرقم الذي تقع تحته نسبة"
    Quartile "QUARTILE" "QUARTILE" 2 2 Areas 0 "numbers;quarter" "أرقام;الربع" "the number at a quarter" "الرقم عند ربع القائمة"
    GeoMean "GEOMEAN" "MOYENNE.GEOMETRIQUE" 1 255 Areas 0 "numbers…" "أرقام…" "the geometric mean" "المتوسط الهندسي"
    Correl "CORREL" "COEFFICIENT.CORRELATION" 2 2 Areas 0 "numbers;numbers" "أرقام;أرقام" "how two lists go together" "معامل الارتباط"
    Slope "SLOPE" "PENTE" 2 2 Areas 0 "y;x" "y;x" "the slope of the line through points" "ميل المستقيم"
    Intercept "INTERCEPT" "ORDONNEE.ORIGINE" 2 2 Areas 0 "y;x" "y;x" "where that line starts" "نقطة بداية المستقيم"
    Fact "FACT" "FACT" 1 1 Ones 0 "number" "رقم" "1×2×3… up to a number" "مضروب عدد"
    Combin "COMBIN" "COMBIN" 2 2 Ones 0 "of;chosen" "من;المختار" "how many ways to choose" "عدد طرق الاختيار"
    Gcd "GCD" "PGCD" 1 255 Areas 0 "numbers…" "أرقام…" "the greatest common divisor" "القاسم المشترك الأكبر"
    Lcm "LCM" "PPCM" 1 255 Areas 0 "numbers…" "أرقام…" "the least common multiple" "المضاعف المشترك الأصغر"
    CeilingMath "CEILING.MATH" "PLAFOND.MATH" 1 3 Ones 1 "number;step;away from 0" "رقم;مضاعف;بعيدا عن 0" "up to a multiple" "إلى المضاعف الأعلى"
    FloorMath "FLOOR.MATH" "PLANCHER.MATH" 1 3 Ones 1 "number;step;towards 0" "رقم;مضاعف;نحو 0" "down to a multiple" "إلى المضاعف الأدنى"
    Clean "CLEAN" "EPURAGE" 1 1 Ones 0 "text" "نص" "takes out what cannot be seen" "يحذف الحروف التي لا تُرى"
    UniChar "UNICHAR" "UNICAR" 1 1 Ones 1 "number" "رقم" "the letter of a Unicode number" "الحرف حسب رقم يونيكود"
    Unicode "UNICODE" "UNICODE" 1 1 Ones 1 "text" "نص" "the Unicode number of a letter" "رقم الحرف في يونيكود"
    Fixed "FIXED" "CTXT" 1 3 Ones 0 "number;digits;no spaces" "رقم;أرقام بعد الفاصلة;دون فواصل" "a number as text, rounded" "رقم مقرّب في صورة نص"
    NumberValue "NUMBERVALUE" "VALEURNOMBRE" 1 3 Ones 1 "text;point;between" "نص;الفاصلة;بين الآلاف" "a number written another way" "رقم مكتوب بصيغة أخرى"
    Hyperlink "HYPERLINK" "LIEN_HYPERTEXTE" 1 2 Ones 0 "address;text" "عنوان;نص" "shows a text; it does not open" "يظهر النص، ولا يُفتح العنوان"
    Type "TYPE" "TYPE" 1 1 Areas 0 "value" "قيمة" "1 number, 2 text, 4 true or false, 16 error" "1 رقم، 2 نص، 4 صحيح أو خطأ، 16 خطأ"
    IsFormula "ISFORMULA" "ESTFORMULE" 1 1 Areas 1 "cell" "خلية" "whether it has a formula" "هل فيها معادلة"
}

impl F {
    pub fn info(self) -> &'static Func {
        &ALL[self as usize]
    }

    /// It can come to something else although nothing it needs changed.
    pub fn restless(self) -> bool {
        matches!(
            self,
            F::Rand
                | F::RandBetween
                | F::Today
                | F::Now
                // Which cells these need shows only when they are worked out.
                | F::Offset
                | F::Indirect
                | F::Subtotal
        )
    }
}

/// Without accents, in capitals: `Médiane` is `MEDIANE`.
fn plain(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'é' | 'è' | 'ê' | 'É' | 'È' | 'Ê' => 'E',
            'à' | 'À' => 'A',
            c => c.to_ascii_uppercase(),
        })
        .collect()
}

/// The function called `name`, in English or in French.
pub fn find(name: &str) -> Option<&'static Func> {
    if name.len() > 32 {
        return None;
    }
    let name = plain(name);
    let same = |f: &&Func| f.en == name;
    // The names given later to the same functions.
    let now = match name.as_str() {
        "STDEV.S" | "ECARTYPE.STANDARD" => "STDEV",
        "STDEV.P" | "ECARTYPE.PEARSON" => "STDEVP",
        "VAR.S" => "VAR",
        "VAR.P" => "VARP",
        "RANK.EQ" | "EQUATION.RANG" => "RANK",
        "MODE.SNGL" | "MODE.SIMPLE" => "MODE",
        "PERCENTILE.INC" | "CENTILE.INCLURE" => "PERCENTILE",
        "QUARTILE.INC" | "QUARTILE.INCLURE" => "QUARTILE",
        "MAX.SI.ENS" => "MAXIFS",
        "MIN.SI.ENS" => "MINIFS",
        n => n,
    };
    let en = ALL.iter().find(|f| f.en == now);
    en.or_else(|| ALL.iter().find(same))
        .or_else(|| ALL.iter().find(|f| f.fr == name))
}

/// The functions whose name starts with `start`, for completing it, those
/// used most first.
pub fn starting(start: &str, french: bool) -> Vec<&'static Func> {
    let start = plain(start);
    let mut v: Vec<&Func> = ALL
        .iter()
        .filter(|f| !start.is_empty() && (f.en.starts_with(&start) || f.fr.starts_with(&start)))
        .collect();
    let name = |f: &Func| if french { f.fr } else { f.en };
    // The whole name first, then those in the language shown.
    v.sort_by_key(|f| (name(f) != start, !name(f).starts_with(&start)));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_function_is_found_by_both_names() {
        for (i, f) in ALL.iter().enumerate() {
            assert_eq!(f.id as usize, i);
            assert_eq!(find(f.en).unwrap().id, f.id, "{}", f.en);
            assert_eq!(find(&f.fr.to_lowercase()).unwrap().id, f.id, "{}", f.fr);
            let args = f.args.0.split(';').filter(|a| !a.is_empty()).count();
            assert_eq!(args, f.args.1.split(';').filter(|a| !a.is_empty()).count());
            assert!(
                f.most == 255 || f.most == 254 || args == f.most as usize,
                "{}",
                f.en
            );
        }
        assert_eq!(find("Médiane").unwrap().id, F::Median);
        assert!(find("SUMM").is_none());
        let s = starting("su", false);
        assert_eq!(s[0].id, F::Sum);
        assert!(s.iter().any(|f| f.id == F::SumProduct));
        assert_eq!(starting("som", true)[0].id, F::Sum);
    }
}
