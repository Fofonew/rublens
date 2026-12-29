//! Content of a card, independent of rendering.

/// Emphasis of a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Accent {
    #[default]
    Normal,
    /// Best option (accent color).
    Best,
    /// Rise, good news.
    Good,
    /// Drop, ban.
    Bad,
    /// Secondary information.
    Muted,
}

/// Pictogram in front of a row, or on a label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    /// Needed in the hideout: a house.
    Hideout,
    /// Needed for a quest: an exclamation mark in a disc.
    Quest,
}

impl Icon {
    pub fn color(self) -> crate::Color {
        match self {
            Icon::Hideout => crate::Color::hex(0x5CC8C0),
            Icon::Quest => crate::Color::hex(0xF0944A),
        }
    }
}

/// "label · value · detail" row.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Row {
    pub label: String,
    pub value: String,
    pub accent: Accent,
    /// The label takes the color of the value.
    pub colored: bool,
    /// Discreet extra on the right of the value (₽/slot, trend…).
    pub detail: Option<String>,
    /// Word or two in front of the detail, in their own color.
    pub badge: Option<(String, Accent)>,
    pub icon: Option<Icon>,
}

impl Row {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Row { label: label.into(), value: value.into(), ..Row::default() }
    }

    pub fn accent(mut self, accent: Accent) -> Self {
        self.accent = accent;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn badge(mut self, text: impl Into<String>, accent: Accent) -> Self {
        self.badge = Some((text.into(), accent));
        self
    }

    /// Gives its color to the whole line, except the detail.
    pub fn colored(mut self, accent: Accent) -> Self {
        self.accent = accent;
        self.colored = true;
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

/// Overall tone of the card (border color).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Normal,
    /// Uncertain identification.
    Uncertain,
    /// Failure (nothing found, data unavailable).
    Error,
}

/// Why an item stands out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Worth keeping: it cannot be bought (gold).
    Rare,
    /// Worth keeping: the best one on sale (green).
    BestOnSale,
    /// Still needed for a quest or the hideout (violet).
    Needed,
    /// Not worth keeping (gray, quieter than the others).
    Skip,
}

impl Mark {
    pub fn color(self, p: &crate::Palette) -> crate::Color {
        match self {
            Mark::Rare => p.best,
            Mark::BestOnSale => p.good,
            Mark::Needed => p.needed,
            Mark::Skip => p.border,
        }
    }

    /// Color of a text drawn on [`Mark::color`].
    pub fn text_color(self, p: &crate::Palette) -> crate::Color {
        match self {
            Mark::Rare | Mark::BestOnSale | Mark::Needed => p.background,
            Mark::Skip => p.text,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Card {
    /// Colored band at the very top, seen before anything is read.
    pub banner: Option<(Mark, String)>,
    pub title: String,
    pub subtitle: Option<String>,
    pub rows: Vec<Row>,
    pub footer: Option<String>,
    pub tone: Tone,
}

impl Card {
    /// One-line card for a message (error, information).
    pub fn message(title: impl Into<String>, footer: Option<String>, tone: Tone) -> Self {
        Card { banner: None, title: title.into(), subtitle: None, rows: Vec::new(), footer, tone }
    }
}
