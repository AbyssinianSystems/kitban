//! Pictures and icons built into the app.

use std::borrow::Cow;
use std::sync::{Arc, LazyLock};

use gpui_kit::assets::icon_assets;
use gpui_kit::prelude::*;
use gpui_kit::{AssetSource, Image, ImageFormat, Img, Pixels, Result, SharedString, img, px};

icon_assets!(
    Icons,
    [
        ChartGantt,
        CircleDot,
        GitPullRequest,
        SlidersHorizontal,
        SquareKanban,
    ]
);

const GLYPHS: [(&str, &[u8]); 5] = [
    (
        "glyph/waiting.svg",
        include_bytes!("../../../assets/glyph/waiting.svg"),
    ),
    (
        "glyph/ready.svg",
        include_bytes!("../../../assets/glyph/ready.svg"),
    ),
    (
        "glyph/started.svg",
        include_bytes!("../../../assets/glyph/started.svg"),
    ),
    (
        "glyph/review.svg",
        include_bytes!("../../../assets/glyph/review.svg"),
    ),
    (
        "glyph/done.svg",
        include_bytes!("../../../assets/glyph/done.svg"),
    ),
];

/// The library's own icons, and those only Kitban uses.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, glyph)) = GLYPHS.iter().find(|(name, _)| *name == path) {
            return Ok(Some(Cow::Borrowed(glyph)));
        }
        match Icons.load(path)? {
            Some(icon) => Ok(Some(icon)),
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
