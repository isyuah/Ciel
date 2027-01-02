use super::*;
use anyhow::{Result, ensure};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::workbench) enum Viewport {
    #[default]
    FollowPanel,
    Phone,
    Tablet,
    Desktop,
    Custom([u32; 2]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Metrics {
    pub size: [u32; 2],
    pub mobile: bool,
    pub dpi: f32,
}

impl Viewport {
    pub(super) fn custom(size: [u32; 2]) -> Result<Self> {
        ensure!(
            size.iter().all(|side| (1..=4096).contains(side)),
            "视口宽高须在 1 到 4096 像素之间"
        );
        Ok(Self::Custom(size))
    }
    pub(super) fn next(self) -> Self {
        match self {
            Self::FollowPanel | Self::Custom(_) => Self::Phone,
            Self::Phone => Self::Tablet,
            Self::Tablet => Self::Desktop,
            Self::Desktop => Self::FollowPanel,
        }
    }
    pub(super) fn label(self) -> String {
        match self {
            Self::FollowPanel => "自适应".into(),
            Self::Phone => "手机 390".into(),
            Self::Tablet => "平板 768".into(),
            Self::Desktop => "桌面 1440".into(),
            Self::Custom([w, h]) => format!("{w}×{h}"),
        }
    }
}
impl Tab {
    pub(super) fn viewport(&self) -> [u32; 2] {
        match self.viewport {
            Viewport::FollowPanel => self.size,
            Viewport::Phone => [390, 844],
            Viewport::Tablet => [768, 1024],
            Viewport::Desktop => [1440, 900],
            Viewport::Custom(size) => size,
        }
    }
    pub(super) fn metrics(&self) -> Metrics {
        Metrics {
            size: self.viewport(),
            mobile: matches!(self.viewport, Viewport::Phone | Viewport::Tablet),
            dpi: self.dpi,
        }
    }
    pub(super) fn scale(&self) -> f32 {
        let [w, h] = self.viewport();
        (self.size[0] as f32 / w as f32)
            .min(self.size[1] as f32 / h as f32)
            .min(1.)
    }
}
