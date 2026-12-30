use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

use gpui_kit::component::Icon;
use gpui_kit::{AssetSource, Image, ImageFormat, IntoElement, Pixels, Result, SharedString, Styled, img};

pub struct TaplineAssets;

impl AssetSource for TaplineAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == "tapline.svg" {
            return Ok(Some(Cow::Borrowed(include_bytes!("../assets/tapline.svg"))));
        }
        gpui_kit::assets::AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::AllAssets.list(path)
    }
}

pub fn app_logo(size: Pixels) -> impl IntoElement {
    static LOGO: OnceLock<Arc<Image>> = OnceLock::new();
    let logo = LOGO
        .get_or_init(|| {
            Arc::new(Image::from_bytes(
                ImageFormat::Svg,
                include_bytes!("../assets/tapline.svg").to_vec(),
            ))
        })
        .clone();
    img(logo).size(size).flex_shrink_0()
}

pub fn lucide(name: &str) -> Icon {
    Icon::default().path(format!("icons/{name}.svg"))
}
