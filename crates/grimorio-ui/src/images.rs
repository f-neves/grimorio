//! Endereços das imagens de carta, no Scryfall.

/// A miniatura de uma linha de lista.
pub(crate) const SMALL: &str = "small";
/// A carta numa grade.
pub(crate) const NORMAL: &str = "normal";
/// Só a ilustração, sem a moldura.
pub(crate) const ART: &str = "art_crop";
/// A carta ampliada.
pub(crate) const LARGE: &str = "large";

/// O endereço da imagem de uma impressão. `None` se o id não serve.
pub(crate) fn card_image(printing: &str, size: &str, back: bool) -> Option<String> {
    let (first, second) = (printing.get(0..1)?, printing.get(1..2)?);
    let face = if back { "back" } else { "front" };
    Some(format!(
        "https://cards.scryfall.io/{size}/{face}/{first}/{second}/{printing}.jpg"
    ))
}

#[cfg(test)]
mod tests {
    use super::{LARGE, NORMAL, card_image};

    #[test]
    fn image_address() {
        let id = "824b2d73-2151-4e5e-9f05-8f63e2bdcaa9";
        let address = |size, face| format!("https://cards.scryfall.io/{size}/{face}/8/2/{id}.jpg");
        assert_eq!(
            card_image(id, NORMAL, false),
            Some(address("normal", "front"))
        );
        assert_eq!(card_image(id, LARGE, true), Some(address("large", "back")));
        assert_eq!(card_image("8", NORMAL, false), None);
        assert_eq!(card_image("çç", NORMAL, false), None);
    }
}
