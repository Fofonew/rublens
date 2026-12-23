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

/// "label · value · detail" row.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Row {
    pub label: String,
    pub value: String,
    pub accent: Accent,
    /// Discreet extra on the right of the value (₽/slot, trend…).
    pub detail: Option<String>,
}

impl Row {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Row { label: label.into(), value: value.into(), ..Row::default() }
    }

    pub fn accent(mut self, accent: Accent) -> Self {
        self.accent = accent;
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
}

impl Mark {
    pub fn color(self, p: &crate::Palette) -> crate::Color {
        match self {
            Mark::Rare => p.best,
            Mark::BestOnSale => p.good,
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
