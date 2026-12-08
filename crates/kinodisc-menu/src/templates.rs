use crate::paper_decor::Design;
use kinodisc_domain::{
    ButtonAction, ButtonId, ButtonShapeMask, ButtonStyleKind, CanvasSpec, Diagnostic, Episode,
    EpisodeId, FrameRate, LogicalRect, Menu, MenuBackground, MenuButton, MenuId, MenuItem,
    MenuPlacement, MenuRole, MenuTemplateId, MenuTemplatePage, NavOverride, Project, ShapeItem,
    ShapeKind, ShapePattern, ShapeShadow, SubpictureColor, SubpicturePalette, SubpictureSpec,
    TextAlign, TextItem, ThumbnailSpec,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::OnceLock;
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MenuTemplateInfo {
    pub id: MenuTemplateId,
    pub name: String,
    pub description: String,
    pub columns: u8,
    pub rows: u8,
    pub episode_capacity: u16,
    pub thumbnail: bool,
    pub palette: SubpicturePalette,
    pub font_family: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TemplateApplyResult {
    pub menus: Vec<Menu>,
    pub root_menu: MenuId,
    pub diagnostics: Vec<Diagnostic>,
    /// Assets the caller adds to the project: the empty starting background
    /// when a disc without menus had none (F-1020).
    #[serde(default)]
    pub new_assets: Vec<kinodisc_domain::MediaAsset>,
}

#[derive(Debug, Clone, Error)]
pub enum TemplateError {
    #[error("el proyecto no tiene un menú raíz")]
    MissingRoot,
    #[error("el proyecto no tiene episodios; no se puede aplicar una plantilla")]
    NoEpisodes,
    #[error("plantilla sin capacidad de episodios")]
    EmptyCapacity,
    #[error("el proyecto supera el máximo de 99 páginas de menú")]
    TooManyPages,
}

#[derive(Debug, Clone, Copy)]
pub struct MenuTemplate {
    pub id: MenuTemplateId,
    pub name: &'static str,
    pub description: &'static str,
    pub columns: u8,
    pub rows: u8,
    pub thumbnail: bool,
    pub style_kind: ButtonStyleKind,
    pub shape_mask: ButtonShapeMask,
    pub palette: SubpicturePalette,
    pub font_family: &'static str,
    pub font_size: u16,
    pub font_weight: &'static str,
    pub text_color: &'static str,
    /// Colour of the page title (differs from the buttons' text when the
    /// title sits on a band).
    pub title_color: &'static str,
    pub fill_color: &'static str,
    pub shadow_color: &'static str,
    pub margin_x: f32,
    pub margin_y: f32,
    pub gap: f32,
    pub header_ratio: f32,
    pub footer_ratio: f32,
    pub dim_percent: u8,
    pub blur_px: u8,
    /// Thumbnail cards drawn as paper (square, opaque, no outline): the
    /// decor draws the paper around them (1.3.9).
    pub paper: bool,
    /// Decorative shapes drawn over the template's background colour.
    pub decor: Decor,
}

/// Template decoration, drawn as shape items (`tpl:decor-*`) so the editor,
/// the disc and the CLI compositor all show the same thing. Sizes are
/// fractions of the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Decor {
    None,
    /// A thin frame inset from the edges.
    Frame {
        color: &'static str,
    },
    /// Four L-shaped corner brackets.
    Corners {
        color: &'static str,
    },
    /// A band across the top (behind the title).
    TopBand {
        color: &'static str,
    },
    /// Dark bands with sprocket holes at the top and bottom.
    Filmstrip {
        band: &'static str,
        hole: &'static str,
    },
    /// Small coloured squares scattered around the title.
    Confetti {
        colors: [&'static str; 4],
    },
    /// A ground band along the bottom.
    Horizon {
        color: &'static str,
    },
    /// Three vertical accent stripes on the left.
    Stripes {
        color: &'static str,
    },
    /// Red curtains at the sides, a valance on top and a marquee with bulbs
    /// around the episode list (1.3.9).
    Theater {
        curtain: &'static str,
        fold: &'static str,
        gold: &'static str,
        panel: &'static str,
        bulb: &'static str,
    },
    /// A film strip with sprocket holes and frames on the left, and a dotted
    /// line under each episode.
    FilmReel {
        strip: &'static str,
        paper: &'static str,
        rule: &'static str,
    },
    /// Cork texture; every episode card has a soft shadow and a pin.
    CorkBoard {
        dot: &'static str,
        card: &'static str,
        pins: [&'static str; 4],
    },
    /// Pennants on a string along the top, balloons at the sides, soft
    /// shadows under the cards.
    Bunting {
        string: &'static str,
        colors: [&'static str; 5],
        card: &'static str,
    },
    /// Postcard paper, a dashed route, a postmark and stamp-edged cards.
    Postcard {
        line: &'static str,
        ink: &'static str,
        paper: &'static str,
    },
    /// A double gold frame with round corner ornaments; light cards.
    WeddingCard {
        gold: &'static str,
        card: &'static str,
        edge: &'static str,
    },
    /// The 1.3.9 redesign of the older templates (paper_decor.rs).
    Paper(Design),
}

impl MenuTemplate {
    pub fn capacity(self) -> u16 {
        u16::from(self.columns) * u16::from(self.rows)
    }

    pub fn info(self) -> MenuTemplateInfo {
        MenuTemplateInfo {
            id: self.id,
            name: self.name.to_string(),
            description: self.description.to_string(),
            columns: self.columns,
            rows: self.rows,
            episode_capacity: self.capacity(),
            thumbnail: self.thumbnail,
            palette: self.palette,
            font_family: self.font_family.to_string(),
        }
    }
}

fn palette(background: [u8; 3], highlight: [u8; 3], accent: [u8; 3]) -> SubpicturePalette {
    SubpicturePalette {
        colors: [
            SubpictureColor::new(background, 0),
            SubpictureColor::new(highlight, 15),
            SubpictureColor::new(accent, 15),
            SubpictureColor::new([0, 0, 0], 15),
        ],
    }
}

fn templates() -> &'static [MenuTemplate] {
    // The 1.3.9 occasion templates come after the older ones (see the end
    // of the list).
    static TEMPLATES: OnceLock<Vec<MenuTemplate>> = OnceLock::new();
    TEMPLATES.get_or_init(|| {
        vec![
            MenuTemplate {
                id: MenuTemplateId::CinemaDark,
                name: "Entradas de cine",
                description: "Entradas de cine en papel crema y el título en un cartel de letras.",
                columns: 2,
                rows: 2,
                thumbnail: true,
                style_kind: ButtonStyleKind::ThumbnailCard,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([42, 27, 23], [255, 255, 255], [232, 176, 74]),
                font_family: "Georgia",
                font_size: 21,
                font_weight: "bold",
                text_color: "#3A2418",
                title_color: "#1E1A17",
                fill_color: "#E8D6AE",
                shadow_color: "#FFFFFF",
                margin_x: 0.12,
                margin_y: 0.06,
                gap: 0.07,
                header_ratio: 0.14,
                footer_ratio: 0.14,
                dim_percent: 0,
                blur_px: 0,
                paper: true,
                decor: Decor::Paper(Design::Tickets),
            },
            MenuTemplate {
                id: MenuTemplateId::MultiPageTvGrid,
                name: "Guía de TV",
                description: "Página de guía de TV: cabecera negra, papel de diario y filetes entre los episodios.",
                columns: 3,
                rows: 2,
                thumbnail: true,
                style_kind: ButtonStyleKind::ThumbnailCard,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([242, 238, 227], [22, 22, 22], [228, 87, 46]),
                font_family: "Arial",
                font_size: 16,
                font_weight: "bold",
                text_color: "#161616",
                title_color: "#F2EEE3",
                fill_color: "#F2EEE3",
                shadow_color: "#FFFFFF",
                margin_x: 0.06,
                margin_y: 0.06,
                gap: 0.03,
                header_ratio: 0.13,
                footer_ratio: 0.1,
                dim_percent: 0,
                blur_px: 0,
                paper: true,
                decor: Decor::Paper(Design::TvGuide),
            },
            MenuTemplate {
                id: MenuTemplateId::ClassicCriterion,
                name: "Índice de libro",
                description: "Papel crema, doble filete, cinta marcadora y puntos guía bajo cada título.",
                columns: 1,
                rows: 4,
                thumbnail: false,
                style_kind: ButtonStyleKind::TextOnly,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([243, 237, 224], [140, 47, 27], [43, 37, 32]),
                font_family: "Georgia",
                font_size: 22,
                font_weight: "normal",
                text_color: "#2B2520",
                title_color: "#2B2520",
                fill_color: "#F3EDE0",
                shadow_color: "#FFFFFF",
                margin_x: 0.18,
                margin_y: 0.07,
                gap: 0.025,
                header_ratio: 0.14,
                footer_ratio: 0.12,
                dim_percent: 0,
                blur_px: 0,
                paper: false,
                decor: Decor::Paper(Design::BookContents),
            },
            MenuTemplate {
                id: MenuTemplateId::RetroCrt,
                name: "Teletexto",
                description: "Bloques de color, letra de máquina y las cuatro teclas de color, como una página de teletexto.",
                columns: 2,
                rows: 2,
                thumbnail: false,
                style_kind: ButtonStyleKind::TextOnly,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([0, 0, 0], [255, 255, 0], [0, 255, 255]),
                font_family: "Courier New",
                font_size: 21,
                font_weight: "bold",
                text_color: "#FFFFFF",
                title_color: "#FFFF00",
                fill_color: "#000000",
                shadow_color: "#000000",
                margin_x: 0.08,
                margin_y: 0.07,
                gap: 0.03,
                header_ratio: 0.14,
                footer_ratio: 0.12,
                dim_percent: 0,
                blur_px: 0,
                paper: false,
                decor: Decor::Paper(Design::Teletext),
            },
            MenuTemplate {
                id: MenuTemplateId::Minimalist,
                name: "Cartel suizo",
                description: "Blanco, un gran círculo rojo y filetes negros; ocho títulos sin miniaturas.",
                columns: 4,
                rows: 2,
                thumbnail: false,
                style_kind: ButtonStyleKind::TextOnly,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([242, 240, 235], [215, 38, 30], [17, 17, 17]),
                font_family: "Arial",
                font_size: 17,
                font_weight: "bold",
                text_color: "#111111",
                title_color: "#111111",
                fill_color: "#F2F0EB",
                shadow_color: "#FFFFFF",
                margin_x: 0.08,
                margin_y: 0.07,
                gap: 0.03,
                header_ratio: 0.16,
                footer_ratio: 0.12,
                dim_percent: 0,
                blur_px: 0,
                paper: false,
                decor: Decor::Paper(Design::Swiss),
            },
            MenuTemplate {
                id: MenuTemplateId::Wedding,
                name: "Sobre con lacre",
                description: "Un sobre abierto con la carta, la lista de episodios y un sello de lacre.",
                columns: 1,
                rows: 4,
                thumbnail: true,
                style_kind: ButtonStyleKind::ClassicFrame,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([233, 213, 203], [158, 43, 37], [74, 53, 48]),
                font_family: "Georgia",
                font_size: 20,
                font_weight: "normal",
                text_color: "#4A3530",
                title_color: "#5A3A32",
                fill_color: "#FBF7F2",
                shadow_color: "#FFFFFF",
                margin_x: 0.2,
                margin_y: 0.08,
                gap: 0.025,
                header_ratio: 0.14,
                footer_ratio: 0.14,
                dim_percent: 0,
                blur_px: 0,
                paper: true,
                decor: Decor::Paper(Design::Envelope),
            },
            MenuTemplate {
                id: MenuTemplateId::Birthday,
                name: "Chispas de colores",
                description: "Amarillo pastel con chispas de colores y fotos blancas con sombra.",
                columns: 3,
                rows: 2,
                thumbnail: true,
                style_kind: ButtonStyleKind::ThumbnailCard,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([252, 231, 178], [178, 58, 72], [42, 157, 143]),
                font_family: "Trebuchet MS",
                font_size: 18,
                font_weight: "bold",
                text_color: "#3D2C2E",
                title_color: "#B23A48",
                fill_color: "#FFFFFF",
                shadow_color: "#FFFFFF",
                margin_x: 0.07,
                margin_y: 0.07,
                gap: 0.04,
                header_ratio: 0.14,
                footer_ratio: 0.12,
                dim_percent: 0,
                blur_px: 0,
                paper: true,
                decor: Decor::Paper(Design::Sprinkles),
            },
            MenuTemplate {
                id: MenuTemplateId::Travel,
                name: "Mapa y etiquetas",
                description: "Mapa con meridianos, una brújula y los episodios en etiquetas de equipaje.",
                columns: 3,
                rows: 2,
                thumbnail: true,
                style_kind: ButtonStyleKind::ThumbnailCard,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([154, 207, 221], [31, 59, 77], [192, 57, 43]),
                font_family: "Verdana",
                font_size: 15,
                font_weight: "bold",
                text_color: "#2F2A22",
                title_color: "#1F3B4D",
                fill_color: "#F3E2BF",
                shadow_color: "#FFFFFF",
                margin_x: 0.08,
                margin_y: 0.08,
                gap: 0.055,
                header_ratio: 0.13,
                footer_ratio: 0.12,
                dim_percent: 0,
                blur_px: 0,
                paper: true,
                decor: Decor::Paper(Design::LuggageMap),
            },
            MenuTemplate {
                id: MenuTemplateId::Sports,
                name: "Cancha",
                description: "Césped con las líneas de la cancha y el título en un marcador.",
                columns: 2,
                rows: 2,
                thumbnail: true,
                style_kind: ButtonStyleKind::ThumbnailCard,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([47, 125, 50], [255, 212, 0], [255, 255, 255]),
                font_family: "Impact",
                font_size: 22,
                font_weight: "normal",
                text_color: "#FFFFFF",
                title_color: "#FFD400",
                fill_color: "#121212",
                shadow_color: "#000000",
                margin_x: 0.14,
                margin_y: 0.08,
                gap: 0.05,
                header_ratio: 0.13,
                footer_ratio: 0.12,
                dim_percent: 0,
                blur_px: 0,
                paper: true,
                decor: Decor::Paper(Design::Pitch),
            },
            MenuTemplate {
                id: MenuTemplateId::Holidays,
                name: "Playa",
                description: "Cielo, sol, mar y arena; fotos blancas con sombra.",
                columns: 3,
                rows: 2,
                thumbnail: true,
                style_kind: ButtonStyleKind::ThumbnailCard,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([158, 216, 240], [18, 60, 90], [255, 140, 66]),
                font_family: "Trebuchet MS",
                font_size: 17,
                font_weight: "bold",
                text_color: "#123C5A",
                title_color: "#123C5A",
                fill_color: "#FFFFFF",
                shadow_color: "#FFFFFF",
                margin_x: 0.06,
                margin_y: 0.07,
                gap: 0.035,
                header_ratio: 0.14,
                footer_ratio: 0.12,
                dim_percent: 0,
                blur_px: 0,
                paper: true,
                decor: Decor::Paper(Design::Beach),
            },
            MenuTemplate {
                id: MenuTemplateId::OldFilm,
                name: "Cine mudo",
                description: "Rótulo de cine mudo: doble marco, grano y rayas de película.",
                columns: 1,
                rows: 4,
                thumbnail: true,
                style_kind: ButtonStyleKind::ClassicFrame,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([18, 17, 16], [233, 225, 207], [200, 160, 90]),
                font_family: "Georgia",
                font_size: 21,
                font_weight: "normal",
                text_color: "#E9E1CF",
                title_color: "#E9E1CF",
                fill_color: "#121110",
                shadow_color: "#000000",
                margin_x: 0.17,
                margin_y: 0.12,
                gap: 0.025,
                header_ratio: 0.11,
                footer_ratio: 0.12,
                dim_percent: 0,
                blur_px: 0,
                paper: true,
                decor: Decor::Paper(Design::Intertitle),
            },
            MenuTemplate {
                id: MenuTemplateId::Nature,
                name: "Cuaderno de campo",
                description: "Papel kraft, ramitas dibujadas y fotos pegadas con cinta.",
                columns: 2,
                rows: 2,
                thumbnail: true,
                style_kind: ButtonStyleKind::ThumbnailCard,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([216, 198, 161], [62, 74, 44], [107, 142, 61]),
                font_family: "Palatino Linotype",
                font_size: 19,
                font_weight: "bold",
                text_color: "#3E4A2C",
                title_color: "#3E4A2C",
                fill_color: "#FBF8EF",
                shadow_color: "#FFFFFF",
                margin_x: 0.12,
                margin_y: 0.08,
                gap: 0.05,
                header_ratio: 0.13,
                footer_ratio: 0.12,
                dim_percent: 0,
                blur_px: 0,
                paper: true,
                decor: Decor::Paper(Design::Herbarium),
            },
            MenuTemplate {
                id: MenuTemplateId::Documentary,
                name: "Periódico",
                description: "Papel de diario, filetes y columnas de texto a los costados; seis títulos.",
                columns: 1,
                rows: 6,
                thumbnail: false,
                style_kind: ButtonStyleKind::TextOnly,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([239, 235, 227], [179, 38, 30], [26, 26, 26]),
                font_family: "Georgia",
                font_size: 18,
                font_weight: "bold",
                text_color: "#1A1A1A",
                title_color: "#1A1A1A",
                fill_color: "#EFEBE3",
                shadow_color: "#FFFFFF",
                margin_x: 0.25,
                margin_y: 0.06,
                gap: 0.012,
                header_ratio: 0.14,
                footer_ratio: 0.12,
                dim_percent: 0,
                blur_px: 0,
                paper: false,
                decor: Decor::Paper(Design::Newspaper),
            },
            MenuTemplate {
                id: MenuTemplateId::Kids,
                name: "Pizarra",
                description: "Pizarra verde con marco de madera, tizas de colores y recuadros de tiza.",
                columns: 2,
                rows: 3,
                thumbnail: false,
                style_kind: ButtonStyleKind::TextOnly,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([46, 74, 58], [255, 230, 109], [255, 159, 178]),
                font_family: "Trebuchet MS",
                font_size: 20,
                font_weight: "bold",
                text_color: "#F4F4EE",
                title_color: "#FFE66D",
                fill_color: "#2E4A3A",
                shadow_color: "#000000",
                margin_x: 0.1,
                margin_y: 0.09,
                gap: 0.035,
                header_ratio: 0.15,
                footer_ratio: 0.12,
                dim_percent: 0,
                blur_px: 0,
                paper: false,
                decor: Decor::Paper(Design::Chalkboard),
            },
            MenuTemplate {
                id: MenuTemplateId::Elegant,
                name: "Art déco",
                description: "Negro y dorado: marcos dobles, abanicos y adornos art déco.",
                columns: 1,
                rows: 4,
                thumbnail: false,
                style_kind: ButtonStyleKind::TextOnly,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([15, 15, 18], [201, 164, 76], [232, 217, 168]),
                font_family: "Palatino Linotype",
                font_size: 22,
                font_weight: "normal",
                text_color: "#E8D9A8",
                title_color: "#E8D9A8",
                fill_color: "#0F0F12",
                shadow_color: "#000000",
                margin_x: 0.22,
                margin_y: 0.09,
                gap: 0.025,
                header_ratio: 0.14,
                footer_ratio: 0.12,
                dim_percent: 0,
                blur_px: 0,
                paper: false,
                decor: Decor::Paper(Design::ArtDeco),
            },
            // Dense text lists (1.3): a whole season on one or two pages.
            // DVD menus allow 36 buttons, so 24 episodes plus the page
            // buttons still fit.
            MenuTemplate {
                id: MenuTemplateId::EpisodeList,
                name: "Etiqueta de casete",
                description: "Etiqueta de casete con franjas de colores y renglones; doce episodios por página en dos columnas.",
                columns: 2,
                rows: 6,
                thumbnail: false,
                style_kind: ButtonStyleKind::TextOnly,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([245, 241, 230], [215, 38, 61], [46, 134, 171]),
                font_family: "Courier New",
                font_size: 16,
                font_weight: "bold",
                text_color: "#1B2A4A",
                title_color: "#1B2A4A",
                fill_color: "#F5F1E6",
                shadow_color: "#FFFFFF",
                margin_x: 0.1,
                margin_y: 0.06,
                gap: 0.012,
                header_ratio: 0.17,
                footer_ratio: 0.11,
                dim_percent: 0,
                blur_px: 0,
                paper: false,
                decor: Decor::Paper(Design::CassetteLabel),
            },
            MenuTemplate {
                id: MenuTemplateId::SeasonIndex,
                name: "Ficha de biblioteca",
                description: "Ficha de cartulina con filete rojo y renglones azules; dieciocho episodios por página en tres columnas.",
                columns: 3,
                rows: 6,
                thumbnail: false,
                style_kind: ButtonStyleKind::TextOnly,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([240, 228, 196], [192, 57, 43], [46, 94, 140]),
                font_family: "Courier New",
                font_size: 14,
                font_weight: "bold",
                text_color: "#2C2C2C",
                title_color: "#C0392B",
                fill_color: "#F0E4C4",
                shadow_color: "#FFFFFF",
                margin_x: 0.06,
                margin_y: 0.06,
                gap: 0.01,
                header_ratio: 0.14,
                footer_ratio: 0.1,
                dim_percent: 0,
                blur_px: 0,
                paper: false,
                decor: Decor::Paper(Design::IndexCard),
            },
            MenuTemplate {
                id: MenuTemplateId::CompactIndex,
                name: "Tablero de estación",
                description: "Letras ámbar de un tablero de salidas: una serie larga en pocas páginas, veinticuatro episodios por página.",
                columns: 4,
                rows: 6,
                thumbnail: false,
                style_kind: ButtonStyleKind::TextOnly,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([18, 18, 18], [255, 255, 255], [255, 176, 0]),
                font_family: "Courier New",
                font_size: 13,
                font_weight: "bold",
                text_color: "#FFB000",
                title_color: "#FFB000",
                fill_color: "#121212",
                shadow_color: "#000000",
                margin_x: 0.05,
                margin_y: 0.06,
                gap: 0.008,
                header_ratio: 0.13,
                footer_ratio: 0.1,
                dim_percent: 0,
                blur_px: 0,
                paper: false,
                decor: Decor::Paper(Design::Departures),
            },
            // 1.3.9: templates after physical objects (owner's choice on
            // 2026-12-07: «son unicas y no parecen IA»).
            MenuTemplate {
                id: MenuTemplateId::CinemaMarquee,
                name: "Sala de cine",
                description: "Telón rojo y una marquesina con lamparitas; la lista de episodios va en la marquesina.",
                columns: 1,
                rows: 6,
                thumbnail: false,
                style_kind: ButtonStyleKind::TextOnly,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([22, 6, 6], [255, 211, 107], [201, 162, 39]),
                font_family: "Georgia",
                font_size: 20,
                font_weight: "normal",
                text_color: "#F6E7C1",
                title_color: "#FFD36B",
                fill_color: "#1B1410",
                shadow_color: "#000000",
                margin_x: 0.32,
                margin_y: 0.13,
                gap: 0.012,
                header_ratio: 0.1,
                footer_ratio: 0.1,
                dim_percent: 0,
                blur_px: 0,
                paper: false,
                decor: Decor::Theater {
                    curtain: "#8E1414",
                    fold: "#4A0808",
                    gold: "#C9A227",
                    panel: "#1B1410",
                    bulb: "#FFE9A8",
                },
            },
            MenuTemplate {
                id: MenuTemplateId::FilmReel,
                name: "Rollo de película",
                description: "Tira de película con fotogramas al costado y la lista en tono sepia.",
                columns: 1,
                rows: 6,
                thumbnail: false,
                style_kind: ButtonStyleKind::TextOnly,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([236, 224, 200], [139, 44, 31], [125, 98, 71]),
                font_family: "Georgia",
                font_size: 20,
                font_weight: "normal",
                text_color: "#3D2C1A",
                title_color: "#3D2C1A",
                fill_color: "#ECE0C8",
                shadow_color: "#FFFFFF",
                margin_x: 0.3,
                margin_y: 0.12,
                gap: 0.012,
                header_ratio: 0.12,
                footer_ratio: 0.1,
                dim_percent: 0,
                blur_px: 0,
                paper: false,
                decor: Decor::FilmReel {
                    strip: "#1D1A17",
                    paper: "#ECE0C8",
                    rule: "#A88D6A",
                },
            },
            MenuTemplate {
                id: MenuTemplateId::CorkBoard,
                name: "Fotos en el corcho",
                description: "Fotos instantáneas clavadas con chinches en un corcho.",
                columns: 3,
                rows: 2,
                thumbnail: true,
                style_kind: ButtonStyleKind::ThumbnailCard,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([185, 138, 85], [255, 243, 107], [255, 255, 255]),
                font_family: "Trebuchet MS",
                font_size: 17,
                font_weight: "normal",
                text_color: "#333333",
                title_color: "#FFFAF0",
                fill_color: "#FBFAF5",
                shadow_color: "#FFFFFF",
                margin_x: 0.1,
                margin_y: 0.08,
                gap: 0.05,
                header_ratio: 0.12,
                footer_ratio: 0.1,
                dim_percent: 0,
                blur_px: 0,
                paper: true,
                decor: Decor::CorkBoard {
                    dot: "#A37443",
                    card: "#FBFAF5",
                    pins: ["#DD3333", "#22AA77", "#3366CC", "#EE9900"],
                },
            },
            MenuTemplate {
                id: MenuTemplateId::BirthdayParty,
                name: "Fiesta de cumpleaños",
                description: "Banderines y globos de colores; miniaturas en tarjetas blancas.",
                columns: 2,
                rows: 2,
                thumbnail: true,
                style_kind: ButtonStyleKind::ThumbnailCard,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([255, 247, 234], [42, 157, 143], [230, 57, 70]),
                font_family: "Trebuchet MS",
                font_size: 19,
                font_weight: "bold",
                text_color: "#3D3D3D",
                title_color: "#E63946",
                fill_color: "#FFFFFF",
                shadow_color: "#FFFFFF",
                margin_x: 0.16,
                margin_y: 0.1,
                gap: 0.04,
                header_ratio: 0.16,
                footer_ratio: 0.1,
                dim_percent: 0,
                blur_px: 0,
                paper: true,
                decor: Decor::Bunting {
                    string: "#8D6E63",
                    colors: ["#E63946", "#F4A261", "#2A9D8F", "#E9C46A", "#457B9D"],
                    card: "#FFFFFF",
                },
            },
            MenuTemplate {
                id: MenuTemplateId::Postcard,
                name: "Postal de viaje",
                description: "Papel de postal, una ruta punteada, un matasellos y miniaturas con borde de estampilla.",
                columns: 2,
                rows: 2,
                thumbnail: true,
                style_kind: ButtonStyleKind::ThumbnailCard,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([241, 230, 207], [181, 82, 59], [59, 49, 37]),
                font_family: "Georgia",
                font_size: 18,
                font_weight: "normal",
                text_color: "#3B3125",
                title_color: "#3B3125",
                fill_color: "#FFFFFF",
                shadow_color: "#FFFFFF",
                margin_x: 0.16,
                margin_y: 0.1,
                gap: 0.045,
                header_ratio: 0.16,
                footer_ratio: 0.1,
                dim_percent: 0,
                blur_px: 0,
                paper: true,
                decor: Decor::Postcard {
                    line: "#E2D3B5",
                    ink: "#B5523B",
                    paper: "#F1E6CF",
                },
            },
            MenuTemplate {
                id: MenuTemplateId::WeddingCard,
                name: "Boda clásica",
                description: "Papel crema, marco doble dorado con adornos en las esquinas.",
                columns: 2,
                rows: 2,
                thumbnail: true,
                style_kind: ButtonStyleKind::ThumbnailCard,
                shape_mask: ButtonShapeMask::Rectangle,
                palette: palette([250, 245, 238], [176, 141, 87], [74, 59, 50]),
                font_family: "Palatino Linotype",
                font_size: 19,
                font_weight: "normal",
                text_color: "#4A3B32",
                title_color: "#4A3B32",
                fill_color: "#FFFFFF",
                shadow_color: "#FFFFFF",
                margin_x: 0.2,
                margin_y: 0.13,
                gap: 0.04,
                header_ratio: 0.16,
                footer_ratio: 0.1,
                dim_percent: 0,
                blur_px: 0,
                paper: true,
                decor: Decor::WeddingCard {
                    gold: "#B08D57",
                    card: "#FFFFFF",
                    edge: "#E1D3BD",
                },
            },
        ]
    })
}

pub fn all_templates() -> Vec<MenuTemplateInfo> {
    templates().iter().map(|template| template.info()).collect()
}

pub fn template(id: MenuTemplateId) -> Option<MenuTemplate> {
    templates()
        .iter()
        .copied()
        .find(|template| template.id == id)
}

pub fn apply_template(
    project: &Project,
    id: MenuTemplateId,
) -> Result<TemplateApplyResult, TemplateError> {
    let template = template(id).ok_or(TemplateError::MissingRoot)?;
    if template.capacity() == 0 {
        return Err(TemplateError::EmptyCapacity);
    }
    // A disc without menus (1.3.9) gets a blank main menu first, so a
    // template gives it a menu again (F-970).
    let with_root;
    let mut new_assets = Vec::new();
    let project = if project.menus.is_empty() {
        let mut copy = project.clone();
        // Its background is the project's empty starting background; a
        // project that has none gets one, or the menu would point at an
        // asset that is not there (F-1020).
        if !copy
            .assets
            .iter()
            .any(kinodisc_domain::MediaAsset::is_placeholder)
        {
            let asset =
                kinodisc_domain::MediaAsset::placeholder_background(copy.modified_at.clone());
            copy.assets.push(asset.clone());
            new_assets.push(asset);
        }
        let root = blank_root_menu(&copy);
        copy.root_menu = root.id;
        copy.menus.push(root);
        with_root = copy;
        &with_root
    } else {
        project
    };
    let root_id = project.root_menu;
    let root = project.menu(root_id).ok_or(TemplateError::MissingRoot)?;
    // Template typography is designed for the 720x480 DVD canvas; HD menus
    // (1920x1080/1280x720) scale it so text keeps the same visual size.
    let mut template = template;
    template.font_size = scaled_font_size(&template, root.canvas);
    if project.episodes.is_empty() {
        return Err(TemplateError::NoEpisodes);
    }
    let disc_title = disc_title(project, root);
    let bare = bare_background(project, root);
    let mut episodes = project.episodes.clone();
    episodes.sort_by_key(|episode| episode.number);
    let capacity = template.capacity();
    let page_count = episodes.len().div_ceil(capacity as usize);
    if page_count > 99 {
        return Err(TemplateError::TooManyPages);
    }
    let mut diagnostics = Vec::new();
    if page_count > 32 {
        diagnostics.push(Diagnostic::warning(
            "W_TEMPLATE_CAPACITY",
            format!(
                "La plantilla requiere {page_count} páginas; se recomienda dividir el proyecto."
            ),
        ));
    }

    let old_pages: Vec<Menu> = {
        let mut pages: Vec<Menu> = project
            .menus
            .iter()
            .filter(|menu| menu.template.is_some())
            .cloned()
            .collect();
        pages.sort_by_key(|menu| {
            menu.template
                .as_ref()
                .map(|page| page.index)
                .unwrap_or(u16::MAX)
        });
        pages
    };
    let old_by_index = |index: usize| {
        old_pages.iter().find(|menu| {
            menu.template
                .as_ref()
                .is_some_and(|page| page.index as usize == index)
        })
    };

    let page_ids: Vec<MenuId> = (0..page_count)
        .map(|index| {
            if index == 0 {
                root_id
            } else {
                old_by_index(index)
                    .map(|menu| menu.id)
                    .unwrap_or_else(MenuId::new)
            }
        })
        .collect();

    let mut selected_episode_buttons: Vec<(EpisodeId, MenuButton)> = Vec::new();
    for episode in &episodes {
        if let Some(button) = find_episode_button(root, &old_pages, episode.id) {
            selected_episode_buttons.push((episode.id, button));
        }
    }
    let selected_ids: HashSet<ButtonId> = selected_episode_buttons
        .iter()
        .map(|(_, button)| button.id)
        .collect();

    let old_extras_all: Vec<Menu> = project
        .menus
        .iter()
        .filter(|menu| menu.name == "Extras" || menu.name.starts_with("Extras ·"))
        .cloned()
        .collect();
    let custom_items: Vec<MenuItem> = old_pages
        .iter()
        .chain(old_extras_all.iter())
        .flat_map(|menu| menu.items.iter())
        .filter(|item| !is_template_item(item))
        .cloned()
        .collect();
    // Links to the generated scene menus are re-created, never moved to Extras.
    let scene_menus = crate::chapters::generated_menu_ids(&project.menus, root_id);
    let scenes_link = crate::chapters::scenes_link(root, &scene_menus);
    // Same for the link to the generated audio/subtitle setup menu.
    let setup_menus = crate::setup::setup_menu_ids(&project.menus, root_id);
    let setup_link = crate::setup::setup_link(root, &setup_menus);
    let mut custom_buttons: Vec<MenuButton> = Vec::new();
    for menu in std::iter::once(root)
        .chain(old_pages.iter())
        .chain(old_extras_all.iter())
    {
        for button in &menu.buttons {
            if selected_ids.contains(&button.id)
                || is_generated_nav(button)
                || matches!(button.action, ButtonAction::GotoMenu { menu } if scene_menus.contains(&menu))
                || (setup_link.is_some()
                    && matches!(button.action, ButtonAction::GotoMenu { menu } if setup_menus.contains(&menu)))
                || matches!(button.action, ButtonAction::PlayEpisode { .. })
            {
                continue;
            }
            if !custom_buttons
                .iter()
                .any(|candidate| candidate.id == button.id)
            {
                custom_buttons.push(button.clone());
            }
        }
    }

    let extras_count = custom_buttons.len().div_ceil(capacity as usize);
    if page_count + extras_count > 99 {
        return Err(TemplateError::TooManyPages);
    }
    if extras_count > 8 {
        diagnostics.push(Diagnostic::warning(
            "W_MENU_PAGE_OVERFLOW",
            format!(
                "La plantilla necesita {extras_count} páginas extra para botones personalizados."
            ),
        ));
    }
    let old_extras = old_extras_all;
    let extras_ids: Vec<MenuId> = (0..extras_count)
        .map(|index| {
            old_extras
                .get(index)
                .map(|menu| menu.id)
                .unwrap_or_else(MenuId::new)
        })
        .collect();

    let mut menus = Vec::new();
    for (index, page_episodes) in episodes.chunks(capacity as usize).enumerate() {
        let page_id = page_ids[index];
        let mut menu = if index == 0 {
            root.clone()
        } else {
            old_by_index(index)
                .cloned()
                .unwrap_or_else(|| page_shell(root, page_id, &template))
        };
        menu.id = page_id;
        menu.name = if index == 0 {
            if root.name.trim().is_empty() {
                template.name.to_string()
            } else {
                root.name.clone()
            }
        } else {
            format!("{} · {}", template.name, index + 1)
        };
        menu.role = if index == 0 {
            MenuRole::Root
        } else {
            MenuRole::EpisodeSelect
        };
        menu.placement = if index == 0 {
            MenuPlacement::Vmgm
        } else {
            MenuPlacement::Vtsm { titleset: 1 }
        };
        menu.canvas = root.canvas;
        menu.dim_percent = template.dim_percent;
        menu.blur_px = template.blur_px;
        menu.background = root.background.clone();
        menu.audio = root.audio.clone();
        menu.motion_config = root.motion_config.clone();
        menu.timing = root.timing;
        menu.transition = if index == 0 {
            root.transition.clone()
        } else {
            None
        };
        menu.template = Some(MenuTemplatePage {
            template: id,
            index: index as u16,
            count: page_count as u16,
            episode_capacity: capacity,
        });
        menu.subpicture = SubpictureSpec {
            palette: template.palette,
            force: true,
            ..root.subpicture
        };
        menu.items.retain(|item| !is_template_item(item));
        if index > 0 {
            menu.items.clear();
        }
        let rects = grid_rects(menu.canvas, &template, page_episodes.len(), page_count > 1);
        if bare {
            menu.items
                .extend(backdrop_items(menu.canvas, &template, &rects));
        }
        menu.items.extend(template_items(
            root,
            &template,
            &disc_title,
            index,
            page_count,
        ));
        if index == 0 {
            menu.items.extend(custom_items.clone());
        }
        menu.buttons.clear();
        for (slot, episode) in page_episodes.iter().enumerate() {
            let mut button = selected_episode_buttons
                .iter()
                .find(|(episode_id, _)| *episode_id == episode.id)
                .map(|(_, button)| button.clone())
                .unwrap_or_else(|| default_episode_button(episode, &template, rects[slot]));
            button.rect = rects[slot];
            button.action = ButtonAction::PlayEpisode {
                episode: episode.id,
            };
            apply_template_button_style(
                &mut button,
                &template,
                &episode.title,
                episode.video,
                false,
            );
            // Two episodes can share a title (the same file twice); names are
            // unique inside a menu (`E_DUPLICATE_BUTTON_NAME`).
            button.name = unique_button_name(&menu, button.name);
            menu.buttons.push(button);
        }
        add_navigation(
            &mut menu,
            &template,
            index,
            page_count,
            page_ids.get(index.wrapping_sub(1)).copied(),
            page_ids.get(index + 1).copied(),
        );
        if index == 0 && !extras_ids.is_empty() {
            add_extras_link(&mut menu, &template, extras_ids[0]);
        }
        if index == 0 {
            if let Some((name, target)) = &scenes_link {
                add_corner_link(&mut menu, &template, name, *target);
            }
            if let Some((name, target)) = &setup_link {
                add_corner_link(&mut menu, &template, name, *target);
            }
        }
        menu.buttons.sort_by(|a, b| {
            a.rect
                .y
                .total_cmp(&b.rect.y)
                .then_with(|| a.rect.x.total_cmp(&b.rect.x))
        });
        menu.buttons = even_buttons(menu.buttons);
        menus.push(menu);
    }

    for (index, page_buttons) in custom_buttons.chunks(capacity as usize).enumerate() {
        let page_id = extras_ids[index];
        let mut menu = old_extras
            .get(index)
            .cloned()
            .unwrap_or_else(|| page_shell(root, page_id, &template));
        menu.id = page_id;
        menu.name = if extras_count > 1 {
            format!("Extras · {}/{}", index + 1, extras_count)
        } else {
            "Extras".to_string()
        };
        menu.role = MenuRole::Submenu;
        menu.placement = MenuPlacement::Vtsm { titleset: 1 };
        menu.template = None;
        menu.transition = None;
        menu.items.retain(|item| !is_template_item(item));
        menu.items.push(MenuItem::Text(TextItem {
            id: "tpl:title".to_string(),
            text: menu.name.clone(),
            rect: title_rect(root.canvas),
            font_family: template.font_family.to_string(),
            font_size: template.font_size as f32,
            color: template.title_color.to_string(),
            align: TextAlign::Center,
        }));
        menu.buttons.clear();
        let rects = grid_rects(menu.canvas, &template, page_buttons.len(), extras_count > 1);
        for (slot, custom) in page_buttons.iter().enumerate() {
            let mut button = custom.clone();
            button.rect = rects[slot];
            let title = button.name.clone();
            let asset = button
                .thumbnail
                .as_ref()
                .map(|thumbnail| thumbnail.asset)
                .unwrap_or_else(|| root_background_asset(root));
            apply_template_button_style(&mut button, &template, &title, asset, true);
            menu.buttons.push(button);
        }
        add_navigation(
            &mut menu,
            &template,
            index,
            extras_count,
            extras_ids.get(index.wrapping_sub(1)).copied(),
            extras_ids.get(index + 1).copied(),
        );
        menu.buttons = even_buttons(menu.buttons);
        menus.push(menu);
    }

    for menu in &project.menus {
        if menu.id == root_id || menus.iter().any(|candidate| candidate.id == menu.id) {
            continue;
        }
        if menu.template.is_none() {
            menus.push(menu.clone());
        }
    }
    check_assets(project, root, &menus, &mut diagnostics);
    Ok(TemplateApplyResult {
        menus,
        root_menu: root_id,
        diagnostics,
        new_assets,
    })
}

fn root_background_asset(root: &Menu) -> kinodisc_domain::AssetId {
    match &root.background {
        MenuBackground::Static { asset } | MenuBackground::VideoLoop { asset, .. } => *asset,
    }
}

fn find_episode_button(root: &Menu, pages: &[Menu], episode: EpisodeId) -> Option<MenuButton> {
    std::iter::once(root)
        .chain(pages.iter())
        .flat_map(|menu| menu.buttons.iter())
        .find(|button| matches!(button.action, ButtonAction::PlayEpisode { episode: id } if id == episode))
        .cloned()
}

fn is_generated_nav(button: &MenuButton) -> bool {
    matches!(button.action, ButtonAction::GotoMenu { .. })
        && (button.name.starts_with('‹')
            || button.name.ends_with('›')
            || button.name.starts_with("Siguiente")
            || button.name == "Extras")
}

/// Template typography is designed for the 720x480 DVD canvas; HD menus
/// (1920x1080/1280x720) scale it so text keeps the same visual size.
pub(crate) fn scaled_font_size(template: &MenuTemplate, canvas: CanvasSpec) -> u16 {
    let canvas_scale = (f64::from(canvas.height) / 480.0).max(1.0);
    (f64::from(template.font_size) * canvas_scale).round() as u16
}

/// Text link centred in the footer (Back, Extras...).
pub(crate) fn add_center_link(
    menu: &mut Menu,
    template: &MenuTemplate,
    name: &str,
    target: MenuId,
) {
    let width = menu.canvas.width as f64;
    let height = menu.canvas.height as f64;
    let k = (height / 480.0).max(1.0);
    menu.buttons.push(nav_button(
        name,
        LogicalRect::new(
            (width - 140.0 * k) / 2.0,
            height - 54.0 * k,
            140.0 * k,
            34.0 * k,
        ),
        template,
        ButtonAction::GotoMenu { menu: target },
    ));
}

/// Text link in the bottom-left footer corner (free on the first page,
/// which has no Previous button).
/// A place for a link button that touches no other button or title: the
/// preferred spot when it is free, then the corners of the action-safe
/// area, then anywhere in it (from the bottom up), shrinking if needed.
fn free_spot(menu: &Menu, base_w: f64, base_h: f64, preferred: Option<LogicalRect>) -> LogicalRect {
    let height = menu.canvas.height as f64;
    let width = menu.canvas.width as f64;
    // Inside the action-safe area (5 % on each side), in the first corner
    // that does not touch another button or the title (QA 1.1.3: it landed
    // on a 2x2 card and the disc failed with E_BUTTON_OVERLAP).
    let taken: Vec<LogicalRect> = menu
        .buttons
        .iter()
        .map(|button| button.rect)
        .chain(menu.items.iter().filter_map(|item| match item {
            MenuItem::Text(text) => Some(text.rect),
            _ => None,
        }))
        .collect();
    let free = |rect: &LogicalRect| {
        taken.iter().all(|other| {
            rect.x + rect.w + 6.0 <= other.x
                || other.x + other.w + 6.0 <= rect.x
                || rect.y + rect.h + 6.0 <= other.y
                || other.y + other.h + 6.0 <= rect.y
        })
    };
    let even = |value: f64| (value / 2.0).round() * 2.0;
    let sizes =
        [1.0, 0.8, 0.65, 0.5, 0.4].map(|scale| (even(base_w * scale), even(base_h * scale)));
    // 6 % of each side, and never less than the validator's action-safe
    // margin (F-1305: 6 % of 480 lines is 29 px, the margin is 36).
    let safe = f64::from(menu.canvas.safe_margin_px);
    let (margin_x, margin_y) = ((width * 0.06).max(safe), (height * 0.06).max(safe));
    let (safe_left, safe_top) = ((margin_x / 2.0).ceil() * 2.0, (margin_y / 2.0).ceil() * 2.0);
    // Corners first (where people look for it); if all four are taken (a
    // centred third card, QA 1.2.2), any free place in the safe area, from
    // the bottom up, before giving up.
    let corners = sizes.iter().flat_map(|&(w, h)| {
        let right = ((width - margin_x - w) / 2.0).floor() * 2.0;
        let bottom = ((height - margin_y - h) / 2.0).floor() * 2.0;
        [
            (safe_left, bottom),
            (right, bottom),
            (right, safe_top),
            (safe_left, safe_top),
        ]
        .map(|(x, y)| LogicalRect::new(x, y, w, h))
    });
    let anywhere = sizes.iter().flat_map(|&(w, h)| {
        let right = ((width - margin_x - w) / 2.0).floor() * 2.0;
        let bottom = ((height - margin_y - h) / 2.0).floor() * 2.0;
        // Every 4 px, plus the exact edges (a fixed step missed the gap
        // right next to the last card).
        let steps = |from: f64, to: f64| {
            let count = ((to - from) / 4.0).max(0.0) as usize;
            (0..=count)
                .map(move |step| from + step as f64 * 4.0)
                .chain(std::iter::once(to))
        };
        steps(safe_top, bottom)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .flat_map(move |y| steps(safe_left, right).map(move |x| LogicalRect::new(x, y, w, h)))
    });
    preferred
        .into_iter()
        .chain(corners)
        .chain(anywhere)
        .find(|rect| free(rect))
        .unwrap_or_else(|| {
            LogicalRect::new(
                safe_left,
                ((height - margin_y - base_h) / 2.0).floor() * 2.0,
                base_w,
                base_h,
            )
        })
}

pub(crate) fn add_corner_link(
    menu: &mut Menu,
    template: &MenuTemplate,
    name: &str,
    target: MenuId,
) {
    let k = (menu.canvas.height as f64 / 480.0).max(1.0);
    let spot = free_spot(menu, 200.0 * k, 40.0 * k, None);
    let mut link = nav_button(
        name,
        spot,
        template,
        ButtonAction::GotoMenu { menu: target },
    );
    // The way to the scene menus is a main entry, not a footnote: full-size
    // text in a framed button (it was small text-only in a corner).
    link.style_kind = ButtonStyleKind::ClassicFrame;
    link.font_size = link.font_size.max(template.font_size);
    menu.buttons.push(link);
}

pub(crate) fn page_shell(root: &Menu, id: MenuId, template: &MenuTemplate) -> Menu {
    let mut menu = root.clone();
    menu.id = id;
    menu.name = template.name.to_string();
    menu.role = MenuRole::EpisodeSelect;
    menu.placement = MenuPlacement::Vtsm { titleset: 1 };
    menu.background = root.background.clone();
    menu.audio = root.audio.clone();
    menu.motion_config = root.motion_config.clone();
    menu.timing = root.timing;
    menu.items = Vec::new();
    menu.buttons = Vec::new();
    menu.transition = None;
    menu.template = None;
    menu
}

fn unique_button_name(menu: &Menu, name: String) -> String {
    let taken = |candidate: &str| menu.buttons.iter().any(|button| button.name == candidate);
    if !taken(&name) {
        return name;
    }
    (2u32..)
        .map(|number| format!("{name} {number}"))
        .find(|candidate| !taken(candidate))
        .unwrap_or(name)
}

fn default_episode_button(
    episode: &Episode,
    template: &MenuTemplate,
    rect: LogicalRect,
) -> MenuButton {
    MenuButton {
        id: ButtonId::new(),
        name: episode.title.clone(),
        rect,
        z: 0,
        action: ButtonAction::PlayEpisode {
            episode: episode.id,
        },
        thumbnail: template.thumbnail.then_some(ThumbnailSpec {
            asset: episode.video,
            in_frame: 0,
            duration_frames: 0,
            fps: FrameRate::FPS_23_976,
        }),
        label: None,
        style_kind: template.style_kind,
        font_family: template.font_family.to_string(),
        font_size: template.font_size,
        font_weight: template.font_weight.to_string(),
        text_color: template.text_color.to_string(),
        shadow_color: template.shadow_color.to_string(),
        fill_color: template.fill_color.to_string(),
        shape_mask: template.shape_mask,
        motion_preview: None,
        nav_override: NavOverride::default(),
        enabled: true,
        paper: template.paper,
    }
}

fn apply_template_button_style(
    button: &mut MenuButton,
    template: &MenuTemplate,
    title: &str,
    asset: kinodisc_domain::AssetId,
    preserve_thumbnail: bool,
) {
    button.style_kind = template.style_kind;
    button.shape_mask = template.shape_mask;
    button.font_family = template.font_family.to_string();
    button.font_size = template.font_size;
    button.font_weight = template.font_weight.to_string();
    button.text_color = template.text_color.to_string();
    button.shadow_color = template.shadow_color.to_string();
    button.fill_color = template.fill_color.to_string();
    button.paper = template.paper;
    if button.name.trim().is_empty() {
        button.name = title.to_string();
    }
    if template.thumbnail && button.thumbnail.is_none() {
        button.thumbnail = Some(ThumbnailSpec {
            asset,
            in_frame: 0,
            duration_frames: 0,
            fps: FrameRate::FPS_23_976,
        });
    } else if !template.thumbnail && !preserve_thumbnail {
        button.thumbnail = None;
    }
}

fn is_template_item(item: &MenuItem) -> bool {
    match item {
        MenuItem::Text(item) => item.id.starts_with("tpl:"),
        MenuItem::Image(item) => item.id.starts_with("tpl:"),
        MenuItem::VideoThumbnail(item) => item.id.starts_with("tpl:"),
        MenuItem::Shape(item) => item.id.starts_with("tpl:"),
    }
}

/// The title a template writes on its pages: a title the user already typed
/// over a previous template's, otherwise the project name. The template's
/// own name ("Retro CRT") is never burned onto someone's disc.
fn disc_title(project: &Project, root: &Menu) -> String {
    let typed = root.items.iter().find_map(|item| match item {
        MenuItem::Text(text) if text.id == "tpl:title" => Some(text.text.as_str()),
        _ => None,
    });
    if let Some(typed) = typed {
        let base = typed.split(" · ").next().unwrap_or(typed).trim();
        let generated = base.is_empty() || templates().iter().any(|template| template.name == base);
        if !generated {
            return base.to_string();
        }
    }
    let name = project.name.trim();
    if name.is_empty() {
        "DVD".to_string()
    } else {
        name.to_string()
    }
}

/// The template's own background colour and decoration, under the title.
/// Skipped when the user chose a picture or video as the menu background.
fn backdrop_items(
    canvas: CanvasSpec,
    template: &MenuTemplate,
    cells: &[LogicalRect],
) -> Vec<MenuItem> {
    let width = f64::from(canvas.width);
    let height = f64::from(canvas.height);
    let rgb = template.palette.colors[0].rgb;
    let mut items = vec![shape(
        "tpl:bg",
        0.0,
        0.0,
        width,
        height,
        &format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]),
        None,
        0.0,
    )];
    let unit = (height / 480.0).max(1.0);
    let mut add = |x: f64, y: f64, w: f64, h: f64, fill: &str, stroke: Option<&str>, line: f64| {
        let id = format!("tpl:decor-{}", items.len());
        items.push(shape(&id, x, y, w, h, fill, stroke, line));
    };
    match template.decor {
        Decor::None => {}
        Decor::Frame { color } => {
            let inset = (width.min(height) * 0.035).round();
            add(
                inset,
                inset,
                width - inset * 2.0,
                height - inset * 2.0,
                "transparent",
                Some(color),
                2.0 * unit,
            );
        }
        Decor::Corners { color } => {
            let inset = (width.min(height) * 0.04).round();
            let arm = (width.min(height) * 0.09).round();
            let line = (2.0 * unit).round().max(2.0);
            for (cx, cy, sx, sy) in [
                (inset, inset, 1.0, 1.0),
                (width - inset, inset, -1.0, 1.0),
                (inset, height - inset, 1.0, -1.0),
                (width - inset, height - inset, -1.0, -1.0),
            ] {
                let x = if sx > 0.0 { cx } else { cx - arm };
                let y = if sy > 0.0 { cy } else { cy - line };
                add(x, y, arm, line, color, None, 0.0);
                let x = if sx > 0.0 { cx } else { cx - line };
                let y = if sy > 0.0 { cy } else { cy - arm };
                add(x, y, line, arm, color, None, 0.0);
            }
        }
        Decor::TopBand { color } => {
            let band = (height
                * (f64::from(template.header_ratio) + f64::from(template.margin_y) * 0.6))
                .round();
            add(0.0, 0.0, width, band, color, None, 0.0);
        }
        Decor::Filmstrip { band, hole } => {
            let band_h = (height * 0.085).round();
            add(0.0, 0.0, width, band_h, band, None, 0.0);
            add(0.0, height - band_h, width, band_h, band, None, 0.0);
            let hole_w = (band_h * 0.42).round();
            let hole_h = (band_h * 0.5).round();
            let step = hole_w * 2.2;
            let mut x = step * 0.4;
            while x + hole_w < width {
                add(
                    x,
                    ((band_h - hole_h) / 2.0).round(),
                    hole_w,
                    hole_h,
                    hole,
                    None,
                    0.0,
                );
                add(
                    x,
                    (height - band_h + (band_h - hole_h) / 2.0).round(),
                    hole_w,
                    hole_h,
                    hole,
                    None,
                    0.0,
                );
                x += step;
            }
        }
        Decor::Confetti { colors } => {
            // Fixed pseudo-random spots around the edges (same every time).
            const SPOTS: [(f64, f64, f64); 14] = [
                (0.03, 0.04, 1.0),
                (0.09, 0.11, 0.7),
                (0.15, 0.03, 0.8),
                (0.86, 0.05, 1.0),
                (0.92, 0.12, 0.7),
                (0.80, 0.02, 0.6),
                (0.03, 0.30, 0.6),
                (0.96, 0.33, 0.8),
                (0.02, 0.62, 0.8),
                (0.97, 0.66, 0.6),
                (0.05, 0.92, 1.0),
                (0.13, 0.96, 0.6),
                (0.90, 0.93, 0.9),
                (0.82, 0.97, 0.6),
            ];
            for (index, (fx, fy, scale)) in SPOTS.iter().enumerate() {
                let side = (12.0 * unit * scale).round().max(6.0);
                add(
                    (width * fx).round().min(width - side),
                    (height * fy).round().min(height - side),
                    side,
                    side,
                    colors[index % colors.len()],
                    None,
                    0.0,
                );
            }
        }
        Decor::Horizon { color } => {
            let ground = (height * 0.12).round();
            add(0.0, height - ground, width, ground, color, None, 0.0);
        }
        Decor::Stripes { color } => {
            let stripe = (width * 0.012).round().max(4.0);
            for index in 0..3 {
                let x = (width * 0.025).round() + f64::from(index) * stripe * 2.0;
                add(x, 0.0, stripe, height, color, None, 0.0);
            }
        }
        Decor::Theater { .. }
        | Decor::FilmReel { .. }
        | Decor::CorkBoard { .. }
        | Decor::Bunting { .. }
        | Decor::Postcard { .. }
        | Decor::WeddingCard { .. } => {
            items.extend(object_decor(template.decor, width, height, unit, cells));
        }
        Decor::Paper(design) => {
            items.extend(
                crate::paper_decor::draw(design, canvas, cells)
                    .into_iter()
                    .map(MenuItem::Shape),
            );
        }
    }
    items
}

/// A decor shape with the 1.3.9 drawing options (see `ShapeItem`).
fn decor(index: usize, x: f64, y: f64, w: f64, h: f64, fill: &str) -> ShapeItem {
    ShapeItem::rect(
        format!("tpl:decor-x{index}"),
        LogicalRect::new(x.round(), y.round(), w.round().max(1.0), h.round().max(1.0)),
        fill,
    )
}

/// The smallest rectangle around every cell.
fn cells_bounds(cells: &[LogicalRect]) -> Option<(f64, f64, f64, f64)> {
    let first = cells.first()?;
    let mut bounds = (first.x, first.y, first.x + first.w, first.y + first.h);
    for cell in cells {
        bounds.0 = bounds.0.min(cell.x);
        bounds.1 = bounds.1.min(cell.y);
        bounds.2 = bounds.2.max(cell.x + cell.w);
        bounds.3 = bounds.3.max(cell.y + cell.h);
    }
    Some(bounds)
}

/// The occasion templates of 1.3.9, drawn after physical objects. Every
/// shape is a `tpl:decor-x*` item, so the editor, the app's discs and the
/// command line's discs draw the same thing (shapes.rs / shapes.ts).
fn object_decor(
    decor_kind: Decor,
    width: f64,
    height: f64,
    unit: f64,
    cells: &[LogicalRect],
) -> Vec<MenuItem> {
    let mut out: Vec<ShapeItem> = Vec::new();
    let push = |shape: ShapeItem, out: &mut Vec<ShapeItem>| out.push(shape);
    match decor_kind {
        Decor::Theater {
            curtain,
            fold,
            gold,
            panel,
            bulb,
        } => {
            let side = (width * 0.2).round();
            for x in [0.0, width - side] {
                let index = out.len();
                push(
                    ShapeItem {
                        pattern: Some(ShapePattern::Stripes {
                            color: fold.to_string(),
                            period: (26.0 * unit) as f32,
                            width: 0.0,
                            vertical: true,
                            soft: true,
                            opacity: 0.85,
                        }),
                        ..decor(index, x, 0.0, side, height, curtain)
                    },
                    &mut out,
                );
            }
            // Tall enough to hold the title band (18 to 54 px at 480 lines).
            let valance = (58.0 * unit).round();
            let index = out.len();
            push(
                ShapeItem {
                    pattern: Some(ShapePattern::Stripes {
                        color: fold.to_string(),
                        period: (34.0 * unit) as f32,
                        width: 0.0,
                        vertical: true,
                        soft: true,
                        opacity: 0.7,
                    }),
                    shadow: Some(ShapeShadow {
                        color: "#000000".into(),
                        opacity: 0.6,
                        blur: (8.0 * unit) as f32,
                        dx: 0.0,
                        dy: (3.0 * unit) as f32,
                    }),
                    ..decor(index, 0.0, 0.0, width, valance, curtain)
                },
                &mut out,
            );
            let index = out.len();
            push(
                decor(index, 0.0, valance, width, (2.0 * unit).max(2.0), gold),
                &mut out,
            );
            if let Some((x0, y0, x1, y1)) = cells_bounds(cells) {
                let pad = 16.0 * unit;
                let (px, py, pw, ph) = (
                    x0 - pad,
                    y0 - pad * 1.6,
                    x1 - x0 + pad * 2.0,
                    y1 - y0 + pad * 3.2,
                );
                let index = out.len();
                push(
                    ShapeItem {
                        stroke: Some(gold.to_string()),
                        stroke_width: (3.0 * unit) as f32,
                        radius: (4.0 * unit) as f32,
                        ..decor(index, px, py, pw, ph, panel)
                    },
                    &mut out,
                );
                for y in [py + 5.0 * unit, py + ph - 13.0 * unit] {
                    let index = out.len();
                    push(
                        ShapeItem {
                            pattern: Some(ShapePattern::Dots {
                                color: bulb.to_string(),
                                spacing: (16.0 * unit) as f32,
                                radius: (2.6 * unit) as f32,
                                opacity: 1.0,
                            }),
                            ..decor(
                                index,
                                px + 8.0 * unit,
                                y,
                                pw - 16.0 * unit,
                                8.0 * unit,
                                "#00000000",
                            )
                        },
                        &mut out,
                    );
                }
            }
        }
        Decor::FilmReel { strip, paper, rule } => {
            let (x, w) = ((width * 0.07).round(), (width * 0.17).round());
            let index = out.len();
            push(decor(index, x, 0.0, w, height, strip), &mut out);
            let hole = (9.0 * unit).round().max(4.0);
            for hx in [x + hole * 0.5, x + w - hole * 1.5] {
                let index = out.len();
                push(
                    ShapeItem {
                        pattern: Some(ShapePattern::Stripes {
                            color: paper.to_string(),
                            period: (24.0 * unit) as f32,
                            width: (12.0 * unit) as f32,
                            vertical: false,
                            soft: false,
                            opacity: 1.0,
                        }),
                        ..decor(index, hx, 0.0, hole, height, strip)
                    },
                    &mut out,
                );
            }
            let frames = ["#9C8C7A", "#B39466", "#8C9A7E", "#9A8291"];
            let frame_h = (height - 10.0 * unit * 5.0) / 4.0;
            for (number, color) in frames.iter().enumerate() {
                let index = out.len();
                let y = 10.0 * unit + number as f64 * (frame_h + 10.0 * unit);
                push(
                    ShapeItem {
                        fill_to: Some("#3B3026".into()),
                        ..decor(index, x + hole * 2.2, y, w - hole * 4.4, frame_h, color)
                    },
                    &mut out,
                );
            }
            for cell in cells {
                let index = out.len();
                push(
                    ShapeItem {
                        pattern: Some(ShapePattern::Dots {
                            color: rule.to_string(),
                            spacing: (6.0 * unit) as f32,
                            radius: (0.9 * unit) as f32,
                            opacity: 1.0,
                        }),
                        ..decor(
                            index,
                            cell.x,
                            cell.y + cell.h - 2.0 * unit,
                            cell.w,
                            3.0 * unit,
                            "#00000000",
                        )
                    },
                    &mut out,
                );
            }
        }
        Decor::CorkBoard { dot, card, pins } => {
            let index = out.len();
            push(
                ShapeItem {
                    pattern: Some(ShapePattern::Dots {
                        color: dot.to_string(),
                        spacing: (13.0 * unit) as f32,
                        radius: (2.4 * unit) as f32,
                        opacity: 0.8,
                    }),
                    ..decor(index, 0.0, 0.0, width, height, "#00000000")
                },
                &mut out,
            );
            for (number, cell) in cells.iter().enumerate() {
                let index = out.len();
                push(
                    ShapeItem {
                        shadow: Some(ShapeShadow {
                            color: "#000000".into(),
                            opacity: 0.4,
                            blur: (7.0 * unit) as f32,
                            dx: (3.0 * unit) as f32,
                            dy: (4.0 * unit) as f32,
                        }),
                        ..decor(index, cell.x, cell.y, cell.w, cell.h, card)
                    },
                    &mut out,
                );
                let pin = (13.0 * unit).round();
                let index = out.len();
                push(
                    ShapeItem {
                        outline: ShapeKind::Ellipse,
                        shadow: Some(ShapeShadow {
                            color: "#000000".into(),
                            opacity: 0.45,
                            blur: (2.0 * unit) as f32,
                            dx: (1.5 * unit) as f32,
                            dy: (2.0 * unit) as f32,
                        }),
                        ..decor(
                            index,
                            cell.x + cell.w / 2.0 - pin / 2.0,
                            cell.y - pin * 0.85,
                            pin,
                            pin,
                            pins[number % pins.len()],
                        )
                    },
                    &mut out,
                );
            }
        }
        Decor::Bunting {
            string,
            colors,
            card,
        } => {
            let index = out.len();
            push(
                decor(index, 0.0, 4.0 * unit, width, (1.5 * unit).max(1.0), string),
                &mut out,
            );
            // Small enough to stay above the title band (18 px at 480 lines).
            let flag_w = (18.0 * unit).round();
            let step = (22.0 * unit).round();
            let mut x = (8.0 * unit).round();
            let mut number = 0;
            while x + flag_w <= width {
                let index = out.len();
                push(
                    ShapeItem {
                        outline: ShapeKind::TriangleDown,
                        ..decor(
                            index,
                            x,
                            5.0 * unit,
                            flag_w,
                            12.0 * unit,
                            colors[number % colors.len()],
                        )
                    },
                    &mut out,
                );
                x += step;
                number += 1;
            }
            for (fx, fy, number) in [
                (0.04, 0.32, 0),
                (0.08, 0.46, 2),
                (0.9, 0.34, 3),
                (0.94, 0.48, 4),
            ] {
                let (bw, bh) = ((26.0 * unit).round(), (32.0 * unit).round());
                let (bx, by) = ((width * fx).round(), (height * fy).round());
                let index = out.len();
                push(
                    decor(
                        index,
                        bx + bw / 2.0,
                        by + bh,
                        (1.0 * unit).max(1.0),
                        40.0 * unit,
                        string,
                    ),
                    &mut out,
                );
                let index = out.len();
                push(
                    ShapeItem {
                        outline: ShapeKind::Ellipse,
                        fill_to: Some("#00000033".into()),
                        gradient_angle: 135.0,
                        ..decor(index, bx, by, bw, bh, colors[number % colors.len()])
                    },
                    &mut out,
                );
            }
            for cell in cells {
                let index = out.len();
                push(
                    ShapeItem {
                        shadow: Some(ShapeShadow {
                            color: "#000000".into(),
                            opacity: 0.18,
                            blur: (8.0 * unit) as f32,
                            dx: 0.0,
                            dy: (3.0 * unit) as f32,
                        }),
                        ..decor(index, cell.x, cell.y, cell.w, cell.h, card)
                    },
                    &mut out,
                );
            }
        }
        Decor::Postcard { line, ink, paper } => {
            let index = out.len();
            push(
                ShapeItem {
                    pattern: Some(ShapePattern::Stripes {
                        color: line.to_string(),
                        period: (18.0 * unit) as f32,
                        width: (1.0 * unit) as f32,
                        vertical: false,
                        soft: false,
                        opacity: 0.6,
                    }),
                    ..decor(index, 0.0, 0.0, width, height, "#00000000")
                },
                &mut out,
            );
            let index = out.len();
            push(
                ShapeItem {
                    outline: ShapeKind::Ellipse,
                    stroke: Some(ink.to_string()),
                    stroke_width: (1.5 * unit) as f32,
                    dash: (6.0 * unit) as f32,
                    opacity: 0.45,
                    ..decor(
                        index,
                        width * 0.06,
                        height * 0.24,
                        width * 0.76,
                        height * 0.62,
                        "#00000000",
                    )
                },
                &mut out,
            );
            let mark = (height * 0.15).round();
            for (inset, line_width) in [(0.0, 2.0), (mark * 0.12, 1.0)] {
                let index = out.len();
                push(
                    ShapeItem {
                        outline: ShapeKind::Ellipse,
                        stroke: Some(ink.to_string()),
                        stroke_width: (line_width * unit) as f32,
                        ..decor(
                            index,
                            width * 0.83 + inset,
                            height * 0.06 + inset,
                            mark - inset * 2.0,
                            mark - inset * 2.0,
                            "#00000000",
                        )
                    },
                    &mut out,
                );
            }
            for cell in cells {
                let pad = 5.0 * unit;
                let index = out.len();
                push(
                    ShapeItem {
                        stroke: Some(paper.to_string()),
                        stroke_width: (4.0 * unit) as f32,
                        dash: (3.0 * unit) as f32,
                        shadow: Some(ShapeShadow {
                            color: "#000000".into(),
                            opacity: 0.18,
                            blur: (5.0 * unit) as f32,
                            dx: 0.0,
                            dy: (2.0 * unit) as f32,
                        }),
                        ..decor(
                            index,
                            cell.x - pad,
                            cell.y - pad,
                            cell.w + pad * 2.0,
                            cell.h + pad * 2.0,
                            "#FFFFFF",
                        )
                    },
                    &mut out,
                );
            }
        }
        Decor::WeddingCard { gold, card, edge } => {
            for (inset, line_width) in [(0.04, 2.0), (0.052, 1.0)] {
                let (ix, iy) = ((width * inset).round(), (height * inset).round());
                let index = out.len();
                push(
                    ShapeItem {
                        stroke: Some(gold.to_string()),
                        stroke_width: (line_width * unit) as f32,
                        ..decor(
                            index,
                            ix,
                            iy,
                            width - ix * 2.0,
                            height - iy * 2.0,
                            "#00000000",
                        )
                    },
                    &mut out,
                );
            }
            let ring = (14.0 * unit).round();
            let (ix, iy) = ((width * 0.04).round(), (height * 0.04).round());
            for (cx, cy) in [
                (ix, iy),
                (width - ix, iy),
                (ix, height - iy),
                (width - ix, height - iy),
            ] {
                let index = out.len();
                push(
                    ShapeItem {
                        outline: ShapeKind::Ellipse,
                        stroke: Some(gold.to_string()),
                        stroke_width: (2.0 * unit) as f32,
                        ..decor(
                            index,
                            cx - ring / 2.0,
                            cy - ring / 2.0,
                            ring,
                            ring,
                            "#FAF5EE",
                        )
                    },
                    &mut out,
                );
            }
            for cell in cells {
                let index = out.len();
                push(
                    ShapeItem {
                        stroke: Some(edge.to_string()),
                        stroke_width: (1.0 * unit) as f32,
                        ..decor(index, cell.x, cell.y, cell.w, cell.h, card)
                    },
                    &mut out,
                );
            }
        }
        _ => {}
    }
    out.into_iter().map(MenuItem::Shape).collect()
}

#[allow(clippy::too_many_arguments)]
fn shape(
    id: &str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    fill: &str,
    stroke: Option<&str>,
    stroke_width: f64,
) -> MenuItem {
    MenuItem::Shape(ShapeItem {
        stroke: stroke.map(str::to_string),
        stroke_width: stroke_width as f32,
        ..ShapeItem::rect(id, LogicalRect::new(x, y, w, h), fill)
    })
}

/// An empty main menu for a project without menus: the disc's canvas and
/// the project's starting background (a template paints over it).
pub fn blank_root_menu(project: &Project) -> Menu {
    let canvas = match &project.disc.video {
        kinodisc_domain::VideoConfig::Avchd(config) => match config.resolution.dimensions() {
            (width @ (1920 | 1280), height) => {
                CanvasSpec::hd(width as u16, height as u16, project.disc.standard)
            }
            _ => CanvasSpec::new(project.disc.standard, project.disc.aspect),
        },
        _ => CanvasSpec::new(project.disc.standard, project.disc.aspect),
    };
    let background = project
        .assets
        .iter()
        .find(|asset| asset.is_placeholder())
        .map(|asset| asset.id)
        .unwrap_or_else(kinodisc_domain::AssetId::new);
    Menu {
        id: MenuId::new(),
        name: "Menú principal".to_string(),
        role: MenuRole::Root,
        placement: MenuPlacement::Vmgm,
        canvas,
        background: MenuBackground::Static { asset: background },
        scale_mode: kinodisc_domain::MenuScaleMode::Cover,
        dim_percent: 0,
        blur_px: 0,
        audio: None,
        motion_config: None,
        items: Vec::new(),
        buttons: Vec::new(),
        subpicture: SubpictureSpec::default(),
        timing: kinodisc_domain::MenuTiming::default(),
        template: None,
        transition: None,
    }
}

/// True when the menu shows no user picture/video (only the empty starting
/// background), so the template may paint its own colour.
fn bare_background(project: &Project, menu: &Menu) -> bool {
    match &menu.background {
        MenuBackground::Static { asset } => project
            .asset(*asset)
            .is_none_or(|asset| asset.is_placeholder()),
        MenuBackground::VideoLoop { .. } => false,
    }
}

fn template_items(
    root: &Menu,
    template: &MenuTemplate,
    title: &str,
    page: usize,
    count: usize,
) -> Vec<MenuItem> {
    vec![MenuItem::Text(TextItem {
        id: "tpl:title".to_string(),
        text: if count > 1 {
            format!("{title} · {}/{}", page + 1, count)
        } else {
            title.to_string()
        },
        rect: title_rect(root.canvas),
        font_family: template.font_family.to_string(),
        font_size: template.font_size as f32,
        color: template.title_color.to_string(),
        align: TextAlign::Center,
    })]
}

/// Title band at the top of a template page, scaled to the canvas size.
pub(crate) fn title_rect(canvas: CanvasSpec) -> LogicalRect {
    let scale = (f64::from(canvas.height) / 480.0).max(1.0);
    let margin = (18.0 * scale).round();
    LogicalRect::new(
        margin,
        margin,
        (f64::from(canvas.width) - margin * 2.0).max(16.0),
        (36.0 * scale).round(),
    )
}

pub(crate) fn grid_rects(
    canvas: CanvasSpec,
    template: &MenuTemplate,
    slots: usize,
    has_footer: bool,
) -> Vec<LogicalRect> {
    let width = canvas.width as f64;
    let height = canvas.height as f64;
    // Never closer to the edge than the action-safe margin the validator
    // checks (W_BUTTON_OUTSIDE_SAFE_AREA, F-1305).
    let safe = f64::from(canvas.safe_margin_px);
    let margin_x = (width * template.margin_x as f64).max(safe);
    let margin_y = (height * template.margin_y as f64).max(safe);
    let gap = (width.min(height) * template.gap as f64).max(8.0);
    let header = height * template.header_ratio as f64;
    // The page buttons sit inside the action-safe area (see
    // `add_navigation`); the cells stay above them.
    let footer = if has_footer {
        let nav_top = height - nav_bottom_inset(canvas) - NAV_HEIGHT * nav_scale(canvas);
        (height * template.footer_ratio as f64).max(height - nav_top + gap - margin_y)
    } else {
        0.0
    };
    let columns = template.columns as usize;
    let rows = template.rows as usize;
    let cell_w = ((width - margin_x * 2.0 - gap * (columns.saturating_sub(1) as f64))
        / columns as f64)
        .max(16.0);
    let cell_h =
        ((height - margin_y * 2.0 - header - footer - gap * (rows.saturating_sub(1) as f64))
            / rows as f64)
            .max(16.0);
    // Fewer episodes than cells (one-episode discs, the last page): centre
    // the used rows, and each row's cards, instead of leaving them in the
    // top-left corner with the rest of the screen empty.
    let used_rows = slots.div_ceil(columns.max(1)).min(rows.max(1));
    let offset_y = (rows.saturating_sub(used_rows)) as f64 * (cell_h + gap) / 2.0;
    (0..slots)
        .map(|index| {
            let column = index % columns;
            let row = index / columns;
            let in_row = (slots - row * columns).min(columns);
            let offset_x = (columns - in_row) as f64 * (cell_w + gap) / 2.0;
            LogicalRect::new(
                margin_x + offset_x + column as f64 * (cell_w + gap),
                margin_y + header + offset_y + row as f64 * (cell_h + gap),
                cell_w,
                cell_h,
            )
        })
        .collect()
}

pub(crate) fn add_navigation(
    menu: &mut Menu,
    template: &MenuTemplate,
    page: usize,
    count: usize,
    previous: Option<MenuId>,
    next: Option<MenuId>,
) {
    if count <= 1 {
        return;
    }
    let width = menu.canvas.width as f64;
    let height = menu.canvas.height as f64;
    let k = nav_scale(menu.canvas);
    // Inside the action-safe area (5 % of the width on every side): they
    // sat 18 px from the edges, where a TV may cut them
    // (W_BUTTON_OUTSIDE_SAFE_AREA, QA 1.3).
    let inset = nav_bottom_inset(menu.canvas);
    let y = (height - inset - NAV_HEIGHT * k).floor();
    if let Some(target) = previous {
        menu.buttons.push(nav_button(
            "‹ Anterior",
            LogicalRect::new(inset.ceil(), y, NAV_WIDTH * k, NAV_HEIGHT * k),
            template,
            ButtonAction::GotoMenu { menu: target },
        ));
    }
    if let Some(target) = next {
        menu.buttons.push(nav_button(
            "Siguiente ›",
            LogicalRect::new(
                (width - inset - NAV_WIDTH * k).floor(),
                y,
                NAV_WIDTH * k,
                NAV_HEIGHT * k,
            ),
            template,
            ButtonAction::GotoMenu { menu: target },
        ));
    }
    let _ = page;
}

/// Size of the page buttons at 480 lines (scaled by [`nav_scale`]).
const NAV_WIDTH: f64 = 180.0;
pub(crate) const NAV_HEIGHT: f64 = 34.0;

pub(crate) fn nav_scale(canvas: CanvasSpec) -> f64 {
    (f64::from(canvas.height) / 480.0).max(1.0)
}

/// Distance of the page buttons from the bottom and side edges: the
/// action-safe margin plus a little air, rounded up to even pixels.
pub(crate) fn nav_bottom_inset(canvas: CanvasSpec) -> f64 {
    let safe = f64::from(canvas.safe_margin_px);
    ((safe + 4.0) / 2.0).ceil() * 2.0
}

fn add_extras_link(menu: &mut Menu, template: &MenuTemplate, extras: MenuId) {
    let width = menu.canvas.width as f64;
    let height = menu.canvas.height as f64;
    let k = (height / 480.0).max(1.0);
    // Bottom centre when free; it landed on a centred third card before
    // (QA 1.2.2), so otherwise the first free place.
    // Inside the action-safe area, like the page buttons (F-1305: it sat
    // 20 px from the bottom).
    let h = (34.0 * k / 2.0).round() * 2.0;
    let centre = LogicalRect::new(
        ((width - 140.0 * k) / 4.0).round() * 2.0,
        height - nav_bottom_inset(menu.canvas) - h,
        (140.0 * k / 2.0).round() * 2.0,
        h,
    );
    let spot = free_spot(menu, centre.w, centre.h, Some(centre));
    menu.buttons.push(nav_button(
        "Extras",
        spot,
        template,
        ButtonAction::GotoMenu { menu: extras },
    ));
}

pub(crate) fn nav_button(
    name: &str,
    rect: LogicalRect,
    template: &MenuTemplate,
    action: ButtonAction,
) -> MenuButton {
    MenuButton {
        id: ButtonId::new(),
        name: name.to_string(),
        rect,
        z: 0,
        action,
        thumbnail: None,
        label: None,
        style_kind: ButtonStyleKind::TextOnly,
        font_family: template.font_family.to_string(),
        // `template.font_size` is already canvas-scaled; nav text is ~70 %.
        font_size: ((f64::from(template.font_size) * 0.72).round() as u16).max(12),
        font_weight: "bold".to_string(),
        text_color: template.text_color.to_string(),
        shadow_color: template.shadow_color.to_string(),
        fill_color: template.fill_color.to_string(),
        shape_mask: ButtonShapeMask::Rectangle,
        motion_preview: None,
        nav_override: NavOverride::default(),
        enabled: true,
        paper: false,
    }
}

pub(crate) fn even_buttons(buttons: Vec<MenuButton>) -> Vec<MenuButton> {
    buttons
        .into_iter()
        .map(|mut button| {
            button.rect = LogicalRect::new(
                (button.rect.x / 2.0).floor() * 2.0,
                (button.rect.y / 2.0).floor() * 2.0,
                (button.rect.w / 2.0).floor() * 2.0,
                (button.rect.h / 2.0).floor() * 2.0,
            );
            button
        })
        .collect()
}

fn check_assets(project: &Project, root: &Menu, menus: &[Menu], diagnostics: &mut Vec<Diagnostic>) {
    if project.asset(root_background_asset(root)).is_none() {
        diagnostics.push(Diagnostic::warning(
            "W_TEMPLATE_ASSET_MISSING",
            "La plantilla no encuentra el fondo del menú raíz.",
        ));
    }
    if let Some(audio) = &root.audio {
        if project.asset(audio.asset).is_none() {
            diagnostics.push(Diagnostic::warning(
                "W_TEMPLATE_ASSET_MISSING",
                "La plantilla no encuentra la música del menú raíz.",
            ));
        }
    }
    for menu in menus {
        for button in &menu.buttons {
            if let Some(thumbnail) = &button.thumbnail {
                if project.asset(thumbnail.asset).is_none() {
                    diagnostics.push(Diagnostic::warning(
                        "W_TEMPLATE_ASSET_MISSING",
                        format!(
                            "El botón «{}» referencia una miniatura inexistente.",
                            button.name
                        ),
                    ));
                }
            }
        }
    }
}
