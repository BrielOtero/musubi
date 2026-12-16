//! Files built into the app: the icons in `assets/icons`, under the licence file beside them,
//! drawn as masks so each takes the text's colour.

use std::borrow::Cow;

use gpui::{AssetSource, Hsla, SharedString, Styled as _, Svg, px, svg};

macro_rules! icons {
    ($($variant:ident => $file:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon {
            $($variant),*
        }

        impl Icon {
            #[cfg(test)]
            pub const ALL: &[Icon] = &[$(Icon::$variant),*];

            pub fn path(self) -> &'static str {
                match self {
                    $(Icon::$variant => concat!("icons/", $file, ".svg")),*
                }
            }
        }

        const FILES: &[(&str, &[u8])] = &[
            $((concat!("icons/", $file, ".svg"), include_bytes!(concat!("../assets/icons/", $file, ".svg")))),*
        ];
    };
}

icons! {
    Mouse => "mouse",
    Plus => "plus",
    Settings => "settings",
    Minus => "minus",
    Square => "square",
    Close => "x",
    ChevronDown => "chevron-down",
    ChevronUp => "chevron-up",
    ArrowUp => "arrow-up",
    ArrowDown => "arrow-down",
    ArrowLeft => "arrow-left",
    ArrowRight => "arrow-right",
    Tap => "circle-dot",
    Check => "check",
    Reset => "rotate-ccw",
    BatteryCharging => "battery-charging",
    BatteryFull => "battery-full",
    BatteryMedium => "battery-medium",
    BatteryLow => "battery-low",
    Keyboard => "keyboard",
    Music => "music",
    Click => "mouse-pointer-click",
    Alert => "circle-alert",
    Grid => "layout-grid",
    Globe => "globe",
    ZoomIn => "zoom-in",
    Scroll => "move-vertical",
    Copy => "copy",
    Pencil => "pencil",
    Clear => "circle-x",
    Pointer => "mouse-pointer-2",
    Search => "search",
    UpDown => "chevrons-up-down",
    Layers => "layers",
    Home => "house",
    ChevronLeft => "chevron-left",
    ChevronRight => "chevron-right",
    Loader => "loader-circle",
    Sparkles => "sparkles",
    Contrast => "contrast",
    Info => "info",
    Command => "command",
    Sidebar => "panel-left",
    Wheel => "disc",
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(FILES
            .iter()
            .find(|(file, _)| *file == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(FILES
            .iter()
            .filter(|(file, _)| file.starts_with(path))
            .map(|(file, _)| SharedString::from(*file))
            .collect())
    }
}

pub fn icon(icon: Icon, size: f32, color: impl Into<Hsla>) -> Svg {
    svg()
        .path(icon.path())
        .size(px(size))
        .flex_none()
        .text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_built_in_as_an_svg() {
        for icon in Icon::ALL {
            let bytes = Assets
                .load(icon.path())
                .unwrap()
                .unwrap_or_else(|| panic!("{icon:?} is missing"));
            let text = std::str::from_utf8(&bytes).unwrap();
            assert!(
                text.starts_with("<svg") && text.contains("viewBox=\"0 0 24 24\""),
                "{icon:?}"
            );
            assert!(
                text.contains("<path") || text.contains("<circle") || text.contains("<rect"),
                "{icon:?} draws nothing"
            );
        }
        assert_eq!(Assets.list("icons/").unwrap().len(), Icon::ALL.len());
    }
}
