//! Pictures and icons built into the app.

use std::borrow::Cow;
use std::sync::{Arc, LazyLock};

use gpui_kit::assets::IconNamed;
use gpui_kit::prelude::*;
use gpui_kit::{AssetSource, Image, ImageFormat, Img, Pixels, Result, SharedString, img, px};

macro_rules! glyphs {
    ($($name:ident = $file:literal),* $(,)?) => {
        /// The icons drawn for Kitban, from `assets/glyph`.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Glyph {
            $($name),*
        }

        impl IconNamed for Glyph {
            fn path(self) -> SharedString {
                match self {
                    $(Self::$name => concat!("glyph/", $file).into()),*
                }
            }
        }

        impl Glyph {
            #[cfg(test)]
            const ALL: &[Self] = &[$(Self::$name),*];

            fn load(path: &str) -> Option<&'static [u8]> {
                match path {
                    $(concat!("glyph/", $file) => {
                        Some(include_bytes!(concat!("../../../assets/glyph/", $file)))
                    })*
                    _ => None,
                }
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
    Columns = "columns.svg",
    Issue = "issue.svg",
    PullRequest = "pull-request.svg",
    Draft = "draft.svg",
);

/// The library's own icons, and those drawn for Kitban.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match Glyph::load(path) {
            Some(glyph) => Ok(Some(Cow::Borrowed(glyph))),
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
        let mut seen = HashSet::new();
        for glyph in Glyph::ALL {
            let drawing = Assets.load(&glyph.path()).unwrap().expect("a file");
            renderer.parse_svg(&drawing).expect("a readable SVG");
            assert!(seen.insert(drawing), "{glyph:?} looks like another glyph");
        }
    }
}
