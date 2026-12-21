//! Colors of the game interface.

use serde::{Deserialize, Serialize};

/// Color range (bounds included), channel by channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorRange {
    pub r: (u8, u8),
    pub g: (u8, u8),
    pub b: (u8, u8),
}

impl ColorRange {
    #[inline]
    pub fn contains(&self, [r, g, b]: [u8; 3]) -> bool {
        (self.r.0..=self.r.1).contains(&r) && (self.g.0..=self.g.1).contains(&g) && (self.b.0..=self.b.1).contains(&b)
    }
}

/// Interface colors sampled on Tarkov 1.3.5 (SDR).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiTheme {
    /// Tooltip border.
    pub tooltip_border: [u8; 3],
    /// Tooltip fill: channels at most equal to this value.
    pub tooltip_fill_max: u8,
    /// Fill of the inspection window title bar.
    pub title_bar: [u8; 3],
    /// Close button (dark red) of the inspection windows.
    pub close_button: ColorRange,
    /// Border of items in grids (inventory, containers, loot).
    pub grid_border: ColorRange,
    /// Tolerated difference on each channel for exact colors.
    pub tolerance: u8,
}

impl Default for UiTheme {
    fn default() -> Self {
        UiTheme {
            tooltip_border: [82, 89, 90],
            tooltip_fill_max: 8,
            title_bar: [25, 27, 27],
            close_button: ColorRange { r: (45, 120), g: (0, 26), b: (0, 26) },
            // Sampled on 1440p captures: from (73, 81, 84) to (85, 92, 90), and
            // up to (109, 113, 114) on the first row of the stash, whose top line
            // is drawn twice. The grids are see-through: a light background makes
            // them brighter still.
            grid_border: ColorRange { r: (64, 132), g: (72, 138), b: (74, 140) },
            tolerance: 4,
        }
    }
}

impl UiTheme {
    #[inline]
    pub(crate) fn near(&self, px: [u8; 3], target: [u8; 3]) -> bool {
        px.iter().zip(target).all(|(&a, b)| a.abs_diff(b) <= self.tolerance)
    }

    #[inline]
    pub(crate) fn is_tooltip_border(&self, px: [u8; 3]) -> bool {
        self.near(px, self.tooltip_border)
    }

    #[inline]
    pub(crate) fn is_tooltip_fill(&self, px: [u8; 3]) -> bool {
        px.iter().all(|&c| c <= self.tooltip_fill_max)
    }

    #[inline]
    pub(crate) fn is_title_bar(&self, px: [u8; 3]) -> bool {
        self.near(px, self.title_bar)
    }

    /// Blue-grey of the borders: green above red, green and blue close.
    #[inline]
    pub(crate) fn is_grid_border(&self, px: [u8; 3]) -> bool {
        self.grid_border.contains(px) && px[1] >= px[0].saturating_add(3) && px[1].abs_diff(px[2]) <= 9
    }

    #[inline]
    pub(crate) fn is_close_red(&self, px: [u8; 3]) -> bool {
        // Clear red: R well above G and B.
        self.close_button.contains(px) && px[0] >= px[1].saturating_mul(3) && px[0] >= px[2].saturating_mul(3)
    }
}
