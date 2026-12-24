//! The icon sets people can pick from, and how each one is drawn.

use gpui_kit::assets::IconNamed as _;
use gpui_kit::component::Icon;
use gpui_kit::prelude::*;
use gpui_kit::{App, Div, Global, Rgba, TestSupportExt as _, Window, div, px};
use kitban_core::ItemKind;
use serde::{Deserialize, Serialize};

use crate::assets::{Drawing, Glyph};
use crate::card_parts::Phase;
use crate::theme;

/// The look of every status, card type and sidebar icon. The app has one at a
/// time, kept as a global.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IconSet {
    Solid,
    Color,
    /// Also what a set this version does not know turns into, so that the rest
    /// of the settings still load.
    #[default]
    #[serde(other)]
    Cat,
}

impl Global for IconSet {}

impl IconSet {
    /// In the order offered.
    pub const ALL: [Self; 3] = [Self::Cat, Self::Solid, Self::Color];

    pub fn current(cx: &App) -> Self {
        cx.try_global().copied().unwrap_or_default()
    }

    /// Changes every icon on screen.
    pub fn apply(self, cx: &mut App) {
        cx.set_global(self);
        cx.refresh_windows();
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Cat => "Cat",
            Self::Solid => "Solid",
            Self::Color => "Color",
        }
    }
}

/// How an icon is drawn.
struct Look {
    glyph: Glyph,
    size: f32,
    /// The surrounding text color if `None`.
    ink: Option<Rgba>,
    /// A rounded square behind a smaller drawing.
    tile: Option<Rgba>,
}

impl Look {
    fn draw(self, set: IconSet) -> impl IntoElement + use<> {
        let Self {
            glyph,
            size,
            ink,
            tile,
        } = self;
        let drawing = Drawing { set, glyph };
        let drawn = if tile.is_some() { size * 0.66 } else { size };
        div()
            .id(drawing.path())
            .test_support()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(size))
            .when_some(tile, |this, tile| this.bg(tile).rounded(px(size * 0.3)))
            .child(
                Icon::new(drawing)
                    .size(px(drawn))
                    .flex_none()
                    .when_some(ink, |icon, ink| icon.text_color(ink)),
            )
    }
}

fn status_look(set: IconSet, phase: Phase) -> Look {
    let glyph = match phase {
        Phase::Waiting => Glyph::Waiting,
        Phase::Ready => Glyph::Ready,
        Phase::Started => Glyph::Started,
        Phase::Review => Glyph::Review,
        Phase::Done => Glyph::Done,
    };
    let plain = match phase {
        Phase::Waiting | Phase::Ready => theme::TEXT_MUTED,
        Phase::Started | Phase::Review => theme::TEAL_BRIGHT,
        Phase::Done => theme::FAINT,
    };
    let (size, ink, tile) = match set {
        IconSet::Cat => (18., plain, None),
        IconSet::Solid => (16., plain, None),
        IconSet::Color => {
            let ink = match phase {
                Phase::Waiting | Phase::Done => theme::TEXT_MUTED,
                Phase::Ready => theme::BLUE,
                Phase::Started => theme::TEAL_BRIGHT,
                Phase::Review => theme::PURPLE,
            };
            (20., ink, Some(Rgba { a: 0.2, ..ink }))
        }
    };
    Look {
        glyph,
        size,
        ink: Some(ink),
        tile,
    }
}

fn kind_look(kind: ItemKind) -> Look {
    let glyph = match kind {
        ItemKind::Draft => Glyph::Draft,
        ItemKind::Issue => Glyph::Issue,
        ItemKind::PullRequest => Glyph::PullRequest,
    };
    Look {
        glyph,
        size: 16.,
        ink: Some(theme::TEXT_MUTED),
        tile: None,
    }
}

fn nav_look(set: IconSet, glyph: Glyph, selected: bool) -> Look {
    let (size, ink, tile) = match set {
        IconSet::Cat | IconSet::Solid => (20., None, None),
        IconSet::Color if selected => (24., Some(theme::BACKGROUND), Some(theme::TEAL)),
        IconSet::Color => (24., Some(theme::TEXT_SOFT), Some(theme::LINE)),
    };
    Look {
        glyph,
        size,
        ink,
        tile,
    }
}

/// Centers an icon in the room the largest one needs, so that nothing beside it
/// moves when the set changes.
fn slot(icon: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(24.))
        .child(icon)
}

/// How far along a status is. As cats: one that sleeps, waits, works, looks
/// closely, then leaves a paw print.
#[derive(IntoElement)]
pub struct StatusIcon(pub Phase);

impl RenderOnce for StatusIcon {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let set = IconSet::current(cx);
        status_look(set, self.0).draw(set)
    }
}

/// Whether a card is a draft, an issue or a pull request.
#[derive(IntoElement)]
pub struct KindIcon(pub ItemKind);

impl RenderOnce for KindIcon {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        kind_look(self.0).draw(IconSet::current(cx))
    }
}

/// An entry in the sidebar.
#[derive(IntoElement)]
pub struct NavIcon {
    pub glyph: Glyph,
    pub selected: bool,
}

impl RenderOnce for NavIcon {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let set = IconSet::current(cx);
        slot(nav_look(set, self.glyph, self.selected).draw(set))
    }
}

/// What a set looks like, whichever one is in use.
pub fn preview(set: IconSet) -> impl IntoElement + use<> {
    let statuses = Phase::ALL.map(|phase| status_look(set, phase).draw(set));
    let screens =
        [Glyph::Board, Glyph::Timeline].map(|glyph| nav_look(set, glyph, false).draw(set));
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(10.))
        .text_color(theme::TEXT_SOFT)
        .children(statuses.map(slot))
        .children(screens.map(slot))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{contrast, over};

    const KINDS: [ItemKind; 3] = [ItemKind::Draft, ItemKind::Issue, ItemKind::PullRequest];
    const SCREENS: [Glyph; 4] = [
        Glyph::Board,
        Glyph::Timeline,
        Glyph::Choose,
        Glyph::Settings,
    ];

    #[test]
    fn every_status_card_type_and_screen_has_its_own_glyph() {
        for set in IconSet::ALL {
            let looks = (Phase::ALL.map(|phase| status_look(set, phase)).into_iter())
                .chain(KINDS.map(kind_look))
                .chain(SCREENS.map(|glyph| nav_look(set, glyph, false)));
            let glyphs: Vec<_> = looks.map(|look| look.glyph).collect();
            for (n, glyph) in glyphs.iter().enumerate() {
                assert!(!glyphs[..n].contains(glyph), "{glyph:?} is used twice");
            }
        }
    }

    /// Checks an icon against its tile, or against `behind` if it has none.
    fn assert_stands_out(set: IconSet, look: &Look, text: Rgba, behind: Rgba) {
        let behind = look.tile.map_or(behind, |tile| over(tile, behind));
        let contrast = contrast(look.ink.unwrap_or(text), behind);
        assert!(contrast >= 3., "{set:?} {:?}: {contrast}", look.glyph);
    }

    #[test]
    fn every_icon_stands_out_from_what_is_behind_it() {
        let text = theme::TEXT_MUTED;
        for set in IconSet::ALL {
            for behind in [theme::BACKGROUND, theme::CARD, theme::ELEVATED] {
                for phase in Phase::ALL {
                    assert_stands_out(set, &status_look(set, phase), text, behind);
                }
                for kind in KINDS {
                    assert_stands_out(set, &kind_look(kind), text, behind);
                }
                for glyph in SCREENS {
                    assert_stands_out(set, &nav_look(set, glyph, false), text, behind);
                }
            }
            let selected = over(theme::TEAL_TINT, theme::BACKGROUND);
            for glyph in SCREENS {
                let look = nav_look(set, glyph, true);
                assert_stands_out(set, &look, theme::TEAL_BRIGHT, selected);
            }
        }
    }
}
