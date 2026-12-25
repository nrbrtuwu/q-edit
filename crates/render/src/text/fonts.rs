//! The fonts that come with q-edit and the ones installed in Windows.

use fontdb::{Database, ID, Style};
use parking_lot::Mutex;
use rustybuzz::ttf_parser::{self, Tag, name_id};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// Comes with q-edit (SIL Open Font License).
const BUNDLED: &[u8] = include_bytes!("../../../../assets/fonts/Montserrat-SemiBold.ttf");

/// Used for a font that is missing and for letters a font does not have, in this order.
const FALLBACKS: [&str; 13] = [
    "Montserrat SemiBold",
    "Segoe UI Bold",
    "Arial Bold",
    "Segoe UI Symbol",
    "Segoe UI Emoji",
    "Nirmala UI Bold",
    "Leelawadee UI Bold",
    "Microsoft YaHei Bold",
    "Yu Gothic Bold",
    "Malgun Gothic Bold",
    "Ebrima Bold",
    "Gadugi Bold",
    "Segoe UI Historic",
];

/// One entry of the font menu.
#[derive(Clone, Debug, PartialEq)]
pub struct FontInfo {
    /// Full name, e.g. "Segoe UI Bold": what `Text::font` holds.
    pub name: String,
    pub family: String,
    /// 100 (thin) to 900 (black).
    pub weight: u16,
    pub italic: bool,
    /// A few letters the font can draw, in its own script.
    pub sample: String,
}

/// A loaded font file and the numbers that size it.
pub(crate) struct FontData {
    data: Vec<u8>,
    index: u32,
    /// usWinAscent and usWinDescent: old projects (libass) size a font by their sum.
    pub ascent: f32,
    pub descent: f32,
}

impl FontData {
    pub fn face(&self) -> rustybuzz::Face<'_> {
        rustybuzz::Face::from_slice(&self.data, self.index).expect("parsed when loaded")
    }
}

struct Base {
    db: Database,
    names: HashMap<String, ID>,
    list: Vec<FontInfo>,
}

#[derive(Default)]
pub(crate) struct Fonts {
    base: OnceLock<Base>,
    loaded: Mutex<HashMap<ID, Option<Arc<FontData>>>>,
    /// The font found for a letter none of the usual ones has.
    rare: Mutex<HashMap<char, Option<ID>>>,
}

/// Names compare without spaces, case and a trailing "Regular".
fn squash(name: &str) -> String {
    let s: String = name.chars().filter(|c| !matches!(c, ' ' | '-' | '_')).collect::<String>().to_lowercase();
    s.strip_suffix("regular").map(str::to_string).unwrap_or(s)
}

fn sample_of(face: &ttf_parser::Face, name: &str) -> String {
    const SCRIPTS: [&str; 11] = [
        "AaBbCc",
        "أبجد هوز",
        "אבגדה",
        "永字八法",
        "한글",
        "あいうえお",
        "กขคง",
        "अआइई",
        "Αβγδ",
        "Абвг",
        "★☺♪✓",
    ];
    SCRIPTS
        .iter()
        .find(|s| s.chars().filter(|c| *c != ' ').all(|c| face.glyph_index(c).is_some()))
        .map_or_else(|| name.to_string(), |s| s.to_string())
}

fn scan() -> Base {
    let mut db = Database::new();
    db.load_font_data(BUNDLED.to_vec());
    db.load_system_fonts();
    let mut names = HashMap::new();
    let mut families: HashMap<String, (i32, ID)> = HashMap::new();
    let mut list = Vec::new();
    // the bundled font was loaded first, so it wins over an installed copy
    for info in db.faces() {
        let Some(family) = info.families.first().map(|f| f.0.clone()) else { continue };
        if family.starts_with('@') {
            continue;
        }
        let italic = info.style != Style::Normal;
        let read = db.with_face_data(info.id, |data, index| {
            let face = ttf_parser::Face::parse(data, index).ok()?;
            // the English full name, as Windows lists fonts
            let full = face
                .names()
                .into_iter()
                .filter(|n| n.name_id == name_id::FULL_NAME)
                .find(|n| n.language_id == 0x409 || n.language_id == 0)
                .and_then(|n| n.to_string());
            let name = full.unwrap_or_else(|| family.clone());
            let sample = sample_of(&face, &name);
            Some((name, sample))
        });
        let Some(Some((name, sample))) = read else { continue };
        if names.contains_key(&squash(&name)) {
            continue;
        }
        names.insert(squash(&name), info.id);
        // a family name alone means its upright face closest to regular
        let rank = (info.weight.0 as i32 - 400).abs() + if italic { 1000 } else { 0 };
        let best = families.entry(squash(&family)).or_insert((rank, info.id));
        if rank < best.0 {
            *best = (rank, info.id);
        }
        list.push(FontInfo { name, family, weight: info.weight.0, italic, sample });
    }
    for (family, (_, id)) in families {
        names.entry(family).or_insert(id);
    }
    list.sort_by_cached_key(|f| (f.family.to_lowercase(), f.weight, f.italic, f.name.clone()));
    Base { db, names, list }
}

impl Fonts {
    fn base(&self) -> &Base {
        self.base.get_or_init(scan)
    }

    pub fn list(&self) -> &[FontInfo] {
        &self.base().list
    }

    fn load(&self, id: ID) -> Option<Arc<FontData>> {
        if let Some(f) = self.loaded.lock().get(&id) {
            return f.clone();
        }
        let font = self.base().db.with_face_data(id, |data, index| {
            let face = ttf_parser::Face::parse(data, index).ok()?;
            let os2 = face.raw_face().table(Tag::from_bytes(b"OS/2"));
            let word = |at: usize| {
                os2.and_then(|t| t.get(at..at + 2)).map(|b| u16::from_be_bytes([b[0], b[1]]) as f32)
            };
            let (mut ascent, mut descent) = (word(74).unwrap_or(0.0), word(76).unwrap_or(0.0));
            if ascent + descent <= 0.0 {
                (ascent, descent) = (face.ascender() as f32, -face.descender() as f32);
            }
            rustybuzz::Face::from_slice(data, index)?;
            (ascent + descent > 0.0)
                .then(|| Arc::new(FontData { data: data.to_vec(), index, ascent, descent }))
        });
        let font = font.flatten();
        self.loaded.lock().insert(id, font.clone());
        font
    }

    fn named(&self, name: &str) -> Option<Arc<FontData>> {
        self.base().names.get(&squash(name)).and_then(|&id| self.load(id))
    }

    /// The font of that name, or the first fallback.
    pub fn primary(&self, name: &str) -> Arc<FontData> {
        self.named(name)
            .or_else(|| FALLBACKS.iter().find_map(|n| self.named(n)))
            .expect("the bundled font always loads")
    }

    /// A font that has every one of `letters`: emoji from the emoji font first, everything else
    /// from the fallbacks and then from any installed font.
    pub fn covering(&self, letters: &[char], emoji: bool) -> Option<Arc<FontData>> {
        let has = |f: &Arc<FontData>| {
            let face = f.face();
            letters.iter().all(|&c| face.glyph_index(c).is_some())
        };
        let first = emoji.then_some("Segoe UI Emoji");
        if let Some(f) = first.into_iter().chain(FALLBACKS).filter_map(|n| self.named(n)).find(has) {
            return Some(f);
        }
        let &c = letters.first()?;
        let known = self.rare.lock().get(&c).copied();
        let id = known.unwrap_or_else(|| {
            let db = &self.base().db;
            let found = db.faces().map(|f| f.id).find(|&id| {
                db.with_face_data(id, |d, i| {
                    ttf_parser::Face::parse(d, i).is_ok_and(|f| f.glyph_index(c).is_some())
                }) == Some(true)
            });
            self.rare.lock().insert(c, found);
            found
        });
        id.and_then(|id| self.load(id)).filter(has)
    }
}
