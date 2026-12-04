use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

static ENGLISH: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Language {
    English,
    #[default]
    #[serde(other)]
    ChineseSimplified,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::ChineseSimplified, Self::English];

    pub fn label(self) -> &'static str {
        match self {
            Self::ChineseSimplified => "简体中文",
            Self::English => "English",
        }
    }

    pub fn install(self) {
        ENGLISH.store(self == Self::English, Ordering::Relaxed);
    }
}

pub(super) fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

macro_rules! tr {
    ($chinese:literal, $english:literal) => {{
        if $crate::locale::english() {
            $english
        } else {
            $chinese
        }
    }};
}

macro_rules! tr_format {
    ($chinese:literal, $english:literal $($args:tt)*) => {{
        if $crate::locale::english() {
            format!($english $($args)*)
        } else {
            format!($chinese $($args)*)
        }
    }};
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Localized {
    chinese: &'static str,
    english: &'static str,
}

impl Localized {
    pub const fn new(chinese: &'static str, english: &'static str) -> Self {
        Self { chinese, english }
    }

    pub fn text(self) -> &'static str {
        self.in_language(if english() {
            Language::English
        } else {
            Language::ChineseSimplified
        })
    }

    pub fn in_language(self, language: Language) -> &'static str {
        match language {
            Language::ChineseSimplified => self.chinese,
            Language::English => self.english,
        }
    }
}
