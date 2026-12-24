//! Casos de uso das etiquetas. O contrato de cada um está em
//! `grimorio_core::tags::TagStore`.

use std::collections::BTreeMap;

use grimorio_core::collation::CollationKey;
use grimorio_core::storage::StoreError;
use grimorio_core::tags::{
    GRAY, LONGEST_LABEL, PALETTE, Tag, TagChange, TagCreated, TagEdit, TagKey, TagKind,
    clean_color, clean_label, fixed_tags, is_fixed, key_label, tag_key,
};
use grimorio_core::text::normalize_name;
use rusqlite::Connection;

use crate::lines::{NOW, UUID};
use crate::{Outcome, Store, failed};

/// As linhas que a tela mostra: a de um deck apagado fica escondida por ele.
const LIVE: [&str; 2] = [
    "SELECT tags FROM collection WHERE deleted_at IS NULL AND tags <> '[]'",
    "SELECT c.tags FROM deck_cards c JOIN decks d ON d.id = c.deck_id
     WHERE c.deleted_at IS NULL AND d.deleted_at IS NULL AND c.tags <> '[]'",
];

impl Store {
    pub fn list_tags(&self) -> Outcome<Vec<Tag>> {
        tags(&self.conn)
    }

    pub fn create_tag(&mut self, label: &str, color: Option<&str>) -> Outcome<TagCreated> {
        let label = written_label(label)?;
        let color = color.map(written_color).transpose()?;
        self.write(|tx| {
            let all = tags(tx)?;
            let mut key = tag_key(&label);
            if let Some(same) = named(&all, &label) {
                if same.kind != TagKind::Unknown {
                    return Ok(TagCreated {
                        tag: same.clone(),
                        is_new: false,
                    });
                }
                key = same.key.clone();
            }
            // A chave pode ser de uma que mudou de nome. A que só está nas linhas é esta.
            let base = key.0.clone();
            let is_taken = |key: &TagKey| {
                let mut others = all.iter().filter(|tag| tag.kind != TagKind::Unknown);
                others.any(|tag| tag.key == *key)
            };
            let mut next = 2;
            while is_taken(&key) {
                key.0 = format!("{base}-{next}");
                next += 1;
            }
            let count = all.iter().filter(|tag| tag.kind == TagKind::User).count();
            let color = color.unwrap_or_else(|| PALETTE[count % PALETTE.len()].to_owned());
            insert(tx, &key, &label, &color)?;
            Ok(TagCreated {
                tag: tag(tx, &key)?,
                is_new: true,
            })
        })
    }

    pub fn update_tag(&mut self, key: &TagKey, change: &TagChange) -> Outcome<Tag> {
        check_changes(key)?;
        self.write(|tx| {
            let all = tags(tx)?;
            let old = all.iter().find(|tag| tag.key == *key);
            let old = old.ok_or(StoreError::NotFound)?;
            let (mut label, mut color) = (old.label.clone(), old.color.clone());
            match change {
                TagChange::Label(new) => {
                    label = written_label(new)?;
                    if all
                        .iter()
                        .any(|tag| tag.key != *key && is_same(&tag.label, &label))
                    {
                        return Err(StoreError::NameTaken);
                    }
                }
                TagChange::Color(new) => color = written_color(new)?,
            }
            if old.kind == TagKind::Unknown {
                insert(tx, key, &label, &color)?;
            } else {
                tx.execute(
                    "UPDATE custom_tags SET label = ?2, color = ?3
                     WHERE tag_key = ?1 AND deleted_at IS NULL",
                    [&key.0, &label, &color],
                )
                .map_err(failed)?;
            }
            tag(tx, key)
        })
    }

    pub fn delete_tag(&mut self, key: &TagKey) -> Outcome<u64> {
        check_changes(key)?;
        self.write(|tx| {
            let lines = tag(tx, key)?.lines;
            tx.execute(
                &format!(
                    "UPDATE custom_tags SET deleted_at = {NOW}
                     WHERE tag_key = ?1 AND deleted_at IS NULL"
                ),
                [&key.0],
            )
            .map_err(failed)?;
            for table in ["collection", "deck_cards"] {
                tx.execute(
                    &format!(
                        "UPDATE {table} SET tags = (
                           SELECT json_group_array(t.value ORDER BY t.key)
                           FROM json_each({table}.tags) t WHERE t.value <> ?1)
                         WHERE deleted_at IS NULL AND tags <> '[]' AND EXISTS (
                           SELECT 1 FROM json_each({table}.tags) t WHERE t.value = ?1)"
                    ),
                    [&key.0],
                )
                .map_err(failed)?;
            }
            Ok(lines)
        })
    }
}

/// Confere um pedido antes de mexer nas linhas.
pub(crate) fn check_edit(conn: &Connection, edit: &TagEdit) -> Outcome<()> {
    if edit.put.iter().any(|key| edit.take.contains(key)) {
        return Err(StoreError::Invalid(
            "a mesma etiqueta para pôr e tirar".into(),
        ));
    }
    if edit.put.iter().all(is_fixed) {
        return Ok(());
    }
    let all = tags(conn)?;
    let is_known = |key: &TagKey| all.iter().any(|tag| tag.key == *key);
    if edit.put.iter().all(is_known) {
        Ok(())
    } else {
        Err(StoreError::NotFound)
    }
}

fn check_changes(key: &TagKey) -> Outcome<()> {
    if is_fixed(key) {
        return Err(StoreError::Invalid("etiqueta fixa não muda".into()));
    }
    Ok(())
}

fn written_label(label: &str) -> Outcome<String> {
    let label =
        clean_label(label).ok_or_else(|| StoreError::Invalid("etiqueta sem nome".into()))?;
    if label.chars().count() > LONGEST_LABEL {
        let reason = format!("nome de etiqueta com mais de {LONGEST_LABEL} letras");
        return Err(StoreError::Invalid(reason.into()));
    }
    Ok(label)
}

fn written_color(color: &str) -> Outcome<String> {
    clean_color(color).ok_or_else(|| StoreError::Invalid("a cor não é #rrggbb".into()))
}

fn is_same(one: &str, other: &str) -> bool {
    normalize_name(one) == normalize_name(other)
}

/// A etiqueta deste nome. A que tem linha própria ganha da que só está nas cartas.
fn named<'a>(all: &'a [Tag], label: &str) -> Option<&'a Tag> {
    let mut same = all.iter().filter(|tag| is_same(&tag.label, label));
    let first = same.next()?;
    let known = std::iter::once(first)
        .chain(same)
        .find(|tag| tag.kind != TagKind::Unknown);
    known.or(Some(first))
}

fn insert(conn: &Connection, key: &TagKey, label: &str, color: &str) -> Outcome<()> {
    conn.execute(
        &format!(
            "INSERT INTO custom_tags (id, tag_key, label, color, created_at)
             VALUES ({UUID}, ?1, ?2, ?3, {NOW})"
        ),
        [&key.0, label, color],
    )
    .map_err(failed)?;
    Ok(())
}

fn tag(conn: &Connection, key: &TagKey) -> Outcome<Tag> {
    let mut all = tags(conn)?.into_iter();
    all.find(|tag| tag.key == *key).ok_or(StoreError::NotFound)
}

fn tags(conn: &Connection) -> Outcome<Vec<Tag>> {
    // Em quantas linhas está cada chave.
    let mut lines = BTreeMap::<String, u64>::new();
    for live in LIVE {
        let sql = format!(
            "SELECT t.value, COUNT(*) FROM ({live}) c, json_each(c.tags) t GROUP BY t.value"
        );
        let mut select = conn.prepare_cached(&sql).map_err(failed)?;
        let mut rows = select.query([]).map_err(failed)?;
        while let Some(row) = rows.next().map_err(failed)? {
            let count: u32 = row.get(1).map_err(failed)?;
            *lines.entry(row.get(0).map_err(failed)?).or_default() += u64::from(count);
        }
    }
    let mut all: Vec<Tag> = fixed_tags().collect();
    for tag in &mut all {
        tag.lines = lines.remove(&tag.key.0).unwrap_or_default();
    }
    let mut others = Vec::new();
    let mut select = conn
        .prepare_cached("SELECT tag_key, label, color FROM custom_tags WHERE deleted_at IS NULL")
        .map_err(failed)?;
    let mut rows = select.query([]).map_err(failed)?;
    while let Some(row) = rows.next().map_err(failed)? {
        let key = TagKey(row.get(0).map_err(failed)?);
        let label: String = row.get(1).map_err(failed)?;
        let color: String = row.get(2).map_err(failed)?;
        // Um arquivo pode trazer uma com a chave de uma fixa: vale a fixa.
        if is_fixed(&key) {
            continue;
        }
        others.push(Tag {
            lines: lines.remove(&key.0).unwrap_or_default(),
            label: clean_label(&label).unwrap_or_else(|| key_label(&key.0)),
            color: clean_color(&color).unwrap_or_else(|| GRAY.to_owned()),
            key,
            kind: TagKind::User,
        });
    }
    others.extend(lines.into_iter().map(|(key, lines)| Tag {
        label: key_label(&key),
        key: TagKey(key),
        color: GRAY.to_owned(),
        kind: TagKind::Unknown,
        lines,
    }));
    others.sort_by_cached_key(|tag| (CollationKey::new(&tag.label), tag.key.clone()));
    all.append(&mut others);
    Ok(all)
}
