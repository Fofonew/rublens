//! Contenu d'une carte, indépendant du rendu.

/// Mise en valeur d'une valeur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Accent {
    #[default]
    Normal,
    /// Meilleure option (couleur d'accent).
    Best,
    /// Hausse, bonne nouvelle.
    Good,
    /// Baisse, interdiction.
    Bad,
    /// Information secondaire.
    Muted,
}

/// Ligne « libellé · valeur · détail ».
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Row {
    pub label: String,
    pub value: String,
    pub accent: Accent,
    /// Complément discret à droite de la valeur (₽/case, tendance…).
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

/// Ton général de la carte (couleur du liseré).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Normal,
    /// Identification incertaine.
    Uncertain,
    /// Échec (rien trouvé, données indisponibles).
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Card {
    pub title: String,
    pub subtitle: Option<String>,
    pub rows: Vec<Row>,
    pub footer: Option<String>,
    pub tone: Tone,
}

impl Card {
    /// Carte d'une ligne pour un message (erreur, information).
    pub fn message(title: impl Into<String>, footer: Option<String>, tone: Tone) -> Self {
        Card { title: title.into(), subtitle: None, rows: Vec::new(), footer, tone }
    }
}
