//! The two output languages. Texts are written side by side where they are
//! used, so a translation can never go missing.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Lang {
    #[default]
    En,
    Mn,
}

/// The same text in both languages.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Text {
    pub en: String,
    pub mn: String,
}

impl Text {
    pub fn new(en: impl Into<String>, mn: impl Into<String>) -> Text {
        Text { en: en.into(), mn: mn.into() }
    }

    pub fn get(&self, lang: Lang) -> &str {
        match lang {
            Lang::En => &self.en,
            Lang::Mn => &self.mn,
        }
    }
}

impl Lang {
    pub fn parse(s: &str) -> Option<Lang> {
        match s.trim().to_lowercase().as_str() {
            "en" | "english" | "англи" => Some(Lang::En),
            "mn" | "mongolian" | "монгол" => Some(Lang::Mn),
            _ => None,
        }
    }

    pub fn pick<'a>(self, en: &'a str, mn: &'a str) -> &'a str {
        match self {
            Lang::En => en,
            Lang::Mn => mn,
        }
    }

    /// "1 hour", "2 hours"; Mongolian nouns do not change after a number.
    pub fn hours(self, n: usize) -> String {
        match self {
            Lang::En if n == 1 => "1 hour".into(),
            Lang::En => format!("{n} hours"),
            Lang::Mn => format!("{n} цаг"),
        }
    }
}

const DAYS_EN: [&str; 7] =
    ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const DAYS_MN: [&str; 7] = ["Даваа", "Мягмар", "Лхагва", "Пүрэв", "Баасан", "Бямба", "Ням"];

pub fn day_name(day: usize, lang: Lang) -> &'static str {
    match lang {
        Lang::En => DAYS_EN[day],
        Lang::Mn => DAYS_MN[day],
    }
}

/// Accepts full and short day names in both languages.
pub fn parse_day(s: &str) -> Option<usize> {
    let s = s.trim().to_lowercase();
    if let Some(d) = ["да", "мя", "лх", "пү", "ба", "бя", "ня"].iter().position(|x| *x == s)
    {
        return Some(d);
    }
    // Keyboards without ү are common, so "пурэв" is understood too.
    let plain = |x: &str| x.to_lowercase().replace('ү', "у");
    (0..7).find(|&d| {
        let en = DAYS_EN[d].to_lowercase();
        s == en || s == en[..3] || plain(&s) == plain(DAYS_MN[d]) || (d == 3 && s == "пу")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_names() {
        for d in 0..7 {
            for l in [Lang::En, Lang::Mn] {
                assert_eq!(parse_day(day_name(d, l)), Some(d));
            }
        }
        assert_eq!(parse_day(" ПҮРЭВ "), Some(3));
        assert_eq!(parse_day("пурэв"), Some(3));
        assert_eq!(parse_day("Fri"), Some(4));
        assert_eq!(parse_day("x"), None);
    }
}
