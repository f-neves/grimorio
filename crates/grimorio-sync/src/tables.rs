//! As tabelas da conta, só com as colunas que se usam, e a ida de cada linha para a forma em
//! que o núcleo a confere.

use std::fmt;

use grimorio_core::import::{RawCard, RawDeck, RawLine, RawLocation, RawOwned, RawShared, RawTag};
use serde::Deserialize;
use serde::de::DeserializeOwned;

/// Uma linha, com o `id` que ela tem na conta.
#[derive(Clone)]
pub struct Row<T> {
    pub id: i64,
    pub value: T,
}

/// Sem o valor, que é dado do usuário.
impl<T> fmt::Debug for Row<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Row")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Uma tabela da conta e o tipo da linha dela.
pub(crate) trait Table: DeserializeOwned {
    const NAME: &'static str;
    /// A coluna que não se repete para um usuário.
    const KEY: &'static str;
    const COLUMNS: &'static [&'static str];
    type Value;

    fn user(&self) -> &str;
    fn key(&self) -> String;
    fn value(self) -> Self::Value;
}

/// Declara a linha com as colunas pelo nome que têm na conta. Assim, o que se pede e o que se
/// lê não se desencontram.
macro_rules! table {
    ($row:ident = $name:literal, by $key:ident $key_name:literal {
        $($field:ident: $type:ty = $column:literal,)*
    } -> $value:ty = |$it:ident| $make:expr) => {
        #[derive(Deserialize)]
        pub(crate) struct $row {
            #[serde(rename = "user_id")]
            user: String,
            $(#[serde(rename = $column)] $field: $type,)*
        }

        impl Table for $row {
            const NAME: &'static str = $name;
            const KEY: &'static str = $key_name;
            const COLUMNS: &'static [&'static str] = &["user_id", $($column),*];
            type Value = $value;

            fn user(&self) -> &str {
                &self.user
            }

            fn key(&self) -> String {
                self.$key.to_string()
            }

            fn value(self) -> $value {
                let $it = self;
                $make
            }
        }
    };
}

table! {
    DeckRow = "decks", by id "id" {
        id: i64 = "id",
        name: Option<String> = "name",
        format: Option<String> = "format",
        notes: Option<String> = "notes",
        cover: Option<String> = "cover_uri",
        is_virtual: Option<i64> = "virtual",
        order: Option<i64> = "sort_order",
        created_at: Option<i64> = "created_at",
    } -> Row<RawDeck> = |row| Row {
        id: row.id,
        value: RawDeck {
            id: Some(row.id),
            name: row.name,
            format: row.format,
            notes: row.notes,
            cover: row.cover,
            is_virtual: row.is_virtual,
            order: row.order,
            created_at: row.created_at,
        },
    }
}

table! {
    CardRow = "deck_cards", by id "id" {
        id: i64 = "id",
        deck: Option<i64> = "deck_id",
        name: Option<String> = "name",
        english: Option<String> = "english_name",
        quantity: Option<i64> = "quantity",
        printing: Option<String> = "scryfall_id",
        set_code: Option<String> = "set_code",
        number: Option<String> = "collector_number",
        proxy: Option<i64> = "proxy",
        tags: Option<String> = "tags",
        tags_from: Option<String> = "tags_src",
        added_at: Option<i64> = "added_at",
        zone: Option<String> = "zone",
        sideboard: Option<i64> = "sideboard",
    } -> Row<RawCard> = |row| Row {
        id: row.id,
        value: RawCard {
            deck: row.deck,
            line: RawLine {
                name: row.name,
                english: row.english,
                quantity: row.quantity,
                printing: row.printing,
                set_code: row.set_code,
                number: row.number,
                proxy: row.proxy,
                tags: row.tags,
                tags_from: row.tags_from,
                added_at: row.added_at,
            },
            zone: row.zone,
            sideboard: row.sideboard,
        },
    }
}

table! {
    OwnedRow = "collection", by id "id" {
        id: i64 = "id",
        name: Option<String> = "name",
        english: Option<String> = "english_name",
        quantity: Option<i64> = "quantity",
        printing: Option<String> = "scryfall_id",
        set_code: Option<String> = "set_code",
        number: Option<String> = "collector_number",
        proxy: Option<i64> = "proxy",
        tags: Option<String> = "tags",
        tags_from: Option<String> = "tags_src",
        added_at: Option<i64> = "added_at",
        finish: Option<String> = "finish",
        condition: Option<String> = "condition",
        edition: Option<String> = "edition_status",
        location: Option<i64> = "location_id",
        location_name: Option<String> = "location",
        for_trade: Option<i64> = "for_trade",
    } -> Row<RawOwned> = |row| Row {
        id: row.id,
        value: RawOwned {
            line: RawLine {
                name: row.name,
                english: row.english,
                quantity: row.quantity,
                printing: row.printing,
                set_code: row.set_code,
                number: row.number,
                proxy: row.proxy,
                tags: row.tags,
                tags_from: row.tags_from,
                added_at: row.added_at,
            },
            finish: row.finish,
            condition: row.condition,
            edition: row.edition,
            location: row.location,
            location_name: row.location_name,
            for_trade: row.for_trade,
        },
    }
}

table! {
    LocationRow = "locations", by id "id" {
        id: i64 = "id",
        name: Option<String> = "name",
        cover: Option<String> = "cover_uri",
        order: Option<i64> = "sort_order",
        created_at: Option<i64> = "created_at",
    } -> Row<RawLocation> = |row| Row {
        id: row.id,
        value: RawLocation {
            id: Some(row.id),
            name: row.name,
            cover: row.cover,
            order: row.order,
            created_at: row.created_at,
        },
    }
}

table! {
    TagRow = "custom_tags", by id "id" {
        id: i64 = "id",
        key: Option<String> = "key",
        label: Option<String> = "label",
        color: Option<String> = "color",
    } -> Row<RawTag> = |row| Row {
        id: row.id,
        value: RawTag {
            key: row.key,
            label: row.label,
            color: row.color,
        },
    }
}

table! {
    SharedRow = "multi_deck", by card "match_key" {
        card: String = "match_key",
        quantity: Option<i64> = "real_qty",
    } -> RawShared = |row| RawShared {
        key: Some(row.card),
        quantity: row.quantity,
    }
}
