//! The world import screen (project-owned, PLAN_v4 D5 and §3.5), opened by
//! the select-world screen's "Import..." button. Its own button opens the
//! browser's file dialog, and the world comes in a zip ([`crate::world_zip`]).
//! It is checked block id by block id and item id by item id
//! ([`crate::import`]), stored in `saves/` under an unused name and opened as
//! the select-world screen opens one. A refusal shows
//! [`GuiImportRefused`](super::import_refused::GuiImportRefused) naming the
//! first offending id and its chunk, and nothing is stored.
//!
//! Escape returns to the select-world screen (a vanilla screen's Escape closes
//! every menu).

use super::display_parent;
use super::import_refused::GuiImportRefused;
use crate::app::ScreenKind;
use crate::gui::batch::GuiGl;
use crate::gui::draw;
use crate::gui::menu::create_world::LABEL_COLOR;
use crate::gui::screen::{
    Screen, ScreenBase, ScreenCtx, default_draw_screen, draw_default_background,
};
use crate::gui::widgets::button::GuiButton;
use crate::platform::{self, ImportState, WorldImport};

/// The text's width.
pub const TEXT_WIDTH: i32 = 300;

/// What the screen says.
const ZIP_LINES: [&str; 4] = [
    "Zip the folder of a Beta 1.7.3 save and choose it",
    "here. The zip never leaves this browser.",
    "The world is imported if every block and item in it",
    "exists in Beta 1.7.3.",
];

/// The end of `text` that fits in `width` pixels (`width(s)` measures).
pub fn visible_tail(text: &str, width: i32, w: impl Fn(&str) -> i32) -> &str {
    for (i, _) in text.char_indices() {
        if w(&text[i..]) <= width {
            return &text[i..];
        }
    }
    ""
}

/// The import screen.
pub struct GuiImportWorld {
    base: ScreenBase,
    /// The select-world screen.
    parent: Option<Box<dyn Screen>>,
    /// The import that is under way.
    import: Option<WorldImport>,
    /// The import ran (a second Import does nothing).
    imported: bool,
}

impl GuiImportWorld {
    /// A new import screen over `parent`.
    pub fn new(parent: Option<Box<dyn Screen>>) -> Self {
        GuiImportWorld {
            base: ScreenBase::default(),
            parent,
            import: None,
            imported: false,
        }
    }

    /// Starts the import.
    fn do_import(&mut self, ctx: &mut ScreenCtx) {
        if self.imported {
            return;
        }
        self.import = Some(platform::import_world());
        self.step_import(ctx);
    }

    /// Once the import is over: the world (as `selectWorld`), or the refusal
    /// dialog.
    fn step_import(&mut self, ctx: &mut ScreenCtx) {
        let (src, result) = match self.import.as_mut().map(WorldImport::poll) {
            None | Some(ImportState::Waiting) => return,
            Some(ImportState::Cancelled) => {
                self.import = None;
                return;
            }
            Some(ImportState::Done { src, result }) => (src, result),
        };
        self.import = None;
        match result {
            Ok(name) => {
                self.imported = true;
                bevy::log::info!("imported {src} as saves/{name}");
                // GuiSelectWorld.selectWorld's sequence (Game::open_world:
                // displayGuiScreen(null), a new PlayerControllerSP,
                // startWorld(folder, level name, 0), displayGuiScreen(null)).
                if let Err(e) = ctx.game.open_world(&name, None) {
                    bevy::log::error!("{e}");
                    ctx.game.last_error = Some(e);
                }
                ctx.sync();
            }
            Err(e) => {
                bevy::log::warn!("import of {src}: {e}");
                ctx.display_wrapping_this(move |this| {
                    Box::new(GuiImportRefused::new(Some(this), &e))
                });
            }
        }
    }
}

impl Screen for GuiImportWorld {
    fn base(&self) -> &ScreenBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ScreenBase {
        &mut self.base
    }
    fn kind(&self) -> ScreenKind {
        ScreenKind::Other("GuiImportWorld".into())
    }

    fn update_screen(&mut self, ctx: &mut ScreenCtx) {
        self.step_import(ctx);
    }

    fn init_gui(&mut self, ctx: &mut ScreenCtx) {
        let (w, h) = (self.base.width, self.base.height);
        let c = &mut self.base.control_list;
        c.clear();
        c.push(GuiButton::new(
            0,
            w / 2 - 100,
            h / 4 + 96 + 12,
            "Choose a zip...",
        ));
        c.push(GuiButton::new(
            1,
            w / 2 - 100,
            h / 4 + 120 + 12,
            ctx.lang.translate_key("gui.cancel"),
        ));
    }

    fn action_performed(&mut self, ctx: &mut ScreenCtx, button: usize) {
        let b = &self.base.control_list[button];
        if !b.enabled {
            return;
        }
        match b.id {
            0 => self.do_import(ctx),
            1 => display_parent(ctx, &mut self.parent),
            _ => {}
        }
    }

    fn key_typed(&mut self, ctx: &mut ScreenCtx, ch: char, key: i32) {
        if ch == '\r' {
            self.action_performed(ctx, 0);
        } else if key == crate::keys::KEY_ESCAPE {
            display_parent(ctx, &mut self.parent);
        }
    }

    fn draw_screen(&mut self, ctx: &mut ScreenCtx, g: &mut GuiGl, mx: i32, my: i32, _p: f32) {
        draw_default_background(&self.base, ctx, g);
        let (w, h) = (self.base.width, self.base.height);
        let f = ctx.font;
        let x = w / 2 - TEXT_WIDTH / 2;
        draw::draw_centered_string(g, f, "Import world", w / 2, h / 4 - 60 + 20, 16777215);
        for (i, line) in ZIP_LINES.iter().enumerate() {
            draw::draw_string(g, f, line, x, 60 + 10 * i as i32, LABEL_COLOR);
        }
        default_draw_screen(&mut self.base, ctx, g, mx, my);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_paths_show_their_end() {
        let w = |s: &str| s.chars().count() as i32 * 6;
        assert_eq!(visible_tail("abc", 30, w), "abc");
        assert_eq!(visible_tail("/very/long/path", 30, w), "/path");
        assert_eq!(visible_tail("", 30, w), "");
        assert_eq!(visible_tail("abcdef", 0, w), "");
    }
}
