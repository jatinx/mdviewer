//! Font handling: applying the user's chosen fonts to egui, and listing the
//! system fonts (done on a background thread, only when Settings is opened).

use crate::config::FontChoice;
use egui::{FontData, FontDefinitions, FontFamily};
use std::sync::{Arc, Mutex};

#[derive(Default, Clone)]
pub struct SystemFonts {
    /// Every family that has a regular (or at least some) face.
    pub all: Vec<FontChoice>,
    /// Subset flagged as monospaced.
    pub mono: Vec<FontChoice>,
}

/// Shared slot filled by the background scan.
pub type FontScan = Arc<Mutex<Option<SystemFonts>>>;

pub fn start_scan(ctx: &egui::Context) -> FontScan {
    let slot: FontScan = Arc::new(Mutex::new(None));
    let out = slot.clone();
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name("font-scan".into())
        .spawn(move || {
            let fonts = scan_system_fonts();
            *out.lock().unwrap() = Some(fonts);
            ctx.request_repaint();
        })
        .ok();
    slot
}

fn scan_system_fonts() -> SystemFonts {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();

    let mut families: Vec<String> = db
        .faces()
        .filter_map(|f| f.families.first().map(|(name, _)| name.clone()))
        .collect();
    families.sort_by_key(|s| s.to_lowercase());
    families.dedup();

    let mut out = SystemFonts::default();
    for family in families {
        let query = fontdb::Query {
            families: &[fontdb::Family::Name(&family)],
            weight: fontdb::Weight::NORMAL,
            stretch: fontdb::Stretch::Normal,
            style: fontdb::Style::Normal,
        };
        let Some(id) = db.query(&query) else { continue };
        let Some(face) = db.face(id) else { continue };
        let path = match &face.source {
            fontdb::Source::File(p) => p.clone(),
            fontdb::Source::SharedFile(p, _) => p.clone(),
            fontdb::Source::Binary(_) => continue,
        };
        let choice = FontChoice { family: family.clone(), path, index: face.index };
        if face.monospaced {
            out.mono.push(choice.clone());
        }
        out.all.push(choice);
    }
    out
}

/// Build egui font definitions: default egui fonts, with the user's choices
/// inserted as the primary font of each family (defaults remain as fallback
/// for glyphs/emoji the chosen font lacks).
pub fn apply(ctx: &egui::Context, body: Option<&FontChoice>, mono: Option<&FontChoice>) -> Vec<String> {
    let mut defs = FontDefinitions::default();
    let mut errors = Vec::new();
    for (choice, key, family) in [
        (body, "user-body", FontFamily::Proportional),
        (mono, "user-mono", FontFamily::Monospace),
    ] {
        let Some(choice) = choice else { continue };
        match std::fs::read(&choice.path) {
            Ok(bytes) if is_loadable(&bytes, choice.index) => {
                let mut data = FontData::from_owned(bytes);
                data.index = choice.index;
                defs.font_data.insert(key.to_owned(), Arc::new(data));
                defs.families.entry(family).or_default().insert(0, key.to_owned());
            }
            Ok(_) => errors.push(format!("Font '{}' could not be parsed", choice.family)),
            Err(e) => errors.push(format!("Font '{}' not readable: {e}", choice.family)),
        }
    }
    ctx.set_fonts(defs);
    errors
}

/// Cheap sanity check so a bad font file doesn't take down the app.
fn is_loadable(bytes: &[u8], index: u32) -> bool {
    let mut db = fontdb::Database::new();
    db.load_font_data(bytes.to_vec());
    db.faces().any(|f| f.index == index)
}

#[cfg(test)]
mod tests {
    use egui::{FontFamily, FontId};

    /// Icons egui_commonmark draws on code blocks (copy / copied) must be in
    /// the bundled fonts, so they render on every OS regardless of the user's
    /// chosen font (which is only inserted in front of these fallbacks).
    #[test]
    fn code_block_icons_have_glyphs() {
        let ctx = egui::Context::default();
        let _ = ctx.run_ui(Default::default(), |_| {});
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            let font = FontId::new(14.0, family.clone());
            for icon in ['🗐', '✔'] {
                assert!(
                    ctx.fonts_mut(|f| f.has_glyph(&font, icon)),
                    "{icon:?} missing from bundled {family:?} fonts"
                );
            }
        }
    }
}
