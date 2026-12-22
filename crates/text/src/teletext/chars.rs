use super::tables::{G0, G2, NATIONAL, NATIONAL_CODES};

/// Which letters the codes stand for. The numbers are those in tuxtxt2.conf.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Charset {
    #[default]
    Latin,
    Czech,
    English,
    Estonian,
    French,
    German,
    Italian,
    Baltic,
    Polish,
    Spanish,
    Romanian,
    Slovenian,
    Swedish,
    Turkish,
    Serbian,
    Russian,
    Ukrainian,
    Greek,
    Hebrew,
    Arabic,
}

use Charset::*;

impl Charset {
    pub const ALL: [Self; 20] = [
        Latin, Czech, English, Estonian, French, German, Italian, Baltic, Polish, Spanish, Romanian, Slovenian,
        Swedish, Turkish, Serbian, Russian, Ukrainian, Greek, Hebrew, Arabic,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Latin => "Default",
            Czech => "Czech/Slovak",
            English => "English",
            Estonian => "Estonian",
            French => "French",
            German => "German",
            Italian => "Italian",
            Baltic => "Latvian/Lithuanian",
            Polish => "Polish",
            Spanish => "Portuguese/Spanish",
            Romanian => "Romanian",
            Slovenian => "Croatian/Slovenian",
            Swedish => "Swedish/Finnish/Hungarian",
            Turkish => "Turkish",
            Serbian => "Serbian",
            Russian => "Russian/Bulgarian",
            Ukrainian => "Ukrainian",
            Greek => "Greek",
            Hebrew => "Hebrew",
            Arabic => "Arabic",
        }
    }

    /// By the language that the PMT gives, ISO 639.
    pub fn of_language(code: &str) -> Option<Self> {
        Some(match code {
            "cze" | "ces" | "slo" | "slk" => Czech,
            "eng" => English,
            "est" => Estonian,
            "fre" | "fra" | "ltz" => French,
            "ger" | "deu" => German,
            "ita" => Italian,
            "lav" | "lit" => Baltic,
            "pol" => Polish,
            "spa" | "por" => Spanish,
            "rum" | "ron" => Romanian,
            "scc" | "srp" | "scr" | "hrv" | "slv" => Slovenian,
            "swe" | "dan" | "nor" | "fin" | "hun" => Swedish,
            "tur" => Turkish,
            "rus" | "bul" => Russian,
            "ser" | "cro" => Serbian,
            "ukr" => Ukrainian,
            "gre" | "ell" => Greek,
            "heb" => Hebrew,
            "ara" => Arabic,
            _ => return None,
        })
    }

    /// By the three bits in the header of a page, in western Europe.
    pub(super) fn of_header(bits: u8) -> Self {
        [English, German, Swedish, Italian, French, Spanish, Czech, Romanian][usize::from(bits & 7)]
    }

    /// By the designation in the packets 28 and 29, EN 300 706 table 32.
    pub(super) fn of_designation(code: u8) -> Self {
        match code {
            0x08 => Polish,
            0x16 | 0x36 => Turkish,
            0x1d => Slovenian,
            0x20 => Serbian,
            0x22 => Estonian,
            0x23 => Baltic,
            0x24 => Russian,
            0x25 => Ukrainian,
            0x37 => Greek,
            0x47 | 0x57 => Arabic,
            0x55 => Hebrew,
            _ => Self::of_header(code),
        }
    }

    /// A character of the basic set.
    pub fn letter(self, code: u8) -> char {
        let code = code & 0x7f;
        if code < b' ' {
            return ' ';
        }
        let other = match self {
            Serbian => 0,
            Russian => 1,
            Ukrainian => 2,
            Greek => 3,
            Hebrew => 4,
            Arabic => 5,
            _ if code == 0x7f => return '■',
            _ => {
                let national = NATIONAL_CODES.iter().position(|&national| national == code);
                return national.map_or(char::from(code), |at| NATIONAL[self as usize][at]);
            }
        };
        G0[other][usize::from(code - b' ')]
    }

    /// A character of the second set.
    pub(super) fn supplement(self, code: u8) -> char {
        let set = match self {
            Serbian | Russian | Ukrainian => 1,
            Greek => 2,
            Arabic => 3,
            _ => 0,
        };
        usize::from(code & 0x7f).checked_sub(0x20).map_or(' ', |at| G2[set][at])
    }
}

/// Letters with the diacritical marks 1 to 15, each behind the plain one.
const COMPOSED: [&str; 16] = [
    "",
    "AÀEÈIÌNǸOÒUÙWẀYỲaàeèiìnǹoòuùwẁyỳ",
    "AÁCĆEÉGǴIÍKḰLĹMḾNŃOÓPṔRŔSŚUÚWẂYÝZŹaácćeégǵiíkḱlĺmḿnńoópṕrŕsśuúwẃyýzź",
    "AÂCĈEÊGĜHĤIÎJĴOÔSŜUÛWŴYŶaâcĉeêgĝhĥiîjĵoôsŝuûwŵyŷ",
    "AÃIĨNÑOÕUŨaãiĩnñoõuũ",
    "AĀEĒIĪOŌUŪaāeēiīoōuū",
    "AĂEĔGĞIĬOŎUŬaăeĕgğiĭoŏuŭ",
    "CĊEĖGĠIİZŻcċeėgġzż",
    "AÄEËIÏOÖUÜYŸaäeëiïoöuüyÿ",
    "AẠEẸIỊOỌSṢTṬUỤaạeẹiịoọsṣtṭuụ",
    "AÅUŮaåuů",
    "CÇGĢKĶLĻNŅRŖSŞTŢcçgģkķlļnņrŗsştţ",
    "",
    "OŐUŰoőuű",
    "AĄEĘIĮUŲaąeęiįuų",
    "CČDĎEĚGǦLĽNŇRŘSŠTŤZŽcčdďeěgǧlľnňrřsštťzž",
];

/// The letter with the mark as one character, if there is one.
pub(super) fn compose(letter: char, mark: u8) -> Option<char> {
    let mut chars = COMPOSED[usize::from(mark & 15)].chars();
    std::iter::from_fn(|| chars.next().zip(chars.next())).find(|&(plain, _)| plain == letter).map(|(_, with)| with)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters() {
        let text = |set: Charset, codes: &str| codes.bytes().map(|code| set.letter(code)).collect::<String>();
        assert_eq!(text(German, "[\\]{|}~@A1"), "ÄÖÜäöüß§A1");
        assert_eq!(text(English, "#$[\\]^_`"), "£$←½→↑#―");
        // these are wrong in the tables of the old program
        assert_eq!(
            (text(Italian, "|"), text(Estonian, "@"), text(Baltic, "@"), text(Romanian, "^")),
            ("ò".into(), "Š".into(), "Š".into(), "Î".into())
        );
        assert_eq!((text(Russian, "Aa&"), text(Greek, "Aa<")), ("Ааы".into(), "Αα«".into()));
        assert_eq!((Latin.letter(0x7f), Latin.letter(5), Greek.letter(5)), ('■', ' ', ' '));
        assert_eq!((German.supplement(0x38), Greek.supplement(0x21), Latin.supplement(3)), ('÷', 'a', ' '));
        for (at, set) in Charset::ALL.into_iter().enumerate() {
            assert_eq!(set as usize, at);
            assert!((0..=255).all(|code| set.letter(code) != '\0' && set.supplement(code) != '\0'));
        }
    }

    #[test]
    fn choice() {
        assert_eq!((Charset::of_language("deu"), Charset::of_language("")), (Some(German), None));
        assert_eq!([0, 1, 7].map(Charset::of_header), [English, German, Romanian]);
        assert_eq!([0x01, 0x08, 0x09, 0x24].map(Charset::of_designation), [German, Polish, German, Russian]);
    }

    #[test]
    fn marks() {
        assert_eq!(
            [('e', 2), ('S', 15), ('o', 8), ('x', 2), ('a', 0), ('a', 12)].map(|(c, m)| compose(c, m)),
            [Some('é'), Some('Š'), Some('ö'), None, None, None]
        );
        assert!(COMPOSED.iter().all(|pairs| pairs.chars().count() % 2 == 0));
    }
}
