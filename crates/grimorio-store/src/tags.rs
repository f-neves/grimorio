//! Casos de uso das etiquetas. O contrato de cada um está em
//! `grimorio_core::tags::TagStore`.

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::collation::CollationKey;
use grimorio_core::import::ImportContent;
use grimorio_core::storage::StoreError;
use grimorio_core::tags::{
    GRAY, LONGEST_LABEL, MOST_TAGS, PALETTE, Tag, TagChange, TagCreated, TagEdit, TagKey, TagKind,
    clean_color, clean_label, fixed_tags, is_fixed, label_name, label_slug, loose_label,
    numbered_key, tag_key,
};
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
            let count = room_for_one(&all)?;
            // A chave pode ser de uma que mudou de nome. A que só está nas linhas é esta, a não
            // ser que tenha número: essa é de outra, que perdeu o nome.
            let is_known = |tag: &Tag| tag.kind != TagKind::Unknown;
            if all.iter().any(|tag| tag.key == key && is_known(tag)) {
                key = numbered_key(&key, |key| all.iter().any(|tag| tag.key == *key));
            }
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
                TagChange::Label(new) => label = written_label(new)?,
                TagChange::Color(new) => color = written_color(new)?,
            }
            // A desconhecida ganha o nome que mostrava, mesmo se só a cor muda.
            let is_named = old.kind == TagKind::Unknown || label != old.label;
            let mut others = all.iter().filter(|tag| tag.key != *key);
            if is_named && others.any(|tag| is_same(&tag.label, &label)) {
                return Err(StoreError::NameTaken);
            }
            if old.kind == TagKind::Unknown {
                room_for_one(&all)?;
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
        let lines = self.write(|tx| {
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
        })?;
        // Desfazer poria de volta uma etiqueta que não existe.
        self.undo.clear();
        Ok(lines)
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

/// Quantas o usuário já tem, se ainda cabe outra.
fn room_for_one(all: &[Tag]) -> Outcome<usize> {
    let count = all.iter().filter(|tag| tag.kind == TagKind::User).count();
    if count < MOST_TAGS {
        Ok(count)
    } else {
        Err(StoreError::TooManyTags)
    }
}

/// As etiquetas de uma origem, nas daqui.
#[derive(Default)]
pub(crate) struct TagsIn {
    /// Que chave cada uma tem aqui, pela que tinha lá.
    pub(crate) keys: BTreeMap<String, TagKey>,
    pub(crate) added: u32,
    /// As que só estavam nas linhas, e que não havia aqui.
    pub(crate) loose: u32,
}

/// As etiquetas daqui, para achar a que uma da origem é.
#[derive(Default)]
struct Here {
    /// As que têm nome, fixas ou do usuário, por ele e pelo que a chave diria.
    names: BTreeMap<String, TagKey>,
    slugs: BTreeMap<String, TagKey>,
    /// O que a chave de cada uma delas diria do nome que ela tem agora.
    owned: BTreeMap<TagKey, String>,
    /// As que nasceram de uma chave solta e continuam como nasceram, por essa chave.
    born: BTreeMap<String, TagKey>,
    /// As que só estão em linhas.
    loose: BTreeSet<TagKey>,
    loose_names: BTreeMap<String, TagKey>,
}

impl Here {
    fn read(conn: &Connection) -> Outcome<Self> {
        let mut here = Self::default();
        for tag in tags(conn)? {
            if tag.kind == TagKind::Unknown {
                let name = label_name(&tag.label);
                here.loose_names
                    .entry(name)
                    .or_insert_with(|| tag.key.clone());
                here.loose.insert(tag.key);
            } else {
                here.own(tag.key, &tag.label, &tag.color);
            }
        }
        Ok(here)
    }

    fn own(&mut self, key: TagKey, label: &str, color: &str) {
        // Tem a chave com número, a cor de quem não tem nenhuma e o nome que a chave diz.
        if let Some((from, number)) = key.0.rsplit_once(' ')
            && number.parse::<u32>().is_ok()
            && color == GRAY
            && label == loose_label(from)
        {
            self.born
                .entry(from.to_owned())
                .or_insert_with(|| key.clone());
        }
        let name = label_name(label);
        self.names.entry(name).or_insert_with(|| key.clone());
        let slug = label_slug(label);
        self.slugs
            .entry(slug.clone())
            .or_insert_with(|| key.clone());
        self.owned.insert(key, slug);
    }

    /// A chave livre mais próxima desta, que é de outra. `theirs` são as da origem.
    fn numbered(&self, key: &TagKey, theirs: &BTreeSet<String>) -> TagKey {
        numbered_key(key, |key| {
            self.owned.contains_key(key) || self.loose.contains(key) || theirs.contains(&key.0)
        })
    }

    /// A chave nova de uma etiqueta com nome, que ainda não há aqui.
    fn key_for(&self, key: &str, name: &str, theirs: &BTreeSet<String>) -> TagKey {
        let key = TagKey(key.to_owned());
        if self.owned.contains_key(&key) {
            return self.numbered(&key, theirs);
        }
        let same = self.loose_names.get(name);
        let same = same.filter(|same| !self.owned.contains_key(*same));
        match same {
            Some(same) if !self.loose.contains(&key) => same.clone(),
            _ => key,
        }
    }

    /// A que nasceu desta chave quando ela veio sem nome, se o nome de agora é o que ela diz.
    fn born_from(&self, key: &str, label: &str) -> Option<&TagKey> {
        let is_its = label_slug(label) == label_slug(&loose_label(key));
        self.born.get(key).filter(|_| is_its)
    }

    /// De quem é a chave que só está nas linhas, pelo nome que ela diz. `None` se de ninguém.
    fn owner(&self, key: &TagKey) -> Option<&TagKey> {
        let slug = label_slug(&loose_label(&key.0));
        match self.owned.get_key_value(key) {
            Some((own, now)) if *now == slug => Some(own),
            _ => self.slugs.get(&slug),
        }
    }
}

/// Junta as etiquetas da origem às daqui, pelo nome. A que não tem igual entra, com outra chave
/// se a dela aqui é de outro nome. Vem antes das linhas, que precisam da chave certa.
pub(crate) fn import_tags(conn: &Connection, content: &ImportContent) -> Outcome<TagsIn> {
    let mut out = TagsIn::default();
    let lines = content.lines().filter_map(|line| line.tags.as_ref());
    let in_lines: BTreeSet<&String> = lines.flatten().collect();
    if content.tags.is_empty() && in_lines.is_empty() {
        return Ok(out);
    }
    let mut here = Here::read(conn)?;
    // Nenhuma chave com número pode cair numa que está na origem.
    let named = content.tags.iter().map(|tag| &tag.key);
    let theirs: BTreeSet<String> = named.chain(in_lines.iter().copied()).cloned().collect();
    for tag in &content.tags {
        if out.keys.contains_key(&tag.key) {
            continue;
        }
        let own = TagKey(tag.key.clone());
        let label = clean_label(&tag.label).unwrap_or_else(|| loose_label(&tag.key));
        let name = label_name(&label);
        let key = if is_fixed(&own) {
            own
        } else if let Some(key) = tag
            .into
            .as_ref()
            .or_else(|| here.names.get(&name))
            .or_else(|| here.born_from(&tag.key, &label))
        {
            key.clone()
        } else {
            let key = here.key_for(&tag.key, &name, &theirs);
            insert(conn, &key, &tag.label, &tag.color)?;
            out.added += 1;
            here.own(key.clone(), &label, &tag.color);
            key
        };
        out.keys.insert(tag.key.clone(), key);
    }
    // As que ninguém nomeou na origem: a chave aqui pode ser de uma que mudou de nome.
    for text in in_lines {
        let own = TagKey(text.clone());
        if out.keys.contains_key(text) || is_fixed(&own) {
            continue;
        }
        let known = content.known_tags.get(text);
        let key = if let Some(key) = known.or_else(|| here.owner(&own)) {
            key.clone()
        } else if here.owned.contains_key(&own) {
            // Com linha própria, para a mesma origem a achar pelo nome da próxima vez.
            let (key, label) = (here.numbered(&own, &theirs), loose_label(text));
            insert(conn, &key, &label, GRAY)?;
            out.loose += 1;
            here.own(key.clone(), &label, GRAY);
            key
        } else {
            out.loose += u32::from(!here.loose.contains(&own));
            own
        };
        out.keys.insert(text.clone(), key);
    }
    Ok(out)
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
    label_name(one) == label_name(other)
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

/// As chaves das etiquetas que existem.
pub(crate) fn living_keys(conn: &Connection) -> Outcome<BTreeSet<TagKey>> {
    Ok(tags(conn)?.into_iter().map(|tag| tag.key).collect())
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
            label: clean_label(&label).unwrap_or_else(|| loose_label(&key.0)),
            color: clean_color(&color).unwrap_or_else(|| GRAY.to_owned()),
            key,
            kind: TagKind::User,
        });
    }
    others.extend(lines.into_iter().map(|(key, lines)| Tag {
        label: loose_label(&key),
        key: TagKey(key),
        color: GRAY.to_owned(),
        kind: TagKind::Unknown,
        lines,
    }));
    others.sort_by_cached_key(|tag| (CollationKey::new(&tag.label), tag.key.clone()));
    all.append(&mut others);
    Ok(all)
}
