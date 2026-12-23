use std::fmt::Write as _;

/// As linhas de uma tabela, na ordem de uma chave única. O `Debug` não mostra a chave de onde
/// continua, que pode ser um nome.
#[derive(Clone, PartialEq, Eq)]
pub struct Select {
    table: &'static str,
    columns: Vec<&'static str>,
    key: &'static str,
    after: Option<String>,
    limit: u32,
}

impl std::fmt::Debug for Select {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Select")
            .field("table", &self.table)
            .field("columns", &self.columns)
            .field("key", &self.key)
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl Select {
    /// No máximo `limit` linhas. O servidor pode mandar menos.
    pub fn new(
        table: &'static str,
        columns: Vec<&'static str>,
        key: &'static str,
        limit: u32,
    ) -> Self {
        Self {
            table,
            columns,
            key,
            after: None,
            limit,
        }
    }

    /// Só as linhas de chave maior que esta.
    pub fn after(mut self, key: String) -> Self {
        self.after = Some(key);
        self
    }

    pub(crate) fn path(&self) -> String {
        let Self {
            table, key, limit, ..
        } = self;
        let mut path = format!("/rest/v1/{table}?select={}", self.columns.join(","));
        if let Some(after) = &self.after {
            // Escrever num texto não falha.
            let _ = write!(path, "&{key}=gt.{}", encode(after));
        }
        let _ = write!(path, "&order={key}.asc&limit={limit}");
        path
    }
}

/// Texto para dentro de um endereço.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::Select;

    #[test]
    fn the_key_comes_whole_into_the_address() {
        let select = Select::new("multi_deck", vec!["match_key", "real_qty"], "match_key", 7);
        let start = "/rest/v1/multi_deck?select=match_key,real_qty";
        assert_eq!(
            select.path(),
            format!("{start}&order=match_key.asc&limit=7")
        );
        let select = select.after("a&b=c, \"(+é".to_owned());
        assert_eq!(
            select.path(),
            format!(
                "{start}&match_key=gt.a%26b%3Dc%2C%20%22%28%2B%C3%A9&order=match_key.asc&limit=7"
            )
        );
        assert!(!format!("{select:?}").contains("a&b"));
    }
}
