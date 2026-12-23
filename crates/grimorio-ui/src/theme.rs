//! Tema: as 14 cores, os temas prontos e as paletas próprias.
//!
//! As cores chegam às telas como variáveis CSS no elemento raiz. O `style.css`
//! traz as mesmas do tema padrão, para a página não piscar antes de carregar.

use std::fmt::Write as _;

use leptos::prelude::*;
use serde_json::Value;

/// Quantas paletas próprias a pessoa pode guardar.
pub const CUSTOM_SLOTS: usize = 4;

/// As 14 cores na ordem de [`Palette`]: nome no JSON gravado e variável CSS.
const COLORS: [(&str, &str); 14] = [
    ("bg", "--color-bg"),
    ("surface", "--color-surface"),
    ("surfaceAlt", "--color-surface-alt"),
    ("border", "--color-border"),
    ("borderGold", "--color-border-gold"),
    ("text", "--color-text"),
    ("textDim", "--color-text-dim"),
    ("primary", "--color-primary"),
    ("primaryDim", "--color-primary-dim"),
    ("gold", "--color-gold"),
    ("goldBright", "--color-gold-bright"),
    ("onPrimary", "--color-on-primary"),
    ("danger", "--color-danger"),
    ("success", "--color-success"),
];

/// As 14 cores de um tema, em `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette([u32; 14]);

impl Default for Palette {
    fn default() -> Self {
        DEFAULT
    }
}

impl Palette {
    /// Lê uma paleta gravada. Cor ausente ou inválida fica a do tema padrão.
    fn from_json(value: &Value) -> Self {
        let mut palette = Self::default();
        for ((key, _), color) in COLORS.iter().zip(&mut palette.0) {
            if let Some(read) = value.get(key).and_then(Value::as_str).and_then(parse_hex) {
                *color = read;
            }
        }
        palette
    }

    /// O vermelho de perigo para texto, sobre o fundo, a superfície e a linha marcada.
    /// Se nenhuma claridade serve a todos, vale a superfície, onde ficam as janelas.
    fn danger_text(&self) -> u32 {
        let [bg, surface, marked, .., danger, _] = self.0;
        readable(danger, &[bg, surface, marked])
            .or_else(|| readable(danger, &[bg, surface]))
            .or_else(|| readable(danger, &[surface]))
            .unwrap_or(danger)
    }

    /// O vermelho de perigo para o fundo do botão, que tem letra branca.
    fn danger_fill(&self) -> u32 {
        let [.., danger, _] = self.0;
        readable(danger, &[WHITE]).unwrap_or(danger)
    }

    /// As declarações das variáveis CSS.
    fn css(&self) -> String {
        let mut css = String::new();
        for ((_, var), color) in COLORS.iter().zip(self.0) {
            // Escrever numa String não falha.
            let _ = write!(css, "{var}:#{color:06x};");
        }
        // Barra de rolagem e controles do navegador acompanham o fundo.
        let [bg, ..] = self.0;
        let is_light = contrast(bg, 0) > contrast(bg, WHITE);
        let scheme = if is_light { "light" } else { "dark" };
        let (text, fill) = (self.danger_text(), self.danger_fill());
        let _ = write!(
            css,
            "--color-danger-text:#{text:06x};--color-danger-fill:#{fill:06x};color-scheme:{scheme};"
        );
        css
    }
}

const WHITE: u32 = 0x00ff_ffff;

/// Contraste mínimo de texto comum (WCAG 2, nível AA).
const MIN_CONTRAST: f64 = 4.5;

/// Vermelho, verde e azul, de 0 a 1.
fn channels(color: u32) -> [f64; 3] {
    let [_, rgb @ ..] = color.to_be_bytes();
    rgb.map(|channel| f64::from(channel) / 255.0)
}

/// Contraste entre duas cores, de 1 a 21, pela conta da WCAG 2.
fn contrast(one: u32, other: u32) -> f64 {
    let luminance = |color| {
        let [r, g, b] = channels(color).map(|channel| {
            if channel <= 0.040_45 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// A cor mais próxima de `color` que se lê com todas as de `against`. Só a
/// claridade muda; matiz e saturação (HSL) ficam. `None` se nenhuma serve.
fn readable(color: u32, against: &[u32]) -> Option<u32> {
    let is_readable = |color: &u32| {
        against
            .iter()
            .all(|other| contrast(*color, *other) >= MIN_CONTRAST)
    };
    if is_readable(&color) {
        return Some(color);
    }
    let rgb = channels(color);
    let max = rgb.iter().copied().fold(0.0, f64::max);
    let min = rgb.iter().copied().fold(1.0, f64::min);
    let lightness = f64::midpoint(max, min);
    // O quanto a cor pode se afastar do cinza numa claridade.
    let room = |lightness: f64| 1.0 - (2.0 * lightness - 1.0).abs();
    let with_lightness = |new: f64| {
        let scale = if max > min {
            room(new) / room(lightness)
        } else {
            0.0
        };
        rgb.iter().fold(0, |color, channel| {
            color << 8 | to_byte(new + (channel - lightness) * scale)
        })
    };
    (0..=u8::MAX)
        .map(|step| f64::from(step) / 255.0)
        .map(|new| ((new - lightness).abs(), with_lightness(new)))
        .filter(|(_, color)| is_readable(color))
        .min_by(|(one, _), (other, _)| one.total_cmp(other))
        .map(|(_, color)| color)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "o valor fica entre 0 e 255"
)]
fn to_byte(channel: f64) -> u32 {
    (channel.clamp(0.0, 1.0) * 255.0).round() as u32
}

/// Lê `#rgb` ou `#rrggbb`, com ou sem o `#`.
#[must_use]
pub fn parse_hex(input: &str) -> Option<u32> {
    let input = input.trim();
    let hex = input.strip_prefix('#').unwrap_or(input);
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let color = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some(color),
        3 => Some(((color & 0xf00) << 8 | (color & 0xf0) << 4 | color & 0xf) * 0x11),
        _ => None,
    }
}

/// Um tema pronto.
#[derive(Clone, Copy, Debug)]
pub struct Preset {
    /// Nome gravado, depois de `preset:`.
    pub id: &'static str,
    /// Nome mostrado.
    pub label: &'static str,
    /// As cores.
    pub palette: Palette,
}

#[expect(clippy::unreadable_literal, reason = "cor em RRGGBB, como no CSS")]
const DEFAULT: Palette = Palette([
    0x0b0b0d, 0x15140f, 0x211d14, 0x3a3320, 0x6b5520, 0xece4d0, 0xa99f86, 0xc9a227, 0x8a6f1e,
    0xc9a227, 0xe6c34d, 0x1a1505, 0xc0392b, 0x6aa84f,
]);

/// Os temas prontos, na ordem em que aparecem.
#[expect(clippy::unreadable_literal, reason = "cor em RRGGBB, como no CSS")]
pub const PRESETS: [Preset; 8] = [
    Preset {
        id: "pergaminho",
        label: "Pergaminho & Ouro",
        palette: DEFAULT,
    },
    Preset {
        id: "noite-azul",
        label: "Noite Azul",
        palette: Palette([
            0x0a0d14, 0x11161f, 0x1a2230, 0x26334a, 0x3a5a86, 0xece4d0, 0xa99f86, 0x5b9bd5,
            0x3f6e9e, 0x5b9bd5, 0x86bdf0, 0x04080f, 0xc0392b, 0x6aa84f,
        ]),
    },
    Preset {
        id: "floresta",
        label: "Floresta",
        palette: Palette([
            0x0a0f0b, 0x10160f, 0x1a241a, 0x2a3a28, 0x3f6b3a, 0xece4d0, 0xa99f86, 0x5fae5f,
            0x3f7a3f, 0x5fae5f, 0x8bd48b, 0x06110a, 0xc0392b, 0x6aa84f,
        ]),
    },
    Preset {
        id: "sangue",
        label: "Sangue",
        palette: Palette([
            0x100a0a, 0x1a1010, 0x281818, 0x412424, 0x7a3a3a, 0xece4d0, 0xa99f86, 0xd35a4a,
            0x9e4338, 0xd35a4a, 0xf0897a, 0x160606, 0xe0623a, 0x6aa84f,
        ]),
    },
    Preset {
        id: "ametista",
        label: "Ametista",
        palette: Palette([
            0x0e0a12, 0x16101c, 0x231a2e, 0x3a2a4a, 0x6b4a86, 0xece4d0, 0xa99f86, 0xa87fd0,
            0x7a5a9e, 0xa87fd0, 0xc6a6e8, 0x0c0612, 0xc0392b, 0x6aa84f,
        ]),
    },
    Preset {
        id: "carvao",
        label: "Carvão & Prata",
        palette: Palette([
            0x161616, 0x1f1f1f, 0x2b2b2b, 0x3d3d3d, 0x6a6a6a, 0xededed, 0x9a9a9a, 0xc4c4c4,
            0x8a8a8a, 0xc4c4c4, 0xededed, 0x101010, 0xc0392b, 0x6aa84f,
        ]),
    },
    Preset {
        id: "esmeralda",
        label: "Esmeralda",
        palette: Palette([
            0x08110f, 0x0e1916, 0x162622, 0x234039, 0x2f7a68, 0xece4d0, 0xa99f86, 0x3fbfa0,
            0x2f8a72, 0x3fbfa0, 0x6fe0c4, 0x04110d, 0xc0392b, 0x6aa84f,
        ]),
    },
    Preset {
        id: "cobre",
        label: "Cobre & Bronze",
        palette: Palette([
            0x120c08, 0x1c130c, 0x2a1d12, 0x43301d, 0x8a5a2e, 0xece4d0, 0xa99f86, 0xd98a4a,
            0x9e6438, 0xd98a4a, 0xf0ad7a, 0x140a04, 0xc0392b, 0x6aa84f,
        ]),
    },
];

/// Lê as paletas próprias gravadas. Sempre devolve [`CUSTOM_SLOTS`] paletas: vaga
/// ausente ou ilegível fica com o tema padrão.
#[must_use]
pub fn parse_custom_palettes(json: &str) -> [Palette; CUSTOM_SLOTS] {
    let saved: Value = serde_json::from_str(json).unwrap_or_default();
    std::array::from_fn(|slot| saved.get(slot).map_or_default(Palette::from_json))
}

/// As cores do tema gravado como `preset:<nome>` ou `custom:<0 a 3>`. Tema
/// desconhecido vira o padrão.
#[must_use]
pub fn resolve(theme_id: &str, custom: &[Palette; CUSTOM_SLOTS]) -> Palette {
    if let Some(slot) = theme_id.strip_prefix("custom:") {
        let slot = slot.parse::<usize>().ok();
        return slot
            .and_then(|i| custom.get(i))
            .copied()
            .unwrap_or_default();
    }
    let id = theme_id.strip_prefix("preset:").unwrap_or(theme_id);
    let preset = PRESETS.iter().find(|preset| preset.id == id);
    preset.map_or_default(|preset| preset.palette)
}

/// O tema em uso. Trocar vale na hora, em todas as telas.
#[derive(Clone, Copy, Debug)]
pub struct Theme(RwSignal<Palette>);

impl Theme {
    /// Cria o tema da página e o deixa ao alcance das telas.
    pub(crate) fn provide() {
        let palette = RwSignal::new(Palette::default());
        Effect::new(move || {
            if let Some(root) = document().document_element() {
                // Só falha com nome de atributo inválido.
                let _ = root.set_attribute("style", &palette.get().css());
            }
        });
        provide_context(Self(palette));
    }

    /// Troca as cores.
    pub fn set(self, palette: Palette) {
        self.0.set(palette);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_sheet_starts_with_the_default_theme() {
        let sheet: String = include_str!("../style.css").split_whitespace().collect();
        for declaration in Palette::default().css().split_terminator(';') {
            assert!(sheet.contains(&format!("{declaration};")), "{declaration}");
        }
    }

    #[test]
    fn hex_accepts_short_long_and_no_hash() {
        assert_eq!(parse_hex("#0B0b0d"), Some(0x000b_0b0d));
        assert_eq!(parse_hex(" a1c "), Some(0x00aa_11cc));
        for wrong in ["", "#", "#12", "#12345", "#1234567", "+12", "+12345", "çé"] {
            assert_eq!(parse_hex(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn custom_palettes_fill_what_is_missing_with_the_default() {
        let read = parse_custom_palettes(r##"[{"bg":"#ffffff","text":"verde"},null,7]"##);
        let mut first = Palette::default();
        first.0[0] = 0x00ff_ffff;
        assert_eq!(read, [first, DEFAULT, DEFAULT, DEFAULT]);
        assert_eq!(parse_custom_palettes("não é JSON"), [DEFAULT; 4]);
        assert_eq!(parse_custom_palettes("{}"), [DEFAULT; 4]);
    }

    #[test]
    fn danger_can_be_read_in_every_preset() {
        for Preset { id, palette, .. } in PRESETS {
            let [bg, surface, marked, .., danger, _] = palette.0;
            for back in [bg, surface, marked] {
                assert!(contrast(palette.danger_text(), back) >= 4.5, "{id}");
            }
            assert!(contrast(palette.danger_fill(), WHITE) >= 4.5, "{id}");
            // Quem já se lê não muda.
            if contrast(danger, WHITE) >= 4.5 {
                assert_eq!(palette.danger_fill(), danger, "{id}");
            }
        }
    }

    #[test]
    fn danger_can_be_read_in_any_custom_palette() {
        let levels = [0x00, 0x55, 0x80, 0xff];
        let colors = || {
            let two = levels
                .iter()
                .flat_map(|r| levels.iter().map(move |g| (r, g)));
            two.flat_map(|(r, g)| levels.iter().map(move |b| r << 16 | g << 8 | b))
        };
        for surface in colors() {
            for danger in colors() {
                let mut palette = DEFAULT;
                (palette.0[1], palette.0[12]) = (surface, danger);
                let (text, fill) = (palette.danger_text(), palette.danger_fill());
                assert!(contrast(text, surface) >= 4.5, "{surface:06x} {danger:06x}");
                assert!(contrast(fill, WHITE) >= 4.5, "{danger:06x}");
            }
        }
    }

    #[test]
    fn contrast_matches_known_values() {
        assert!((contrast(0, WHITE) - 21.0).abs() < 1e-9);
        // O cinza mais claro que se lê sobre branco.
        assert!(contrast(0x0076_7676, WHITE) >= 4.5);
        assert!(contrast(0x0077_7777, WHITE) < 4.5);
    }

    #[test]
    fn color_scheme_follows_the_background() {
        let mut light = DEFAULT;
        light.0[0] = 0x00f4_efe2;
        assert!(light.css().contains("color-scheme:light;"));
        for preset in PRESETS {
            assert!(preset.palette.css().contains("color-scheme:dark;"));
        }
    }

    #[test]
    fn resolve_finds_presets_and_custom_slots() {
        let mut custom = [DEFAULT; 4];
        custom[2].0[0] = 1;
        assert_eq!(resolve("preset:cobre", &custom), PRESETS[7].palette);
        assert_eq!(resolve("cobre", &custom), PRESETS[7].palette);
        assert_eq!(resolve("custom:2", &custom), custom[2]);
        for unknown in ["custom:4", "custom:x", "preset:nada", ""] {
            assert_eq!(resolve(unknown, &custom), DEFAULT, "{unknown}");
        }
    }
}
