//! Pictures and icons built into the app.

use std::borrow::Cow;
use std::sync::{Arc, LazyLock};

use gpui_kit::assets::IconNamed;
use gpui_kit::prelude::*;
use gpui_kit::{AssetSource, Image, ImageFormat, Img, Pixels, Result, SharedString, img, px};

use crate::icons::IconSet;

/// A glyph as one icon set draws it.
#[derive(Clone, Copy)]
pub struct Drawing {
    pub set: IconSet,
    pub glyph: Glyph,
}

macro_rules! glyphs {
    ($($name:ident = $file:literal),* $(,)?) => {
        /// What the icons drawn for Kitban stand for. Each set in `assets/glyph`
        /// has a drawing of every one.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Glyph {
            $($name),*
        }

        impl Glyph {
            #[cfg(test)]
            const ALL: &[Self] = &[$(Self::$name),*];
        }

        impl IconNamed for Drawing {
            fn path(self) -> SharedString {
                match (self.set, self.glyph) {
                    $(
                        (IconSet::Cat, Glyph::$name) => concat!("glyph/cat/", $file),
                        (IconSet::Solid, Glyph::$name) => concat!("glyph/solid/", $file),
                        (IconSet::Color, Glyph::$name) => concat!("glyph/color/", $file),
                    )*
                }
                .into()
            }
        }

        impl Drawing {
            fn load(path: &str) -> Option<&'static [u8]> {
                Some(match path {
                    $(
                        concat!("glyph/cat/", $file) => {
                            include_bytes!(concat!("../../../assets/glyph/cat/", $file))
                        }
                        concat!("glyph/solid/", $file) => {
                            include_bytes!(concat!("../../../assets/glyph/solid/", $file))
                        }
                        concat!("glyph/color/", $file) => {
                            include_bytes!(concat!("../../../assets/glyph/color/", $file))
                        }
                    )*
                    _ => return None,
                })
            }
        }
    };
}

glyphs!(
    Waiting = "waiting.svg",
    Ready = "ready.svg",
    Started = "started.svg",
    Review = "review.svg",
    Done = "done.svg",
    Board = "board.svg",
    Timeline = "timeline.svg",
    Choose = "choose.svg",
    Settings = "settings.svg",
    Issue = "issue.svg",
    PullRequest = "pull-request.svg",
    Draft = "draft.svg",
);

/// The library's own icons, and those drawn for Kitban.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match Drawing::load(path) {
            Some(drawing) => Ok(Some(Cow::Borrowed(drawing))),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}

type Picture = LazyLock<Arc<Image>>;

fn picture(format: ImageFormat, bytes: &[u8]) -> Arc<Image> {
    Arc::new(Image::from_bytes(format, bytes.into()))
}

/// The company's mark, for the title bar.
pub fn company_mark() -> Img {
    static MARK: Picture = LazyLock::new(|| {
        picture(
            ImageFormat::Png,
            include_bytes!("../../../assets/brand/abyssinian.png"),
        )
    });
    img(MARK.clone()).flex_none().w(px(22.)).h(px(24.))
}

/// Kitban's cat. It is black on a dark theme: a white one this large is harsh.
/// A light theme takes the white cat of the app icon.
pub fn cat(size: Pixels) -> Img {
    static CAT: Picture = LazyLock::new(|| {
        picture(
            ImageFormat::Svg,
            include_bytes!("../../../assets/brand/cat-black.svg"),
        )
    });
    img(CAT.clone()).flex_none().size(size)
}

/// The cat for when there is nothing to show.
pub fn sleeping_cat() -> Img {
    static CAT: Picture = LazyLock::new(|| {
        picture(
            ImageFormat::Svg,
            include_bytes!("../../../assets/brand/cat-black-asleep.svg"),
        )
    });
    img(CAT.clone()).flex_none().size(px(88.))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use gpui_kit::SvgRenderer;

    use super::*;

    #[test]
    fn every_glyph_is_a_drawing_of_its_own() {
        let renderer = SvgRenderer::new(Arc::new(Assets));
        for set in IconSet::ALL {
            let mut seen = HashSet::new();
            for &glyph in Glyph::ALL {
                let path = Drawing { set, glyph }.path();
                let drawing = Assets.load(&path).unwrap().expect("a file");
                renderer.parse_svg(&drawing).expect("a readable SVG");
                assert!(seen.insert(drawing), "{path} looks like another glyph");
            }
        }
    }
}
